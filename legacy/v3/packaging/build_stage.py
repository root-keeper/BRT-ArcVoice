#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 ByReT (FqU)
"""Assemble a symlink-free ArcVoice runtime tree from uv.lock.

The application sources are copied unchanged. install_linux.sh is not run.
"""

from __future__ import annotations

import os
import re
import shutil
import stat
import subprocess
import sys
import tarfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PACKAGING = ROOT / "packaging"
WORK = PACKAGING / "work"
STAGE = PACKAGING / "stage"
DIST = ROOT / "dist"
VERSION = "3.0.0"
PYTHON_VERSION = "3.14.10"
PREFIX = Path("usr/lib/brt-arcvoice")
APP_FILES = (
    "src/arc_voice_linux.py",
    "src/arc_voice_toggle.py",
    "src/model_dialog.py",
    "src/model_store.py",
    "src/snapshots.json",
    "assets/icon_ready.png",
    "assets/icon_rec.png",
)
DOC_FILES = (
    "README.md",
    "docs/PACKAGING.md",
    "docs/MODEL_SOURCE.md",
    "LICENSE",
    "NOTICE",
    "CORRESPONDING-SOURCE.txt",
)
FORBIDDEN_PARTS = {
    ".venv",
    ".git",
    "models",
    "__pycache__",
    ".cache",
}
FORBIDDEN_NAMES = {
    "config_v3.json",
    "install_linux.sh",
    ".env",
    "GEMINI.md",
    "ARCVOICE_RELEASE_READINESS.md",
}
FORBIDDEN_SUFFIXES = {".wav", ".m4a", ".blob", ".cl_cache", ".log", ".partial", ".lock", ".pyc", ".pyo"}
GLIBC_LIMIT = (2, 41)


def run(cmd: list[str], **kwargs) -> None:
    print("+", " ".join(cmd), flush=True)
    subprocess.run(cmd, check=True, **kwargs)


def copy_file(src: Path, dst: Path) -> None:
    dst.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(src, dst)


def flatten_symlinks(root: Path) -> None:
    for _ in range(8):
        links = [path for path in root.rglob("*") if path.is_symlink()]
        if not links:
            return
        for link in links:
            target = link.resolve()
            if not target.exists():
                raise SystemExit(f"dangling symlink: {link} -> {os.readlink(link)}")
            link.unlink()
            if target.is_dir():
                shutil.copytree(target, link, symlinks=False)
            else:
                shutil.copyfile(target, link)
    raise SystemExit(f"symlinks remain under {root}")


def normalize_modes(root: Path) -> None:
    for path in root.rglob("*"):
        if path.is_symlink():
            raise SystemExit(f"symlink survived: {path}")
        mode = stat.S_IMODE(path.stat().st_mode)
        if path.is_dir():
            path.chmod(0o755)
            continue
        path.chmod(0o755 if mode & 0o111 else 0o644)


def max_glibc(path: Path) -> tuple[int, int] | None:
    if path.stat().st_size < 4:
        return None
    with path.open("rb") as handle:
        if handle.read(4) != b"\x7fELF":
            return None
    completed = subprocess.run(
        ["objdump", "-T", str(path)],
        capture_output=True,
        text=True,
        check=False,
    )
    if completed.returncode != 0:
        return None
    found: tuple[int, int] | None = None
    for match in re.finditer(r"GLIBC_(\d+)\.(\d+)", completed.stdout):
        version = (int(match.group(1)), int(match.group(2)))
        if found is None or version > found:
            found = version
    return found


def audit(stage: Path) -> None:
    highest: tuple[int, int] | None = None
    highest_path = ""
    for path in stage.rglob("*"):
        if path.is_symlink():
            raise SystemExit(f"symlink in stage: {path}")
        relative = path.relative_to(stage)
        if any(part in FORBIDDEN_PARTS for part in relative.parts):
            raise SystemExit(f"forbidden path in stage: {relative}")
        if path.name in FORBIDDEN_NAMES or path.suffix in FORBIDDEN_SUFFIXES:
            raise SystemExit(f"forbidden file in stage: {relative}")
        if path.is_file():
            mode = stat.S_IMODE(path.stat().st_mode)
            if mode > 0o755:
                raise SystemExit(f"mode {mode:04o} on {relative}")
            version = max_glibc(path)
            if version and (highest is None or version > highest):
                highest = version
                highest_path = str(relative)
    if highest and highest > GLIBC_LIMIT:
        raise SystemExit(
            f"{highest_path} needs GLIBC_{highest[0]}.{highest[1]}, above Debian 13"
        )
    dbm_hits = list(stage.rglob("_dbm*.so"))
    if dbm_hits:
        raise SystemExit(f"AGPL-3.0 Berkeley DB module leaked into stage: {dbm_hits}")
    uv_lock = stage / PREFIX / "runtime" / "lib" / "python3.14" / "site-packages" / ".lock"
    if uv_lock.exists():
        raise SystemExit(f"uv lock file remained in stage: {uv_lock}")
    doc = stage / "usr/share/doc/brt-arcvoice"
    for req in ("LICENSE", "NOTICE", "THIRD-PARTY.txt", "CORRESPONDING-SOURCE.txt"):
        if not (doc / req).is_file():
            raise SystemExit(f"missing required license/notice file in stage: {doc / req}")
    print(f"glibc ceiling: {highest} from {highest_path}", flush=True)


