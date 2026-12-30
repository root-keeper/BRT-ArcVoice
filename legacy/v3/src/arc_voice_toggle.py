#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 ByReT (FqU)
"""Fast IPC toggle helper for KDE Global Shortcuts (Ctrl+Alt+S)."""

import os
import locale
import socket
import subprocess
import sys
from pathlib import Path

BASE_DIR = Path(__file__).resolve().parent
RUNTIME_DIR = Path(os.environ.get("XDG_RUNTIME_DIR") or f"/run/user/{os.getuid()}")
SOCK_PATH = RUNTIME_DIR / "arc_voice.sock"


def _launch_script() -> Path:
    for candidate in (BASE_DIR / "launch_linux.sh", BASE_DIR.parent / "scripts" / "launch_linux.sh"):
        if candidate.exists():
            return candidate
    return BASE_DIR / "launch_linux.sh"


def main() -> int:
    if SOCK_PATH.exists():
        try:
            with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as s:
                s.settimeout(1.5)
                s.connect(str(SOCK_PATH))
                s.sendall(b"toggle\n")
                s.recv(64)
            return 0
        except Exception:
            pass

    russian = (locale.getlocale()[0] or "").startswith("ru")
    # Daemon not running yet -> start minimized in background and notify
    subprocess.Popen(
        ["/bin/bash", str(_launch_script()), "--minimized"],
        stdin=subprocess.DEVNULL,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
        start_new_session=True,
    )
    try:
        subprocess.run(
            ["notify-send", "-a", "ArcVoice Linux", "ArcVoice", "Запуск…" if russian else "Starting…"],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
            timeout=3,
        )
    except (FileNotFoundError, subprocess.SubprocessError):
        pass
    return 0


if __name__ == "__main__":
    sys.exit(main())
