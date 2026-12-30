#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 ByReT (FqU)
# Build the Linux stage tree and the portable archive.
# Does not install the application and does not run install_linux.sh.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

UV_VERSION="0.13.10"
UV_SHA256="bf65ac1a0af10f92c522d91ac096c7c0a39657647b155577e7836c2cbbb4526c"
TOOL="$ROOT/packaging/work/uv-${UV_VERSION}"

mkdir -p "$TOOL"
if [[ ! -x "$TOOL/uv" ]]; then
    archive="$(mktemp)"
    curl -fsSL -o "$archive" \
        "https://github.com/astral-sh/uv/releases/download/${UV_VERSION}/uv-x86_64-unknown-linux-gnu.tar.gz"
    echo "${UV_SHA256}  ${archive}" | sha256sum -c -
    tar -xzf "$archive" -C "$TOOL" --strip-components=1
    rm -f "$archive"
fi

export PATH="$TOOL:${PATH}"
export UV_PYTHON_INSTALL_DIR="$ROOT/packaging/work/python-install"
export UV_CACHE_DIR="$ROOT/packaging/work/uv-cache"
export UV_PYTHON_PREFERENCE="only-managed"
export UV_LINK_MODE="copy"

exec python3 "$ROOT/packaging/build_stage.py"