def ldd_plugin_report(stage: Path) -> str:
    plugins = sorted((stage / PREFIX / "runtime").rglob("libqwayland*.so"))
    if not plugins:
        raise SystemExit("PySide6 Wayland platform plugin was not installed")
    lines = []
    required = (
        "libGL.so.1",
        "libEGL.so.1",
        "libwayland-client.so.0",
        "libxkbcommon.so.0",
        "libxcb-cursor.so.0",
        "libglib-2.0.so.0",
        "libc.so.6",
    )
    for plugin in plugins:
        completed = subprocess.run(
            ["ldd", str(plugin)],
            capture_output=True,
            text=True,
            check=False,
        )
        lines.append(f"## {plugin.relative_to(stage)}")
        lines.append(completed.stdout or completed.stderr)
        missing = [name for name in required if f"{name} =>" not in completed.stdout and f"{name} (" not in completed.stdout]
        # ldd prints "libGL.so.1 => /path" or "not found"
        not_found = [
            line.strip()
            for line in completed.stdout.splitlines()
            if "not found" in line
        ]
        if not_found:
            raise SystemExit("unresolved libraries for Wayland plugin:\n" + "\n".join(not_found))
        absent = [name for name in required if name not in completed.stdout]
        if absent:
            lines.append("host libraries not referenced by this plugin: " + ", ".join(absent))
    return "\n".join(lines)


def write_text(path: Path, text: str, mode: int) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text, encoding="utf-8", newline="\n")
    path.chmod(mode)


def _read_metadata_field(lines: list[str], key: str) -> str:
    prefix = f"{key}: "
    for line in lines:
        if not line:
            break
        if line.startswith(prefix):
            return line.split(": ", 1)[1].strip()
    return ""


def _read_license_classifiers(lines: list[str]) -> str:
    found = []
    for line in lines:
        if not line:
            break
        if line.startswith("Classifier: License ::"):
            found.append(line.split("License :: ", 1)[1].strip())
    return "; ".join(found)


