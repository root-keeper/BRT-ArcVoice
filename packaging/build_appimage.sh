#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 ByReT (FqU)
#
# Assemble a portable Ubuntu 24.04-based Type-2 AppImage (no FUSE required inside Podman)
# and a companion portable .tar.gz archive.
set -euo pipefail

BIN_PATH="$1"
RUNTIME_STUB="$2"  # AppImage type2-runtime x86_64 binary
OUT_DIR="$3"
VERSION="${4:-4.0.0}"

STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT

APPDIR="$STAGE/AppDir"
mkdir -p \
  "$APPDIR/usr/bin" \
  "$APPDIR/usr/lib" \
  "$APPDIR/usr/share/applications" \
  "$APPDIR/usr/share/metainfo" \
  "$APPDIR/usr/share/icons/hicolor/64x64/apps" \
  "$APPDIR/usr/share/glib-2.0/schemas" \
  "$APPDIR/usr/share/doc/brt-arcvoice"

install -Dm755 "$BIN_PATH" "$APPDIR/usr/bin/arc-voice"
strip --strip-unneeded "$APPDIR/usr/bin/arc-voice"
ln -s arc-voice "$APPDIR/usr/bin/arc-voice-toggle"

install -Dm644 /src/packaging/org.byret.ArcVoice.desktop \
  "$APPDIR/org.byret.ArcVoice.desktop"
install -Dm644 /src/packaging/org.byret.ArcVoice.desktop \
  "$APPDIR/usr/share/applications/org.byret.ArcVoice.desktop"
install -Dm644 /src/packaging/org.byret.ArcVoice.metainfo.xml \
  "$APPDIR/usr/share/metainfo/org.byret.ArcVoice.metainfo.xml"
install -Dm644 /src/assets/icon_ready.png "$APPDIR/org.byret.ArcVoice.png"
install -Dm644 /src/assets/icon_ready.png "$APPDIR/.DirIcon"
install -Dm644 /src/assets/icon_ready.png \
  "$APPDIR/usr/share/icons/hicolor/64x64/apps/org.byret.ArcVoice.png"

install -Dm644 /src/LICENSE "$APPDIR/usr/share/doc/brt-arcvoice/LICENSE"
install -Dm644 /src/NOTICE "$APPDIR/usr/share/doc/brt-arcvoice/NOTICE"
install -Dm644 /src/packaging/THIRD-PARTY.txt "$APPDIR/usr/share/doc/brt-arcvoice/THIRD-PARTY.txt"
install -Dm644 /src/third_party/tinyasr/LICENSE "$APPDIR/usr/share/doc/brt-arcvoice/tinyasr-LICENSE"

# Also build portable .tar.gz companion archive (uses system GTK4/libadwaita + bundled MIT libgtk4-layer-shell)
PORT_STAGE="$STAGE/brt-arcvoice-${VERSION}-linux-x86_64"
mkdir -p "$PORT_STAGE/lib"
cp -a "$APPDIR/usr/bin/arc-voice" "$PORT_STAGE/arc-voice"
cp -L /usr/lib/x86_64-linux-gnu/libgtk4-layer-shell.so.0 "$PORT_STAGE/lib/libgtk4-layer-shell.so.0"
chmod 0755 "$PORT_STAGE/lib/libgtk4-layer-shell.so.0"
patchelf --set-rpath '$ORIGIN/lib' "$PORT_STAGE/arc-voice"
ln -s arc-voice "$PORT_STAGE/arc-voice-toggle"
cp -a /src/LICENSE /src/NOTICE /src/packaging/THIRD-PARTY.txt "$PORT_STAGE/"
cp -a /src/third_party/tinyasr/LICENSE "$PORT_STAGE/tinyasr-LICENSE"
[ -f /usr/share/doc/gtk4-layer-shell/LICENSE ] && cp -a /usr/share/doc/gtk4-layer-shell/LICENSE "$PORT_STAGE/gtk4-layer-shell-LICENSE"
cp -a /src/packaging/org.byret.ArcVoice.desktop "$PORT_STAGE/"
cp -a /src/assets/icon_ready.png "$PORT_STAGE/"
tar -C "$STAGE" -czf "${OUT_DIR}/brt-arcvoice-${VERSION}-linux-x86_64.tar.gz" \
  "brt-arcvoice-${VERSION}-linux-x86_64"
ls -lh "${OUT_DIR}/brt-arcvoice-${VERSION}-linux-x86_64.tar.gz"

