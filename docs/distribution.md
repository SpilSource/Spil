# Install and update Spil

Use the release files for your OS and CPU. Verify each file with a trusted
copy of `spil-sign` and the publisher's public key obtained separately:

```sh
cargo +stable build -j4 --locked --release -p spil-update
export SPIL_UPDATE_PUBLIC_KEY="$(cat publisher.pub)"
target/release/spil-sign verify spil-hub-linux-x86_64.json spil-hub-linux-x86_64
```

## Hub

For a standalone installation, make the verified hub executable and start it
from a dedicated data directory as an unprivileged user. The deck is embedded.
Follow [pairing](pairing.md) for the initial `SPIL_ADMIN_PASSWORD`, LAN
address, trusted browser origin and PC machine IDs. Keep `spil.db`,
`spil.d` and `spil.private` together across upgrades.

On Linux with Docker Compose, verify `hub-image.txt` against its signed JSON.
The file contains the exact `registry/name@sha256:…` to pull. Set the LAN IP
and origin to match your own network:

```sh
export SPIL_HUB_IMAGE="$(cat hub-image.txt)"
export SPIL_BIND=192.168.10.2:7420 SPIL_ORIGIN=https://spil.local:7420
export SPIL_PC_MEMBERS=desk-linux,desk-windows
docker compose -f docker/compose.yaml up -d
docker compose -f docker/compose.yaml logs hub
unset SPIL_ADMIN_PASSWORD
docker compose -f docker/compose.yaml up -d --force-recreate
```

Set the password in the launching environment for first start only. Compose
uses host networking for discovery and Wake-on-LAN and two persistent named
volumes owned by UID 10001. Back up both before upgrading. Keep the same
Compose project and volumes when selecting a new verified image digest.
To build locally, use `docker build -f docker/Dockerfile --build-arg
SPIL_UPDATE_PUBLIC_KEY -t spil-hub:local .`.

## Agents

**Linux:** unpack the verified tarball, then from inside the extracted folder:

```sh
install -Dm755 spil-agent ~/.local/bin/spil-agent
install -Dm644 spil-agent@.service ~/.config/systemd/user/spil-agent@.service
~/.local/bin/spil-agent pair --machine desk-linux --hub 192.168.10.2:7420 --fingerprint "$PIN_SHA256"
systemctl --user daemon-reload
systemctl --user enable --now spil-agent@desk-linux.service
```

`PIN_SHA256` is the hub fingerprint shown in Admin → TLS setup. Open a PC
pairing window and enter its six-digit PIN at the prompt. The systemd user unit
requires systemd 250+ with a graphical session. For Arch, download and review
the signed `PKGBUILD` in an empty directory and run `makepkg -si`. Use
`/usr/bin/spil-agent` and the packaged unit. Keep package-managed agents on
manual and upgrade through the package manager; their binaries are root-owned.
See [desktop startup](agent-startup.md) and [audio setup](audio-platforms.md).

**Windows:** run the verified setup executable as your desktop user. Enter the
machine ID registered at the hub. Open PowerShell and pair before next login:

```powershell
& "$env:LOCALAPPDATA\Spil\spil-agent.exe" pair --machine desk-windows --hub 192.168.10.2:7420 --fingerprint $env:PIN_SHA256
```

The Startup shortcut runs the paired agent in that user's session. Shell and
input stay off by default. Local approval remains necessary for new commands.

## Roll out a release

Open **Admin → Updates** on HTTPS. Select the signed JSON and its corresponding
raw agent binary, standalone hub or `hub-image.txt`, then **Verify and mirror**.
Packages are for manual installation. Only a strictly newer version replaces
the previous mirror entry per kind and target. New hub images are shown by
digest; the administrator replaces the hub separately.

Test on one PC first. **Notify** (default) reports availability on the PC;
**Manual** waits silently. For either, approve a specific build for that PC.
**Auto** allows all newer matching builds. Changing policy clears approval.
Installed agents check after 15 seconds and every five minutes over their
pinned mTLS connection. They never fetch from third-party release servers.
Revoking the PC blocks further downloads. Older v1 agents continue to operate
during rollout; install the first update-capable agent locally.

The agent verifies target, kind, semantic version, size, SHA-256 and signature.
It stages the binary beside the executable and restarts with the original
arguments. Windows renames the running file first. The new process must
authenticate to the paired hub within 60 seconds. On launch or health failure,
the supervisor restores and restarts the previous binary. A failed digest is
remembered in `update-attempt` in the agent cache to prevent restart loops.
After correcting a local problem, stop the agent and remove that marker to
retry the same build. Use a user-writable installation for automatic upgrades.

## Publisher

Generate a signing key once on a protected offline machine using
`spil-sign keygen /secure/path/new-key > publisher.pub`. Store the standard
base64 PKCS#8 file as the `release` environment secret
`SPIL_UPDATE_SIGNING_KEY` and the public output as the repository variable
`SPIL_UPDATE_PUBLIC_KEY`. Protect the environment and release tags. The public
key must be present at **compile time** for the agent and hub; distribute a
new trust root out of band when rotating keys.

Push a `v` tag matching the workspace version to run `release.yml`. CI tests
and packages both architectures, verifies the tagged archive before pinning the
AUR recipe, signs each artifact and image reference, verifies the signatures
and creates the GitHub release. Only signing steps receive the private key.
For local checks run `python3 packaging/check.py` and, on Unix with Python
`cryptography`, `python3 scripts/test-mirror.py` using a disposable key.

`spil-sign sign --version 1.2.3 --target linux-x86_64 --kind agent FILE`
prints JSON. Ed25519 signs the UTF-8 lines `spil-update/v1`, version, target,
kind, lowercase SHA-256 hex and decimal byte length, each terminated by LF.
The signature is standard base64. The maximum artifact size is 128 MiB.