def collect_licenses(source_python: Path, runtime: Path, doc_dir: Path) -> str:
    licenses_dir = doc_dir / "licenses"
    licenses_dir.mkdir(parents=True, exist_ok=True)
    copied_notes: list[str] = []

    # CPython / python-build-standalone license texts
    for candidate in (
        source_python / "lib" / "python3.14" / "LICENSE.txt",
        source_python / "LICENSE.txt",
        source_python / "share" / "licenses",
    ):
        if candidate.is_file():
            dst = licenses_dir / "cpython" / candidate.name
            copy_file(candidate, dst)
            copied_notes.append(f"CPython {PYTHON_VERSION}  PSF-2.0 (licenses/cpython/{candidate.name})")
        elif candidate.is_dir():
            for item in sorted(candidate.rglob("*")):
                if item.is_file():
                    rel = item.relative_to(candidate)
                    copy_file(item, licenses_dir / "cpython" / rel)
                    copied_notes.append(f"CPython {PYTHON_VERSION}  licenses/cpython/{rel}")

    rows = []
    for meta in sorted(runtime.rglob("METADATA")):
        dist_info = meta.parent
        if not dist_info.name.endswith(".dist-info"):
            continue
        lines = meta.read_text(encoding="utf-8", errors="replace").splitlines()
        name = _read_metadata_field(lines, "Name")
        version = _read_metadata_field(lines, "Version")
        license_expr = (
            _read_metadata_field(lines, "License-Expression")
            or _read_metadata_field(lines, "License")
            or _read_license_classifiers(lines)
        )
        rows.append(f"{name} {version}  {license_expr or 'see licenses/'}")
        safe_dir = re.sub(r"[^A-Za-z0-9._-]+", "_", f"{name}-{version}")
        for entry in sorted(dist_info.rglob("*")):
            if not entry.is_file():
                continue
            rel = entry.relative_to(dist_info)
            upper = entry.name.upper()
            in_lic = any(part.lower() in ("licenses", "license") for part in rel.parts[:-1])
            if in_lic or upper.startswith(("LICENSE", "NOTICE", "COPYING", "THIRD-PARTY", "THIRD_PARTY")):
                copy_file(entry, licenses_dir / safe_dir / rel)

    # PySide6_Essentials and shiboken6 wheels omit full license texts in dist-info.
    # Copy LGPL-3.0, GPL-3.0 (Qt/PySide6), and LGPL-2.1 (NumPy libquadmath) from
    # Debian common-licenses when present on the build host.
    common_licenses = Path("/usr/share/common-licenses")
    if common_licenses.is_dir():
        for fname in ("LGPL-3", "GPL-3"):
            src_lic = common_licenses / fname
            if src_lic.is_file():
                copy_file(src_lic, licenses_dir / "qt-pyside6" / f"{fname}.txt")
        lgpl21 = common_licenses / "LGPL-2.1"
        if lgpl21.is_file():
            copy_file(lgpl21, licenses_dir / "numpy-2.5.4" / "LGPL-2.1.txt")

    # Also copy OpenVINO top-level license/third-party files if present outside dist-info
    site = runtime / "lib" / "python3.14" / "site-packages"
    for pkg in ("openvino", "openvino_genai", "openvino_tokenizers", "PySide6", "shiboken6", "numpy"):
        pkg_dir = site / pkg
        if not pkg_dir.is_dir():
            continue
        for entry in sorted(pkg_dir.iterdir()):
            if entry.is_file() and entry.name.upper().startswith(("LICENSE", "NOTICE", "COPYING", "THIRD-PARTY", "THIRD_PARTY")):
                copy_file(entry, licenses_dir / pkg / entry.name)

    body = "\n".join(rows)
    cpy = "\n".join(copied_notes) if copied_notes else f"CPython {PYTHON_VERSION}  PSF-2.0 (see python.org license)"
    return (
        "Third-party runtime and Python distributions bundled with BRT™ ArcVoice.\n"
        "BRT™ ArcVoice source code is licensed under GPL-3.0-or-later (see LICENSE).\n"
        "Combined Linux binary packages bundling Qt/PySide6 6.12.0 are distributed\n"
        "under GNU GPL version 3 (GPL-3.0). Third-party components retain their\n"
        "original licenses under licenses/ and inside each wheel's dist-info.\n\n"
        "Unused CPython lib-dynload/_dbm.cpython-314-x86_64-linux-gnu.so (Oracle\n"
        "Berkeley DB 6.0.19, AGPL-3.0) is stripped from this package.\n"
        "Model weights are not included and are NOT relicensed under GPL\n"
        "(Whisper: MIT, Qwen3-ASR: Apache-2.0).\n\n"
        "## Python Runtime\n"
        f"{cpy}\n\n"
        "## Bundled Python Distributions\n"
        f"{body}\n"
    )


