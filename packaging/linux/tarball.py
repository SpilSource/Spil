"""Package a prebuilt Linux agent without changing the signed executable."""

import argparse
import gzip
from pathlib import Path
import re
import tarfile


ROOT = Path(__file__).resolve().parents[2]
MACHINES = {"x86_64-unknown-linux-gnu": 62, "aarch64-unknown-linux-gnu": 183}
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("version")
parser.add_argument("target", choices=MACHINES)
parser.add_argument("agent", type=Path)
parser.add_argument("out_dir", type=Path)
args = parser.parse_args()
if not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+(?:-[A-Za-z0-9.-]+)?", args.version):
    parser.error("expected a release version without the v prefix")

with args.agent.open("rb") as binary:
    header = binary.read(20)
if header[:6] != b"\x7fELF\x02\x01" or int.from_bytes(header[18:20], "little") != MACHINES[args.target]:
    parser.error(f"not a 64-bit little-endian ELF executable for {args.target}")

prefix = f"spil-agent-{args.version}-{args.target}"
args.out_dir.mkdir(parents=True, exist_ok=True)
output = args.out_dir / (prefix + ".tar.gz")
files = {
    "spil-agent": args.agent,
    "spil-agent@.service": Path(__file__).with_name("spil-agent@.service"),
    "90-spil.conf": ROOT / "crates/spil-platform-linux/90-spil.conf",
    "docs/distribution.md": ROOT / "docs/distribution.md",
    "docs/audio-platforms.md": ROOT / "docs/audio-platforms.md",
    "docs/pairing.md": ROOT / "docs/pairing.md",
    "docs/agent-startup.md": ROOT / "docs/agent-startup.md",
}
# Normalize mode, ownership and timestamps even after CI artifact transfer.
with gzip.GzipFile(output, "wb", mtime=0) as stream, tarfile.open(fileobj=stream, mode="w") as tar:
    for name, path in files.items():
        entry = tarfile.TarInfo(f"{prefix}/{name}")
        entry.size = path.stat().st_size
        entry.mode = 0o755 if name == "spil-agent" else 0o644
        with path.open("rb") as contents:
            tar.addfile(entry, contents)
print(output)