# Bundle GTK4, libadwaita 1.5, gtk4-layer-shell and their non-core transitive shared libs
# while strictly keeping host glibc, GLib/GIO, Mesa/DRI, Wayland, X11, PipeWire, OpenCL unbundled.
is_excluded_lib() {
  local base="$1"
  case "$base" in
    linux-vdso.so*|ld-linux*.so*|libc.so*|libm.so*|libdl.so*|librt.so*|libpthread.so*|libresolv.so*|\
    libgcc_s.so*|libstdc++.so*|libGL*.so*|libEGL*.so*|libGLES*.so*|libvulkan*.so*|libdrm*.so*|\
    libgbm.so*|libglapi.so*|libwayland-*.so*|libX11*.so*|libXext.so*|libXi.so*|libXrandr.so*|\
    libXcursor.so*|libXfixes.so*|libXdamage.so*|libXrender.so*|libXinerama.so*|libXau.so*|\
    libXdmcp.so*|libxcb*.so*|libxkbcommon*.so*|libfontconfig.so*|libfreetype.so*|libexpat.so*|\
    libdbus-1.so*|libsystemd.so*|libudev.so*|libz.so*|libglib-2.0.so*|libgobject-2.0.so*|\
    libgio-2.0.so*|libgmodule-2.0.so*|libgthread-2.0.so*|libffi.so*|libpcre2*.so*|\
    libselinux.so*|libmount.so*|libblkid.so*|libcap.so*|libgcrypt.so*|libgpg-error.so*|\
    libOpenCL.so*|libze_*.so*|libpipewire*.so*|libpulse*.so*|libasound.so*|libcups*.so*|\
    libavahi*.so*|libgssapi*.so*|libkrb5*.so*|libk5crypto*.so*|libcom_err.so*|libkeyutils.so*|\
    libgnutls*.so*|libnettle*.so*|libhogweed*.so*|libgmp*.so*|libidn2*.so*|libunistring*.so*|\
    libtasn1*.so*|libp11-kit*.so*|libssl*.so*|libcrypto*.so*|libbsd.so*|libmd.so*|\
    liblz4.so*|liblzma.so*|libzstd.so*|libbz2.so*|libbrotli*.so*|libuuid.so*|libudev*.so*)
      return 0
      ;;
  esac
  return 1
}

copy_deps_recursive() {
  local target="$1"
  ldd "$target" 2>/dev/null | awk '/=> \// {print $3}' | while read -r libpath; do
    [ -f "$libpath" ] || continue
    local soname
    soname="$(basename "$libpath")"
    if is_excluded_lib "$soname"; then
      continue
    fi
    if [ ! -e "$APPDIR/usr/lib/$soname" ]; then
      cp -L "$libpath" "$APPDIR/usr/lib/$soname"
      chmod 0755 "$APPDIR/usr/lib/$soname"
      copy_deps_recursive "$APPDIR/usr/lib/$soname"
    fi
  done
}

copy_deps_recursive "$APPDIR/usr/bin/arc-voice"

# Patch RPATH on binary & bundled libs (preserves DT_NEEDED order with libgtk4-layer-shell first!)
patchelf --set-rpath '$ORIGIN/../lib' "$APPDIR/usr/bin/arc-voice"
find "$APPDIR/usr/lib" -maxdepth 1 -type f -name '*.so*' -print0 | while IFS= read -r -d '' so; do
  patchelf --set-rpath '$ORIGIN' "$so" || true
done

# Compile GTK4 GSettings schemas for AppImage fallback when host lacks GTK4 schemas
for schema_src in /usr/share/glib-2.0/schemas/org.gtk.gtk4.*.xml; do
  [ -f "$schema_src" ] && cp "$schema_src" "$APPDIR/usr/share/glib-2.0/schemas/"
done
if ls "$APPDIR/usr/share/glib-2.0/schemas/"*.xml >/dev/null 2>&1; then
  glib-compile-schemas "$APPDIR/usr/share/glib-2.0/schemas/"
fi

cat > "$APPDIR/AppRun" <<'EOF'
#!/bin/sh
set -eu
HERE="$(dirname "$(readlink -f "$0")")"
export XDG_DATA_DIRS="$HERE/usr/share:${XDG_DATA_DIRS:-/usr/local/share:/usr/share}"
if [ -d "$HERE/usr/share/glib-2.0/schemas" ] && [ -z "${GSETTINGS_SCHEMA_DIR:-}" ]; then
  export GSETTINGS_SCHEMA_DIR="$HERE/usr/share/glib-2.0/schemas"
fi
export ARCVOICE_WORKER_EXE="$HERE/usr/bin/arc-voice"
exec "$HERE/usr/bin/arc-voice" "$@"
EOF
chmod 0755 "$APPDIR/AppRun"

SQUASH="$STAGE/app.squashfs"
mksquashfs "$APPDIR" "$SQUASH" -root-owned -noappend -comp zstd -Xcompression-level 15 -processors 2 >/dev/null

OUT_APPIMAGE="${OUT_DIR}/BRT-ArcVoice-${VERSION}-x86_64.AppImage"
cat "$RUNTIME_STUB" "$SQUASH" > "$OUT_APPIMAGE"
chmod 0755 "$OUT_APPIMAGE"
ls -lh "$OUT_APPIMAGE"