def main() -> None:
    uv = shutil.which("uv")
    if not uv:
        raise SystemExit("uv is not on PATH")
    if STAGE.exists():
        shutil.rmtree(STAGE)
    STAGE.mkdir(parents=True)
    run([uv, "python", "install", PYTHON_VERSION])
    installs = sorted((WORK / "python-install").glob(f"cpython-{PYTHON_VERSION}-linux-x86_64-gnu"))
    if len(installs) != 1:
        raise SystemExit(f"expected one CPython install, found {installs}")
    source_python = installs[0]
    runtime = STAGE / PREFIX / "runtime"
    copy_file(source_python / "bin" / "python3.14", runtime / "bin" / "python3.14")
    (runtime / "bin" / "python3.14").chmod(0o755)
    libpython = source_python / "lib" / "libpython3.14.so.1.0"
    copy_file(libpython, runtime / "lib" / "libpython3.14.so.1.0")
    copy_file(libpython, runtime / "lib" / "python3.14" / "lib" / "libpython3.14.so.1.0")
    shutil.copytree(
        source_python / "lib" / "python3.14",
        runtime / "lib" / "python3.14",
        ignore=shutil.ignore_patterns("site-packages", "__pycache__", "*.pyc"),
        dirs_exist_ok=True,
    )
    for relative in (
        "lib/python3.14/lib-dynload/_tkinter.cpython-314-x86_64-linux-gnu.so",
        "lib/python3.14/lib-dynload/_dbm.cpython-314-x86_64-linux-gnu.so",
        "lib/python3.14/tkinter",
        "lib/python3.14/idlelib",
        "lib/python3.14/turtledemo",
        "lib/python3.14/ensurepip",
    ):
        target = runtime / relative
        if target.is_dir():
            shutil.rmtree(target)
        elif target.exists():
            target.unlink()

    requirements = WORK / "requirements.txt"
    run(
        [
            uv, "export", "--locked", "--no-dev", "--no-emit-project",
            "--no-header", "--output-file", str(requirements),
        ],
        cwd=ROOT,
    )
    site = runtime / "lib" / "python3.14" / "site-packages"
    site.mkdir(parents=True, exist_ok=True)
    run(
        [
            uv, "pip", "install",
            "--python", str(runtime / "bin" / "python3.14"),
            "--target", str(site),
            "--require-hashes",
            "--only-binary", ":all:",
            "--link-mode", "copy",
            "--no-deps",
            "-r", str(requirements),
        ]
    )
    # uv export already pins the full tree; --no-deps keeps the installer
    # from selecting anything outside that file. The file lists every package.

    app = STAGE / PREFIX / "app"
    app.mkdir(parents=True)
    for rel in APP_FILES:
        copy_file(ROOT / rel, app / Path(rel).name)
    write_text(
        app / "launch_linux.sh",
        """#!/bin/sh
set -eu
APP="$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)"
ROOT="$(CDPATH= cd -- "$APP/.." && pwd)"
export LD_LIBRARY_PATH="$ROOT/runtime/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export PYTHONDONTWRITEBYTECODE=1
export PYTHONPYCACHEPREFIX="${XDG_CACHE_HOME:-${HOME:-/tmp}/.cache}/arcvoice/pyc"
exec "$ROOT/runtime/bin/python3.14" "$APP/arc_voice_linux.py" "$@"
""",
        0o755,
    )
    copy_file(PACKAGING / "kde-setup.sh", STAGE / PREFIX / "kde-setup.sh")
    (STAGE / PREFIX / "kde-setup.sh").chmod(0o755)
    copy_file(PACKAGING / "packaging_check.py", STAGE / PREFIX / "packaging_check.py")
    write_text(
        STAGE / "usr/bin/arc-voice",
        "#!/bin/sh\nset -eu\nexec /usr/lib/brt-arcvoice/app/launch_linux.sh \"$@\"\n",
        0o755,
    )
    write_text(
        STAGE / "usr/bin/arc-voice-toggle",
        """#!/bin/sh
set -eu
export LD_LIBRARY_PATH="/usr/lib/brt-arcvoice/runtime/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export PYTHONDONTWRITEBYTECODE=1
export PYTHONPYCACHEPREFIX="${XDG_CACHE_HOME:-${HOME:-/tmp}/.cache}/arcvoice/pyc"
exec /usr/lib/brt-arcvoice/runtime/bin/python3.14 /usr/lib/brt-arcvoice/app/arc_voice_toggle.py "$@"
""",
        0o755,
    )
    icon = STAGE / "usr/share/icons/hicolor/48x48/apps/arc-voice.png"
    copy_file(ROOT / "assets/icon_ready.png", icon)
    write_text(
        STAGE / "usr/share/applications/arc-voice.desktop",
        """[Desktop Entry]
Type=Application
Version=1.0
Name=ArcVoice Linux
Comment=Local speech-to-text on Intel GPU
Exec=/usr/bin/arc-voice
Icon=/usr/share/icons/hicolor/48x48/apps/arc-voice.png
Terminal=false
Categories=Utility;AudioVideo;
StartupNotify=false
""",
        0o644,
    )
    write_text(
        STAGE / "usr/share/applications/arcvoice-toggle.desktop",
        """[Desktop Entry]
Type=Application
Version=1.0
Name=ArcVoice: Запись / Стоп
Comment=Переключить запись голоса ArcVoice
Exec=/usr/bin/arc-voice-toggle
Icon=/usr/share/icons/hicolor/48x48/apps/arc-voice.png
Terminal=false
NoDisplay=true
StartupNotify=false
""",
        0o644,
    )
    doc = STAGE / "usr/share/doc/brt-arcvoice"
    for rel in DOC_FILES:
        copy_file(ROOT / rel, doc / Path(rel).name)
    copy_file(PACKAGING / "HOST-REQUIREMENTS.txt", doc / "HOST-REQUIREMENTS.txt")

    for cache in runtime.rglob("__pycache__"):
        shutil.rmtree(cache)
    for compiled in list(runtime.rglob("*.pyc")):
        compiled.unlink()
    uv_lock = site / ".lock"
    if uv_lock.exists():
        uv_lock.unlink()
    flatten_symlinks(STAGE)
    write_text(doc / "THIRD-PARTY.txt", collect_licenses(source_python, runtime, doc), 0o644)
    report = ldd_plugin_report(STAGE)
    write_text(doc / "wayland-ldd.txt", report + "\n", 0o644)
    normalize_modes(STAGE)
    audit(STAGE)

    env = os.environ.copy()
    env["LD_LIBRARY_PATH"] = str(runtime / "lib")
    env["PYTHONPATH"] = str(ROOT / "src") + (os.pathsep + env["PYTHONPATH"] if env.get("PYTHONPATH") else "")
    env.setdefault("QT_QPA_PLATFORM", "offscreen")
    run(
        [str(runtime / "bin/python3.14"), "-m", "unittest", "discover", "-v", "-s", str(ROOT / "tests"), "-p", "test_*.py"],
        cwd=ROOT,
        env=env,
    )
    run([str(runtime / "bin/python3.14"), str(STAGE / PREFIX / "packaging_check.py")], env=env)
    devices = subprocess.run(
        [
            str(runtime / "bin/python3.14"),
            "-c",
            "import openvino as ov; print(ov.Core().available_devices)",
        ],
        cwd=ROOT,
        env=env,
        capture_output=True,
        text=True,
        check=False,
    )
    device_text = (devices.stdout or "") + (devices.stderr or "")
    write_text(
        doc / "openvino-devices.txt",
        "Build-host OpenVINO device list. It is not a property of the package\n"
        "and it is not a GPU inference result. CPU is not a fallback in the app.\n"
        f"exit={devices.returncode}\n{device_text}",
        0o644,
    )
    for cache in STAGE.rglob("__pycache__"):
        if cache.is_dir():
            shutil.rmtree(cache)
    normalize_modes(STAGE)

    portable_root = WORK / "portable"
    if portable_root.exists():
        shutil.rmtree(portable_root)
    payload = portable_root / f"brt-arcvoice-{VERSION}-linux-x86_64"
    shutil.copytree(STAGE, payload / "root-prefix")
    # Ship the stage paths inside the archive so one launcher works extracted.
    extracted = payload
    shutil.move(str(payload / "root-prefix" / "usr"), str(extracted / "usr"))
    (payload / "root-prefix").rmdir()
    write_text(
        extracted / "arc-voice",
        """#!/bin/sh
set -eu
ROOT="$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)"
exec "$ROOT/usr/lib/brt-arcvoice/app/launch_linux.sh" "$@"
""",
        0o755,
    )
    write_text(
        extracted / "arc-voice-toggle",
        """#!/bin/sh
set -eu
ROOT="$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)"
export LD_LIBRARY_PATH="$ROOT/usr/lib/brt-arcvoice/runtime/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export PYTHONDONTWRITEBYTECODE=1
export PYTHONPYCACHEPREFIX="${XDG_CACHE_HOME:-${HOME:-/tmp}/.cache}/arcvoice/pyc"
exec "$ROOT/usr/lib/brt-arcvoice/runtime/bin/python3.14" \\
    "$ROOT/usr/lib/brt-arcvoice/app/arc_voice_toggle.py" "$@"
""",
        0o755,
    )
    for name in ("LICENSE", "NOTICE", "THIRD-PARTY.txt", "CORRESPONDING-SOURCE.txt"):
        copy_file(doc / name, extracted / name)
        (extracted / name).chmod(0o644)
    write_text(
        extracted / "README-PORTABLE.txt",
        Path(PACKAGING / "HOST-REQUIREMENTS.txt").read_text(encoding="utf-8")
        + "\nRun ./arc-voice from this directory.\n"
        + "Linux is the only officially supported platform. This archive is not a Windows build.\n",
        0o644,
    )
    DIST.mkdir(parents=True, exist_ok=True)
    archive = DIST / f"brt-arcvoice-{VERSION}-linux-x86_64.tar.gz"
    if archive.exists():
        archive.unlink()
    with tarfile.open(archive, "w:gz") as tar:
        tar.add(extracted, arcname=extracted.name)
    print(f"stage: {STAGE}", flush=True)
    print(f"portable: {archive}", flush=True)


if __name__ == "__main__":
    try:
        main()
    except subprocess.CalledProcessError as exc:
        sys.exit(exc.returncode)
