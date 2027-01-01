"""Exercise a disposable signed release over real HTTPS and paired mTLS (Unix).

Run from the checkout with Python 3, cryptography and Rust stable. Never pass a production
signing key: the fixture creates its own and compiles only its public half.
"""

import base64
import http.client
import json
import os
from pathlib import Path
import platform
import secrets
import socket
import ssl
import subprocess
import tempfile
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PublicKey


BIN = Path("target/debug").resolve()
SIGN = BIN / "spil-sign"
AGENT = BIN / "spil-agent"
HUB = BIN / "spil-hub"
SYSTEM = {"Darwin": "macos", "Linux": "linux"}[platform.system()]
ARCH = {"arm64": "aarch64"}.get(platform.machine(), platform.machine())
TARGET = f"{SYSTEM}-{ARCH}"


def build(env, *args):
    subprocess.run(
        ["cargo", "+stable", "build", "--locked", "-j4", *args],
        env=env, check=True,
    )


def fixture(root):
    env = os.environ.copy()
    for name in ("SPIL_UPDATE_SIGNING_KEY", "SPIL_UPDATE_PUBLIC_KEY"):
        env.pop(name, None)
    build(env, "-p", "spil-update", "--bin", "spil-sign")
    key = root / "test.key"
    env["SPIL_UPDATE_PUBLIC_KEY"] = subprocess.check_output(
        [SIGN, "keygen", key], text=True, env=env
    ).strip()
    build(env, "-p", "spil-hub", "-p", "spil-agent")
    artifact = root / "test-artifact"
    artifact.write_bytes(b"signed mirror test; never execute this fixture\n")
    manifest = subprocess.check_output(
        [SIGN, "sign", "--version", "99.0.0", "--target", TARGET, "--kind", "agent", artifact],
        env={**env, "SPIL_UPDATE_SIGNING_KEY": key.read_text().strip()},
    )
    key.unlink()
    release = json.loads(manifest)
    message = "spil-update/v1\n{version}\n{target}\n{kind}\n{sha256}\n{size}\n".format(**release)
    Ed25519PublicKey.from_public_bytes(base64.b64decode(env["SPIL_UPDATE_PUBLIC_KEY"])).verify(
        base64.b64decode(release["signature"]), message.encode()
    )
    return env, artifact.read_bytes(), manifest


def run(root, env, data, manifest):
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
    address = f"127.0.0.1:{port}"
    origin = "https://" + address
    password = secrets.token_urlsafe(24)
    hub = subprocess.Popen(
        [HUB, "--bind", address, "--origin", origin, "--pc-members", "desk"],
        cwd=root,
        env={**env, "SPIL_ADMIN_PASSWORD": password, "RUST_LOG": "spil_hub=info"},
        stdout=subprocess.PIPE,
    )
    cookies = ""
    try:
        if not hub.stdout.readline():
            raise RuntimeError("hub did not start")
        # Bootstrap trust from the local test instance's own CA.
        ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_CLIENT)
        ctx.check_hostname = False
        ctx.verify_mode = ssl.CERT_NONE
        conn = http.client.HTTPSConnection("127.0.0.1", port, context=ctx, timeout=10)
        conn.request("GET", "/api/ca.der")
        ca = conn.getresponse().read()
        conn.close()
        ctx = ssl.create_default_context(cadata=ca)

        def request(path, body=None, code=200, client=None, extra=None):
            nonlocal cookies
            headers = {} if client else {
                "Origin": origin, "Cookie": cookies, "X-Spil-CSRF": "1"
            }
            if isinstance(body, dict):
                body = json.dumps(body)
                headers["Content-Type"] = "application/json"
            headers.update(extra or {})
            conn = http.client.HTTPSConnection("127.0.0.1", port, context=client or ctx, timeout=30)
            conn.request("GET" if body is None else "POST", "/api/" + path, body, headers)
            response = conn.getresponse()
            payload = response.read()
            conn.close()
            if response.status != code:
                raise AssertionError(f"{path}: expected {code}, got {response.status}")
            if path == "login":
                cookies = "; ".join(c.split(";")[0] for c in response.headers.get_all("Set-Cookie"))
            return payload

        request("login", {"password": password}, 204)
        fingerprint = json.loads(request("session"))["fingerprint"]
        pair = json.loads(request("pair/open", {
            "name": "desk", "scopes": ["agent"], "profiles": [], "buttons": [],
        }))
        subprocess.run(
            [AGENT, "pair", "--machine", "desk", "--data-dir", root,
             "--hub", address, "--fingerprint", fingerprint],
            env=env, input=pair["pin"] + "\n", text=True, check=True,
        )
        identity = json.loads((root / "credentials/agent-desk.json").read_text())
        pem = root / "client.pem"
        with pem.open("w") as out:
            for name, label in [("cert", "CERTIFICATE"), ("key", "PRIVATE KEY")]:
                out.write(f"-----BEGIN {label}-----\n")
                der = bytes(identity[name])
                # OpenSSL 1.1 only reads the RFC 8410 v1 form without the optional public key.
                if name == "key" and der[2:16] == bytes.fromhex("020101300506032b657004220420"):
                    der = bytes.fromhex("302e020100") + der[5:48]
                out.write(base64.encodebytes(der).decode())
                out.write(f"-----END {label}-----\n")
        client = ssl.create_default_context(cadata=ca)
        client.load_cert_chain(pem)
        pem.unlink()
        device = next(d["id"] for d in json.loads(request("devices")) if d["name"] == "desk")
        headers = {"Content-Type": "application/octet-stream",
                   "X-Spil-Release": base64.b64encode(manifest).decode()}
        request("updates/mirror", data[:-1] + b"!", 422, extra=headers)
        request("updates/mirror", data, 204, extra=headers)
        request("updates/mirror", data, 409, extra=headers)
        offer = "agent/update?target=" + TARGET
        result = json.loads(request(offer, client=client))
        assert result["policy"] == "notify" and not result["approved"]
        assert result["release"] == json.loads(manifest)
        digest = result["release"]["sha256"]
        path = f"agent/update/download?target={TARGET}&sha256={digest}"
        request(path, code=403, client=client)
        request("updates/policy", {"id": device, "policy": "manual"}, 204)
        request("updates/install", {"id": device, "sha256": digest}, 204)
        assert json.loads(request(offer, client=client))["approved"]
        assert request(path, client=client) == data
        request("updates/policy", {"id": device, "policy": "auto"}, 204)
        assert request(path, client=client) == data
        request("devices/revoke", {"id": device}, 204)
        request(path, code=401, client=client)
        print("Signed mirror: tamper, notify, manual, auto, download and revocation passed.")
    finally:
        hub.terminate()
        hub.wait(timeout=10)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as work:
        directory = Path(work)
        run(directory, *fixture(directory))
