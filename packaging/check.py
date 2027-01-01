"""Offline packaging checks. No Rust toolchain or Docker daemon required."""

import base64
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tarfile
import tempfile
import unittest


ROOT = Path(__file__).resolve().parents[1]
KEY = base64.b64encode(bytes(range(32))).decode()


class Packages(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.out = Path(temp.name) / "release files"

    def package(self, script, *args, key=KEY, success=True):
        result = subprocess.run(
            [sys.executable, ROOT / "packaging" / script, "1.2.3", *args, self.out],
            env={**os.environ, "SPIL_UPDATE_PUBLIC_KEY": key},
            capture_output=True, text=True,
        )
        self.assertEqual(result.returncode == 0, success, result.stderr)

    def test_linux(self):
        for arch, machine in [("x86_64", 62), ("aarch64", 183)]:
            target = arch + "-unknown-linux-gnu"
            prefix = f"spil-agent-1.2.3-{target}"
            binary = self.out.parent / "spil-agent"
            binary.write_bytes(b"\x7fELF\x02\x01" + bytes(12) + machine.to_bytes(2, "little"))
            self.package("linux/tarball.py", target, binary)
            path = self.out / (prefix + ".tar.gz")
            with tarfile.open(path) as tar:
                agent = tar.getmember(prefix + "/spil-agent")
                self.assertEqual(agent.mode, 0o755)
                self.assertEqual(tar.extractfile(agent).read(), binary.read_bytes())
                unit = tar.extractfile(prefix + "/spil-agent@.service").read()
                self.assertIn(b"%h/.local/bin/spil-agent run --machine %i --paired", unit)
                self.assertIn(b"WantedBy=graphical-session.target", unit)
                self.assertEqual(tar.extractfile(prefix + "/90-spil.conf").read(),
                                 (ROOT / "crates/spil-platform-linux/90-spil.conf").read_bytes())
            before = path.read_bytes()
            self.package("linux/tarball.py", target, binary)
            self.assertEqual(path.read_bytes(), before)
        self.package("linux/tarball.py", "x86_64-unknown-linux-gnu", binary, success=False)

    def test_aur(self):
        source = self.out.parent / "source.tar.gz"
        source.write_bytes(b"release archive")
        digest = hashlib.sha256(source.read_bytes()).hexdigest()
        self.package("aur/pin.py", source, digest)
        recipe = self.out / "PKGBUILD"
        result = subprocess.check_output(
            ["bash", "-eu", "-c", 'source "$1"; printf "%s\\n" "${source[0]}" '
             '"${sha256sums[0]}" "$SPIL_UPDATE_PUBLIC_KEY"', "check", recipe],
            text=True,
        )
        self.assertTrue(result.endswith(
            f"https://github.com/SpilSource/Spil/archive/refs/tags/v1.2.3.tar.gz\n{digest}\n{KEY}\n"
        ))
        self.package("aur/pin.py", source, digest, key="invalid", success=False)
        self.package("aur/pin.py", source, "SKIP", success=False)
        source.write_bytes(b"tampered")
        self.package("aur/pin.py", source, digest, success=False)

    def test_windows(self):
        installer = ROOT / "packaging/windows/spil-agent.iss"
        self.assertTrue(installer.is_file())
        text = installer.read_text()
        for value in ("PrivilegesRequired=lowest", "{userstartup}", "-WindowStyle Hidden",
                      "run --machine {code:MachineId} --paired", "x86_64-pc-windows-msvc",
                      "aarch64-pc-windows-msvc", "ArchitecturesAllowed=x64os",
                      "ArchitecturesAllowed=arm64"):
            self.assertIn(value, text)

    @unittest.skipUnless(shutil.which("docker"), "requires Docker Compose")
    def test_compose(self):
        compose = ROOT / "docker/compose.yaml"
        self.assertTrue(compose.is_file())
        env = dict(os.environ, SPIL_BIND="192.168.10.2:7420", SPIL_ADMIN_PASSWORD="bootstrap",
                   SPIL_ORIGIN="https://spil.example:7420", SPIL_PC_MEMBERS="office")
        config = subprocess.check_output(
            ["docker", "compose", "-f", compose, "config", "--format", "json"], env=env,
        )
        hub = json.loads(config)["services"]["hub"]
        self.assertEqual(hub["network_mode"], "host")
        self.assertEqual(hub["environment"]["SPIL_ADMIN_PASSWORD"], "bootstrap")
        self.assertNotIn("bootstrap", hub["command"])
        for flag, name in [("--bind", "SPIL_BIND"), ("--origin", "SPIL_ORIGIN"),
                           ("--pc-members", "SPIL_PC_MEMBERS")]:
            self.assertEqual(hub["command"][hub["command"].index(flag) + 1], env[name])
        self.assertGreaterEqual(len(hub["volumes"]), 2)


if __name__ == "__main__":
    unittest.main()
