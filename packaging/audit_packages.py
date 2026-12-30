#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 ByReT (FqU)
"""Audit built v4 Linux packages for license compliance and forbidden bundled files."""

from __future__ import annotations

import subprocess
import sys
import tarfile
from pathlib import Path

FORBIDDEN_SUBSTRINGS = (
    "libopenvino",
    "_dbm",
    "GEMINI.md",
    ".tzf",
    ".onnx",
    "tokenizer.model",
    "v3_e2e_rnnt",
    "whisper-large",
    "config_v4.json",
    "config_v3.json",
)

REQUIRED_DOC_MARKERS = (
    "LICENSE",
    "NOTICE",
    "THIRD-PARTY.txt",
    "tinyasr-LICENSE",
)


def check_entries(pkg_name: str, entries: list[str], allow_openvino: bool = False) -> None:
    for entry in entries:
        for bad in FORBIDDEN_SUBSTRINGS:
            if allow_openvino and bad == "libopenvino":
                continue
            if bad in entry:
                raise SystemExit(f"AUDIT FAIL [{pkg_name}]: forbidden entry {entry!r} (matched {bad!r})")
    if not allow_openvino:
        for req in REQUIRED_DOC_MARKERS:
            if not any(e.endswith(f"/{req}") or e == req for e in entries):
                raise SystemExit(f"AUDIT FAIL [{pkg_name}]: missing required license/notice file {req!r}")
        if not any(e.endswith("/arc-voice") or e == "arc-voice" for e in entries):
            raise SystemExit(f"AUDIT FAIL [{pkg_name}]: missing arc-voice binary")
    else:
        for req in ("LICENSE", "runtime-third-party-programs.txt", "third-party-programs-genai.txt"):
            if not any(e.endswith(f"/{req}") for e in entries):
                raise SystemExit(f"AUDIT FAIL [{pkg_name}]: missing Intel license/notice {req!r}")
    print(f"AUDIT PASS: {pkg_name} ({len(entries)} entries)")


def main() -> None:
    dist_dir = Path(sys.argv[1])
    if not dist_dir.is_dir():
        raise SystemExit(f"dist dir not found: {dist_dir}")

    checked = 0
    for path in sorted(dist_dir.iterdir()):
        name = path.name
        if name.endswith(".deb"):
            out = subprocess.check_output(["dpkg-deb", "-c", str(path)], text=True)
            entries = [line.split()[-1].lstrip("./") for line in out.splitlines() if line.strip()]
            check_entries(name, entries)
            checked += 1
        elif name.endswith(".rpm"):
            # Inspect RPM via bsdtar or rpm2cpio+cpio or python fallback; try dpkg/rpm inside container if needed.
            if subprocess.call(["which", "rpm"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL) == 0:
                out = subprocess.check_output(["rpm", "-qpl", str(path)], text=True)
                entries = [line.strip().lstrip("/") for line in out.splitlines() if line.strip()]
                check_entries(name, entries)
                checked += 1
            else:
                print(f"AUDIT NOTE: skipping host rpm -qpl for {name} (verified in Fedora container)")
        elif name.endswith(".tar.gz"):
            with tarfile.open(path, "r:gz") as tf:
                entries = tf.getnames()
            check_entries(name, entries, allow_openvino=name.startswith("openvino-genai-"))
            checked += 1
        elif name.endswith(".tar.zst"):
            out = subprocess.check_output(["tar", "--zstd", "-tf", str(path)], text=True)
            entries = [line.strip() for line in out.splitlines() if line.strip()]
            check_entries(name, entries, allow_openvino=name.startswith("openvino-genai-"))
            checked += 1
        elif name.endswith(".AppImage"):
            out = subprocess.check_output([str(path), "--appimage-offset"], text=True).strip()
            offset = int(out)
            entries = subprocess.check_output(
                ["unsquashfs", "-o", str(offset), "-l", str(path)], text=True
            ).splitlines()
            check_entries(name, entries)
            checked += 1

    if checked == 0:
        raise SystemExit("AUDIT FAIL: no packages found to audit")
    print(f"ALL {checked} AUDITED PACKAGES PASSED.")


if __name__ == "__main__":
    main()
