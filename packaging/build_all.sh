#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 ByReT (FqU)
#
# Reproducible headless Podman build pipeline for BRT ArcVoice v4:
#   - Ubuntu 24.04 LTS .deb (glibc 2.39, GTK 4.14, libadwaita 1.5)
#   - Debian 13/14 .deb (glibc 2.41)
#   - Fedora 42 .rpm
#   - Portable AppImage (Ubuntu 24.04 base) + portable .tar.gz fallback
#   - Trimmed patchelf-patched OpenVINO GenAI 2026.5.1.0 runtime (.tar.zst & .tar.gz)
#   - Arch Linux PKGBUILD copy + SHA256SUMS
#
# Strictly sequential and capped at <= 4.5 GiB RAM per container (`CARGO_BUILD_JOBS=2`).
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CACHE_BASE="${ARCVOICE_CACHE_BASE:-/home/fqu/.cache/arcvoice-v4-spike}"
PODMAN_ROOT="${CACHE_BASE}/podman-storage"
PODMAN_RUN="${CACHE_BASE}/podman-run"
RUSTUP_CACHE="${CACHE_BASE}/podman-rustup"
CARGO_CACHE="${CACHE_BASE}/cargo-home"
OV_SRC="${ARCVOICE_OV_SRC:-${CACHE_BASE}/openvino/openvino_genai_ubuntu24_2026.5.1.0_x86_64}"
DIST_DIR="${ARCVOICE_DIST_DIR:-${CACHE_BASE}/dist-v4}"
APPIMAGE_RT_DIR="${CACHE_BASE}/appimage-runtime"
MEM_LIMIT="${ARCVOICE_MEM_LIMIT:-4500m}"
SWAP_LIMIT="${ARCVOICE_SWAP_LIMIT:-6g}"
VERSION="4.0.0"

mkdir -p "$PODMAN_ROOT" "$PODMAN_RUN" "$RUSTUP_CACHE" "$CARGO_CACHE" "$DIST_DIR" "$APPIMAGE_RT_DIR" \
  "${CACHE_BASE}/target-ubuntu24" "${CACHE_BASE}/target-debian13" "${CACHE_BASE}/target-fedora"

PODMAN=(podman --root "$PODMAN_ROOT" --runroot "$PODMAN_RUN")

echo "=== [1/6] Ensuring AppImage Type-2 x86_64 runtime stub ==="
RT_STUB="${APPIMAGE_RT_DIR}/runtime-x86_64"
if [ ! -s "$RT_STUB" ]; then
  curl -fL --retry 3 \
    -o "$RT_STUB" \
    "https://github.com/AppImage/type2-runtime/releases/download/continuous/runtime-x86_64"
  chmod 0755 "$RT_STUB"
fi

echo "=== [2/6] Building Ubuntu 24.04 container image ==="
"${PODMAN[@]}" build --memory="$MEM_LIMIT" --memory-swap="$SWAP_LIMIT" \
  -t arcvoice-builder:ubuntu24 -f "${REPO_ROOT}/packaging/Containerfile.ubuntu24" "$REPO_ROOT"

echo "=== [3/6] Building Ubuntu 24.04 .deb + AppImage + .tar.gz + trimmed OpenVINO ==="
"${PODMAN[@]}" run --rm \
  --memory="$MEM_LIMIT" --memory-swap="$SWAP_LIMIT" \
  -e CARGO_BUILD_JOBS=2 \
  -e CARGO_INCREMENTAL=0 \
  -e RUSTFLAGS="-C link-arg=-Wl,--no-keep-memory" \
  -v "${REPO_ROOT}:/src:ro" \
  -v "${RUSTUP_CACHE}:/opt/rustup" \
  -v "${CARGO_CACHE}:/opt/cargo" \
  -v "${CACHE_BASE}/target-ubuntu24:/target" \
  -v "${OV_SRC}:/ov-src:ro" \
  -v "${APPIMAGE_RT_DIR}:/appimage-rt:ro" \
  -v "${DIST_DIR}:/dist" \
  arcvoice-builder:ubuntu24 bash -euo pipefail -c '
    if [ ! -x /opt/rustup/toolchains/stable-x86_64-unknown-linux-gnu/bin/rustc ]; then
      curl --proto "=https" --tlsv1.2 -sSf https://sh.rustup.rs \
        | sh -s -- -y --no-modify-path --profile minimal --default-toolchain stable
    fi
    rustc --version
    CARGO_TARGET_DIR=/target cargo build --release --locked --manifest-path /src/Cargo.toml
    bash /src/packaging/build_deb.sh /target/release/arc-voice ubuntu24.04 /dist "'"$VERSION"'"
    bash /src/packaging/build_appimage.sh /target/release/arc-voice /appimage-rt/runtime-x86_64 /dist "'"$VERSION"'"
    bash /src/packaging/trim_openvino.sh /ov-src /dist 2026.5.1.0
  '

