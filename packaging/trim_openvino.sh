#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 ByReT (FqU)
#
# Build a trimmed, patchelf-patched OpenVINO GenAI 2026.5.1.0 runtime archive
# (.tar.zst and .tar.gz) preserving all upstream Intel Apache-2.0 notices.
set -euo pipefail

OV_SRC="$1"   # extracted official Intel archive root
OUT_DIR="$2"
VER="${3:-2026.5.1.0}"

STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT

ROOT_NAME="openvino-genai-${VER}-linux-x86_64-trimmed"
DEST="$STAGE/$ROOT_NAME"
mkdir -p "$DEST/lib" "$DEST/licenses"

LIB_SRC="$OV_SRC/runtime/lib/intel64"
TBB_SRC="$OV_SRC/runtime/3rdparty/tbb/lib"

# Copy required Core + GenAI + GPU + CPU + Tokenizers + IR/GGUF frontends + GPU cache.json
PATTERNS=(
  "libopenvino.so*"
  "libopenvino_c.so*"
  "libopenvino_genai.so*"
  "libopenvino_genai_c.so*"
  "libopenvino_ir_frontend.so*"
  "libopenvino_gguf_frontend.so*"
  "libopenvino_tokenizers.so*"
  "libopenvino_intel_gpu_plugin.so*"
  "libopenvino_intel_cpu_plugin.so*"
  "cache.json"
  "plugins.xml"
)

for pat in "${PATTERNS[@]}"; do
  for f in "$LIB_SRC"/$pat; do
    if [ -e "$f" ] || [ -L "$f" ]; then
      cp -a "$f" "$DEST/lib/"
    fi
  done
done

# Ensure canonical unversioned symlink exists for IR frontend (used by preloader)
if [ ! -e "$DEST/lib/libopenvino_ir_frontend.so" ] && [ -e "$DEST/lib/libopenvino_ir_frontend.so.2651" ]; then
  ln -s libopenvino_ir_frontend.so.2651 "$DEST/lib/libopenvino_ir_frontend.so"
fi

# Copy oneTBB runtime libraries into the same flat lib/ directory so $ORIGIN resolves everything
for pat in "libtbb.so*" "libtbbbind_2_5.so*" "libtbbmalloc*.so*" "libhwloc.so*"; do
  for f in "$TBB_SRC"/$pat; do
    if [ -e "$f" ] || [ -L "$f" ]; then
      cp -a "$f" "$DEST/lib/"
    fi
  done
done

# Patch RUNPATH=$ORIGIN on every real .so file (Intel ships without RPATH/RUNPATH)
find "$DEST/lib" -maxdepth 1 -type f -name '*.so*' -print0 | while IFS= read -r -d '' so; do
  chmod u+w "$so"
  patchelf --set-rpath '$ORIGIN' "$so"
done

# Preserve all upstream Intel licenses and third-party notices
cp -a "$OV_SRC/docs/licensing/"* "$DEST/licenses/"

echo "Trimmed OpenVINO uncompressed size: $(du -sh "$DEST" | awk '{print $1}')"

TAR_ZST="${OUT_DIR}/${ROOT_NAME}.tar.zst"
TAR_GZ="${OUT_DIR}/${ROOT_NAME}.tar.gz"

tar -C "$STAGE" -cf - "$ROOT_NAME" | zstd -T2 -19 -o "$TAR_ZST"
tar -C "$STAGE" -czf "$TAR_GZ" "$ROOT_NAME"

ls -lh "$TAR_ZST" "$TAR_GZ"
