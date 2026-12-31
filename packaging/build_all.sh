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
#   - Verified Arch PKGBUILD + matching source tarball + SHA256SUMS.txt
#
# Strictly sequential and capped at <= 4.5 GiB RAM per container (`CARGO_BUILD_JOBS=2`).
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
VERSION="$(python3 -c 'import sys,tomllib; print(tomllib.load(open(sys.argv[1],"rb"))["package"]["version"])' "$REPO_ROOT/Cargo.toml")"
CACHE_BASE="${ARCVOICE_CACHE_BASE:-$HOME/.cache/arcvoice-build}"
PODMAN_ROOT="${CACHE_BASE}/podman-storage"
PODMAN_RUN="${CACHE_BASE}/podman-run"
RUSTUP_CACHE="${CACHE_BASE}/podman-rustup"
CARGO_CACHE="${CACHE_BASE}/cargo-home"
OV_SRC="${ARCVOICE_OV_SRC:-${CACHE_BASE}/openvino/openvino_genai_ubuntu24_2026.5.1.0_x86_64}"
DIST_DIR="${ARCVOICE_DIST_DIR:-${CACHE_BASE}/dist-v${VERSION}}"
APPIMAGE_RT_DIR="${CACHE_BASE}/appimage-runtime"
MEM_LIMIT="${ARCVOICE_MEM_LIMIT:-4500m}"
SWAP_LIMIT="${ARCVOICE_SWAP_LIMIT:-6g}"
REUSE_BUILDERS="${ARCVOICE_REUSE_BUILDERS:-0}"
OFFLINE="${ARCVOICE_OFFLINE:-false}"
RUNTIME_ASSETS="${ARCVOICE_RUNTIME_ASSETS:-}"
if [ -d "$DIST_DIR" ] && [ -n "$(find "$DIST_DIR" -mindepth 1 -maxdepth 1 -print -quit)" ]; then
  echo "Output directory must be empty to keep previous artifacts intact: $DIST_DIR" >&2
  exit 1
fi
python3 "$REPO_ROOT/packaging/source_archive.py" --out "$DIST_DIR"


mkdir -p "$PODMAN_ROOT" "$PODMAN_RUN" "$RUSTUP_CACHE" "$CARGO_CACHE" "$DIST_DIR" "$APPIMAGE_RT_DIR" \
  "${CACHE_BASE}/target-ubuntu24" "${CACHE_BASE}/target-debian13" "${CACHE_BASE}/target-fedora"

PODMAN=(podman --root "$PODMAN_ROOT" --runroot "$PODMAN_RUN")

RUN_ARGS=(--rm --memory="$MEM_LIMIT" --memory-swap="$SWAP_LIMIT" -e CARGO_NET_OFFLINE="$OFFLINE")
if [ "$OFFLINE" = true ]; then
  RUN_ARGS+=(--network=none --pull=never)
fi

ensure_builder() {
  local tag="$1" file="$2"
  if [ "$REUSE_BUILDERS" = 1 ] || [ "$OFFLINE" = true ]; then
    "${PODMAN[@]}" image exists "localhost/arcvoice-builder:$tag"
  else
    "${PODMAN[@]}" build --memory="$MEM_LIMIT" --memory-swap="$SWAP_LIMIT" \
      -t "arcvoice-builder:$tag" -f "$REPO_ROOT/packaging/Containerfile.$file" "$REPO_ROOT/packaging"
  fi
}

echo "=== [1/6] Verifying AppImage Type-2 x86_64 runtime and optional OpenVINO assets ==="
RT_STUB="${APPIMAGE_RT_DIR}/runtime-x86_64"
RT_SHA256=617aa77314d57c8b8e4fae9c3f0b35af7b30d5529cb69e98f64f92510ed98a46
if [ ! -s "$RT_STUB" ] && [ "$OFFLINE" != true ]; then
  TMP_STUB="$(mktemp "$APPIMAGE_RT_DIR/.runtime-XXXXXX")"
  trap 'rm -f -- "$TMP_STUB"' EXIT
  curl -fL --retry 3 -o "$TMP_STUB" \
    "https://github.com/AppImage/type2-runtime/releases/download/continuous/runtime-x86_64"
  echo "$RT_SHA256  $TMP_STUB" | sha256sum --check
  chmod 0755 "$TMP_STUB"
  mv "$TMP_STUB" "$RT_STUB"
  trap - EXIT
fi
echo "$RT_SHA256  $RT_STUB" | sha256sum --check

RUNTIME_ARGS=()
if [ -n "$RUNTIME_ASSETS" ]; then
  base="openvino-genai-2026.5.1.0-linux-x86_64-trimmed.tar"
  echo "10d23780063520276a7e3a68c99d1b53a0482743f7f7ad1c3c09ed05e60b3c6b  $RUNTIME_ASSETS/$base.zst" | sha256sum --check
  echo "b0af27a3e0164d9eac8da527d4eedc9e70bbd21772a3b278633ee89c9cf7533c  $RUNTIME_ASSETS/$base.gz" | sha256sum --check
  cp --reflink=auto "$RUNTIME_ASSETS/$base."{gz,zst} "$DIST_DIR/"
else
  RUNTIME_ARGS=(-v "$OV_SRC:/ov-src:ro")
fi

echo "=== [2/6] Building Ubuntu 24.04 container image ==="
ensure_builder ubuntu24 ubuntu24

echo "=== [3/6] Building Ubuntu 24.04 .deb + AppImage + .tar.gz + trimmed OpenVINO ==="
"${PODMAN[@]}" run "${RUN_ARGS[@]}" \
  -e CARGO_BUILD_JOBS=2 \
  -e CARGO_INCREMENTAL=0 \
  -e RUSTFLAGS="-C link-arg=-Wl,--no-keep-memory" \
  -v "${REPO_ROOT}:/src:ro" \
  -v "${RUSTUP_CACHE}:/opt/rustup" \
  -v "${CARGO_CACHE}:/opt/cargo" \
  -v "${CACHE_BASE}/target-ubuntu24:/target" \
  "${RUNTIME_ARGS[@]}" \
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
    if [ -d /ov-src ]; then
      bash /src/packaging/trim_openvino.sh /ov-src /dist 2026.5.1.0
    fi
  '

echo "=== [4/6] Building Debian 13/14 .deb ==="
ensure_builder debian13 debian13

"${PODMAN[@]}" run "${RUN_ARGS[@]}" \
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
ensure_builder fedora42 fedora

"${PODMAN[@]}" run "${RUN_ARGS[@]}" \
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

echo "=== [6/6] Checking source consistency and generating SHA256SUMS.txt ==="
python3 "$REPO_ROOT/packaging/source_archive.py" | (cd "$DIST_DIR" && sha256sum --check)
cmp "$REPO_ROOT/packaging/PKGBUILD" "$DIST_DIR/PKGBUILD"
(cd "$DIST_DIR" && LC_ALL=C sha256sum -- * > SHA256SUMS.txt)
python3 "$REPO_ROOT/packaging/audit_packages.py" "$DIST_DIR"

echo "=== DONE: Artifacts in ${DIST_DIR} ==="
ls -lh "$DIST_DIR"