echo "=== [4/6] Building Debian 13/14 .deb ==="
"${PODMAN[@]}" build --memory="$MEM_LIMIT" --memory-swap="$SWAP_LIMIT" \
  -t arcvoice-builder:debian13 -f "${REPO_ROOT}/packaging/Containerfile.debian13" "$REPO_ROOT"

"${PODMAN[@]}" run --rm \
  --memory="$MEM_LIMIT" --memory-swap="$SWAP_LIMIT" \
  -e CARGO_BUILD_JOBS=2 \
  -e CARGO_INCREMENTAL=0 \
  -e RUSTFLAGS="-C link-arg=-Wl,--no-keep-memory" \
  -v "${REPO_ROOT}:/src:ro" \
  -v "${RUSTUP_CACHE}:/opt/rustup:ro" \
  -v "${CARGO_CACHE}:/opt/cargo" \
  -v "${CACHE_BASE}/target-debian13:/target" \
  -v "${DIST_DIR}:/dist" \
  arcvoice-builder:debian13 bash -euo pipefail -c '
    rustc --version
    CARGO_TARGET_DIR=/target cargo build --release --locked --manifest-path /src/Cargo.toml
    bash /src/packaging/build_deb.sh /target/release/arc-voice debian13 /dist "'"$VERSION"'"
  '

echo "=== [5/6] Building Fedora 42 .rpm ==="
"${PODMAN[@]}" build --memory="$MEM_LIMIT" --memory-swap="$SWAP_LIMIT" \
  -t arcvoice-builder:fedora42 -f "${REPO_ROOT}/packaging/Containerfile.fedora" "$REPO_ROOT"

"${PODMAN[@]}" run --rm \
  --memory="$MEM_LIMIT" --memory-swap="$SWAP_LIMIT" \
  -e CARGO_BUILD_JOBS=2 \
  -e CARGO_INCREMENTAL=0 \
  -e RUSTFLAGS="-C link-arg=-Wl,--no-keep-memory" \
  -v "${REPO_ROOT}:/src:ro" \
  -v "${RUSTUP_CACHE}:/opt/rustup:ro" \
  -v "${CARGO_CACHE}:/opt/cargo" \
  -v "${CACHE_BASE}/target-fedora:/target" \
  -v "${DIST_DIR}:/dist" \
  arcvoice-builder:fedora42 bash -euo pipefail -c '
    rustc --version
    CARGO_TARGET_DIR=/target cargo build --release --locked --manifest-path /src/Cargo.toml
    RPMTOP="$(mktemp -d)"
    trap "rm -rf $RPMTOP" EXIT
    mkdir -p "$RPMTOP"/{BUILD,RPMS,SOURCES,SPECS,SRPMS}
    install -Dm755 /target/release/arc-voice "$RPMTOP/SOURCES/arc-voice"
    strip --strip-unneeded "$RPMTOP/SOURCES/arc-voice"
    cp /src/packaging/org.byret.ArcVoice.desktop "$RPMTOP/SOURCES/"
    cp /src/packaging/org.byret.ArcVoice.metainfo.xml "$RPMTOP/SOURCES/"
    cp /src/assets/icon_ready.png "$RPMTOP/SOURCES/"
    cp /src/LICENSE "$RPMTOP/SOURCES/"
    cp /src/NOTICE "$RPMTOP/SOURCES/"
    cp /src/packaging/THIRD-PARTY.txt "$RPMTOP/SOURCES/"
    cp /src/third_party/tinyasr/LICENSE "$RPMTOP/SOURCES/tinyasr-LICENSE"
    cp /src/packaging/brt-arcvoice.spec "$RPMTOP/SPECS/"
    rpmbuild --define "_topdir $RPMTOP" -bb "$RPMTOP/SPECS/brt-arcvoice.spec"
    cp "$RPMTOP/RPMS/x86_64/"*.rpm /dist/
    ls -lh /dist/*.rpm
  '

echo "=== [6/6] Copying Arch PKGBUILD & generating SHA256SUMS.txt ==="
cp "${REPO_ROOT}/packaging/PKGBUILD" "${DIST_DIR}/PKGBUILD"
(cd "$DIST_DIR" && rm -f SHA256SUMS SHA256SUMS.txt && sha256sum * > SHA256SUMS.txt)

echo "=== DONE: Artifacts in ${DIST_DIR} ==="
ls -lh "$DIST_DIR"
