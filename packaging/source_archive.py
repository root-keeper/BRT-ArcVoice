#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Build a deterministic source archive and verify the corresponding Arch recipe."""

import argparse
import gzip
import hashlib
import io
from pathlib import Path
import re
import subprocess
import tarfile
import tomllib

ROOT = Path(__file__).resolve().parents[1]
VERSION = tomllib.loads((ROOT / "Cargo.toml").read_text())["package"]["version"]
NAME = f"brt-arcvoice-{VERSION}-source.tar.gz"
RECIPE = ROOT / "packaging/PKGBUILD"
INPUTS = ("Cargo.toml", "Cargo.lock", "LICENSE", "NOTICE", "build.rs",
          "assets", "src", "tests", "third_party/tinyasr", "packaging")
CHECKSUM = r"^sha256sums=\('[a-f0-9]{64}'\)$"


def archive() -> bytes:
    """Use tracked build inputs, canonical ordering, modes, owners and timestamps."""
    listing = subprocess.check_output(
        ["git", "ls-files", "--stage", "-z", "--", *INPUTS], cwd=ROOT
    )
    out = io.BytesIO()
    with gzip.GzipFile(fileobj=out, mode="wb", mtime=0) as compressed, \
            tarfile.open(fileobj=compressed, mode="w|", format=tarfile.GNU_FORMAT) as tar:
        for record in listing.decode().split("\0"):
            if not record:
                continue
            attrs, name = record.split("\t", 1)
            mode, _, stage = attrs.split()
            path = ROOT / name
            if path == RECIPE:
                continue  # The recipe travels alongside the tarball and pins its digest.
            if (mode not in {"100644", "100755"} or stage != "0" or not path.is_file()
                    or path.resolve() != path or path.stat().st_size > 8 * 1024 * 1024
                    or any(s in {".onnx", ".tzf", ".bin", ".so", ".blob", ".wav"}
                           for s in path.suffixes)):
                raise ValueError(f"Unexpected source archive member: {name}")
            info = tarfile.TarInfo(f"BRT-ArcVoice-{VERSION}/{name}")
            info.mode = int(mode, 8) & 0o777
            info.size = path.stat().st_size
            with path.open("rb") as f:
                tar.addfile(info, f)
    return out.getvalue()


def pin(recipe: str, data: bytes) -> str:
    updated, count = re.subn(CHECKSUM, f"sha256sums=('{hashlib.sha256(data).hexdigest()}')",
                             recipe, flags=re.MULTILINE)
    if count != 1:
        raise ValueError("Expected one SHA-256 pin in the Arch recipe")
    return updated


def verify(recipe: str, data: bytes) -> None:
    if (f"pkgver={VERSION}" not in recipe.splitlines()
            or 'source=("${pkgname}-${pkgver}-source.tar.gz")' not in recipe.splitlines()
            or recipe != pin(recipe, data)):
        raise ValueError("Arch source or version changed. Review it and run source_archive.py --pin.")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--pin", action="store_true", help="Update the reviewed PKGBUILD pin")
    parser.add_argument("--out", type=Path, help="Write the verified archive and matching PKGBUILD")
    args = parser.parse_args()
    data = archive()
    recipe = RECIPE.read_text()
    if args.pin:
        recipe = pin(recipe, data)
    verify(recipe, data)
    if args.pin and recipe != RECIPE.read_text():
        RECIPE.write_text(recipe)
    if args.out:
        args.out.mkdir(parents=True, exist_ok=True)
        for name, payload in [(NAME, data), ("PKGBUILD", recipe.encode())]:
            with (args.out / name).open("xb") as f:
                f.write(payload)
    print(f"{hashlib.sha256(data).hexdigest()}  {NAME}")


if __name__ == "__main__":
    main()
