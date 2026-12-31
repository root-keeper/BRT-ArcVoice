#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 ByReT (FqU)
"""Audit the complete local release set without executing an application package."""

import argparse
import hashlib
import io
from pathlib import Path, PurePosixPath
import re
import shutil
import subprocess
import tarfile

import source_archive as source

FORBIDDEN_SUBSTRINGS = (
    "libopenvino", "_dbm", "gemini.md", ".tzf", ".onnx", ".tpar", ".safetensors",
    ".gguf", "tokenizer.model", "v3_e2e_rnnt", "whisper-large", "config_v4.json",
    "config_v3.json", "arcvoice.log",
)
REQUIRED_DOC_MARKERS = ("LICENSE", "NOTICE", "THIRD-PARTY.txt", "tinyasr-LICENSE")
RUNTIME = "openvino-genai-2026.5.1.0-linux-x86_64-trimmed.tar"
STUB_BYTES = 944632
STUB_SHA256 = "617aa77314d57c8b8e4fae9c3f0b35af7b30d5529cb69e98f64f92510ed98a46"


def expected_names() -> set[str]:
    v = source.VERSION
    return {
        "PKGBUILD", source.NAME,
        f"brt-arcvoice_{v}_ubuntu24.04_amd64.deb", f"brt-arcvoice_{v}_debian13_amd64.deb",
        f"brt-arcvoice-{v}-1.fc42.x86_64.rpm", f"BRT-ArcVoice-{v}-x86_64.AppImage",
        f"brt-arcvoice-{v}-linux-x86_64.tar.gz", RUNTIME + ".gz", RUNTIME + ".zst",
    }


def verify_inventory(root: Path) -> None:
    for path in root.iterdir():
        if path.is_symlink() or not path.is_file():
            raise SystemExit(f"AUDIT FAIL: unexpected file type for {path.name}")
    actual = {p.name for p in root.iterdir()}
    difference = actual ^ (expected_names() | {"SHA256SUMS.txt"})
    if difference:
        raise SystemExit(f"AUDIT FAIL: missing or unexpected release entries: {sorted(difference)}")
    seen = set()
    for line in (root / "SHA256SUMS.txt").read_text().splitlines():
        record = re.fullmatch(r"([a-f0-9]{64})  (.+)", line)
        if not record or record[2] not in expected_names() or record[2] in seen:
            raise SystemExit("AUDIT FAIL: invalid checksum entry")
        name = record[2]
        with (root / name).open("rb") as f:
            if hashlib.file_digest(f, "sha256").hexdigest() != record[1]:
                raise SystemExit(f"AUDIT FAIL: checksum mismatch for {name}")
        seen.add(name)
    if seen != expected_names():
        raise SystemExit("AUDIT FAIL: incomplete release checksums")


def check_entries(pkg_name: str, entries: list[str], allow_openvino: bool = False,
                  source_code: bool = False) -> None:
    names = set()
    for entry in entries:
        path = PurePosixPath(entry)
        if path.is_absolute() or ".." in path.parts:
            raise SystemExit(f"AUDIT FAIL [{pkg_name}]: unsafe member path {entry!r}")
        names.add(path.name)
        lower = entry.lower()
        for bad in FORBIDDEN_SUBSTRINGS:
            if allow_openvino and bad == "libopenvino":
                continue
            if bad in lower:
                raise SystemExit(f"AUDIT FAIL [{pkg_name}]: forbidden entry {entry!r}")
        if lower.endswith((".bin", ".bin.gz", ".blob", ".pt", ".pth", ".cl_cache")):
            raise SystemExit(f"AUDIT FAIL [{pkg_name}]: forbidden binary asset {entry!r}")
    if allow_openvino:
        required = ("LICENSE", "runtime-third-party-programs.txt", "third-party-programs-genai.txt")
    elif source_code:
        required = ("LICENSE", "NOTICE", "THIRD-PARTY.txt", "Cargo.lock", "Cargo.toml", "main.rs")
    else:
        required = (*REQUIRED_DOC_MARKERS, "arc-voice", "arc-voice-toggle", "org.byret.ArcVoice.desktop")
    missing = set(required) - names
    if missing:
        raise SystemExit(f"AUDIT FAIL [{pkg_name}]: missing {sorted(missing)}")
    print(f"AUDIT PASS: {pkg_name} ({len(entries)} entries)")


def rpm_entries(path: Path) -> list[str]:
    if shutil.which("rpm"):
        cmd = ["rpm", "-qpl", str(path)]
    elif shutil.which("bsdtar"):
        cmd = ["bsdtar", "-tf", str(path)]
    else:
        raise SystemExit("AUDIT FAIL: rpm or bsdtar is required to inspect RPM contents")
    return [entry.removeprefix("/") for entry in subprocess.check_output(cmd, text=True).splitlines()]


def appimage_entries(path: Path) -> list[str]:
    # The verified Type-2 stub is followed by a single SquashFS filesystem.
    with path.open("rb") as f:
        if hashlib.sha256(f.read(STUB_BYTES)).hexdigest() != STUB_SHA256 or f.read(4) != b"hsqs":
            raise SystemExit(f"AUDIT FAIL: unexpected AppImage stub or offset in {path.name}")
    return subprocess.check_output(
        ["unsquashfs", "-o", str(STUB_BYTES), "-l", str(path)], text=True
    ).splitlines()


def inspect_package(path: Path) -> None:
    name = path.name
    if name.endswith(".deb"):
        raw = subprocess.check_output(["dpkg-deb", "--fsys-tarfile", str(path)])
        with tarfile.open(fileobj=io.BytesIO(raw)) as archive:
            entries = archive.getnames()
    elif name.endswith(".rpm"):
        entries = rpm_entries(path)
    elif name.endswith(".tar.gz"):
        with tarfile.open(path, "r:gz") as archive:
            entries = archive.getnames()
    elif name.endswith(".tar.zst"):
        entries = subprocess.check_output(["tar", "--zstd", "-tf", str(path)], text=True).splitlines()
    elif name.endswith(".AppImage"):
        entries = appimage_entries(path)
    else:
        raise SystemExit(f"AUDIT FAIL: unexpected package {name}")
    check_entries(name, entries, name.startswith(RUNTIME), name == source.NAME)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("dist", type=Path)
    root = parser.parse_args().dist.resolve(strict=True)
    verify_inventory(root)
    data = (root / source.NAME).read_bytes()
    recipe = (root / "PKGBUILD").read_text()
    source.verify(recipe, data)
    if recipe != source.RECIPE.read_text() or data != source.archive():
        raise SystemExit("AUDIT FAIL: source or recipe differs from the checkout")
    for name in sorted(expected_names() - {"PKGBUILD"}):
        inspect_package(root / name)
    print(f"ALL {len(expected_names())} RELEASE FILES AND THEIR CHECKSUMS PASSED.")


if __name__ == "__main__":
    main()
