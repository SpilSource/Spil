"""Verify the tag archive against a trusted digest and emit a standalone PKGBUILD."""

import argparse
import base64
import binascii
import hashlib
import os
from pathlib import Path
import re


parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("version")
parser.add_argument("source_archive", type=Path)
parser.add_argument("sha256")
parser.add_argument("out_dir", type=Path)
args = parser.parse_args()
if not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+(?:-[A-Za-z0-9.-]+)?", args.version):
    parser.error("expected a release version without the v prefix")
if hashlib.sha256(args.source_archive.read_bytes()).hexdigest() != args.sha256:
    parser.error("release source SHA-256 mismatch")

key = os.environ.get("SPIL_UPDATE_PUBLIC_KEY", "")
try:
    raw = base64.b64decode(key, validate=True)
except (binascii.Error, ValueError):
    raw = b""
if len(raw) != 32 or base64.b64encode(raw).decode() != key:
    parser.error("SPIL_UPDATE_PUBLIC_KEY must be the standard base64 of 32 bytes")

args.out_dir.mkdir(parents=True, exist_ok=True)
recipe = Path(__file__).with_name("PKGBUILD")
output = args.out_dir / "PKGBUILD"
if output.resolve() == recipe.resolve():
    parser.error("choose a separate output directory")
output.write_text(
    f"SPIL_VERSION='{args.version}'\n"
    f"SPIL_SOURCE_SHA256='{args.sha256}'\n"
    f"SPIL_UPDATE_PUBLIC_KEY='{key}'\n\n"
    + recipe.read_text()
)
print(output)
