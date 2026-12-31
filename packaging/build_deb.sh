#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 ByReT (FqU)
#
# Assemble a native .deb package for Ubuntu 24.04+ or Debian 13/14.
set -euo pipefail

BIN_PATH="$1"
DISTRO_TAG="$2"   # e.g. ubuntu24.04 or debian13
OUT_DIR="$3"
VERSION="${4:-4.1.0}"

STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT

mkdir -p \
  "$STAGE/DEBIAN" \
  "$STAGE/usr/bin" \
  "$STAGE/usr/share/applications" \
  "$STAGE/usr/share/metainfo" \
  "$STAGE/usr/share/icons/hicolor/64x64/apps" \
  "$STAGE/usr/share/doc/brt-arcvoice"

install -Dm755 "$BIN_PATH" "$STAGE/usr/bin/arc-voice"
strip --strip-unneeded "$STAGE/usr/bin/arc-voice"
ln -s arc-voice "$STAGE/usr/bin/arc-voice-toggle"

# Ubuntu 24.04 Noble does not ship libgtk4-layer-shell0 in apt; bundle the tiny MIT-licensed
# libgtk4-layer-shell.so.0 privately so Kubuntu/Hyprland/Sway 24.04 users get full HUD support.
LAYER_SHELL_DEP=", libgtk4-layer-shell0 (>= 1.0)"
if [ "$DISTRO_TAG" = "ubuntu24.04" ]; then
  LAYER_SHELL_DEP=""
  mkdir -p "$STAGE/usr/lib/brt-arcvoice"
  cp -L /usr/lib/x86_64-linux-gnu/libgtk4-layer-shell.so.0 \
    "$STAGE/usr/lib/brt-arcvoice/libgtk4-layer-shell.so.0"
  chmod 0755 "$STAGE/usr/lib/brt-arcvoice/libgtk4-layer-shell.so.0"
  patchelf --set-rpath '$ORIGIN/../lib/brt-arcvoice' "$STAGE/usr/bin/arc-voice"
  if [ -f /usr/share/doc/gtk4-layer-shell/LICENSE ]; then
    install -Dm644 /usr/share/doc/gtk4-layer-shell/LICENSE \
      "$STAGE/usr/share/doc/brt-arcvoice/gtk4-layer-shell-LICENSE"
  fi
fi

install -Dm644 /src/packaging/org.byret.ArcVoice.desktop \
  "$STAGE/usr/share/applications/org.byret.ArcVoice.desktop"
install -Dm644 /src/packaging/org.byret.ArcVoice.metainfo.xml \
  "$STAGE/usr/share/metainfo/org.byret.ArcVoice.metainfo.xml"
install -Dm644 /src/assets/icon_ready.png \
  "$STAGE/usr/share/icons/hicolor/64x64/apps/org.byret.ArcVoice.png"

install -Dm644 /src/LICENSE "$STAGE/usr/share/doc/brt-arcvoice/LICENSE"
install -Dm644 /src/NOTICE "$STAGE/usr/share/doc/brt-arcvoice/NOTICE"
install -Dm644 /src/packaging/THIRD-PARTY.txt "$STAGE/usr/share/doc/brt-arcvoice/THIRD-PARTY.txt"
install -Dm644 /src/third_party/tinyasr/LICENSE "$STAGE/usr/share/doc/brt-arcvoice/tinyasr-LICENSE"

INSTALLED_KB="$(du -sk "$STAGE/usr" | awk '{print $1}')"

cat > "$STAGE/DEBIAN/control" <<EOF
Package: brt-arcvoice
Version: ${VERSION}-1
Section: sound
Priority: optional
Architecture: amd64
Installed-Size: ${INSTALLED_KB}
Maintainer: ByReT (FqU) <https://github.com/root-keeper/BRT-ArcVoice>
Homepage: https://github.com/root-keeper/BRT-ArcVoice
Depends: libc6 (>= 2.39), libgtk-4-1 (>= 4.14), libadwaita-1-0 (>= 1.5)${LAYER_SHELL_DEP}, pipewire-bin, pulseaudio-utils, wl-clipboard
Recommends: ffmpeg, intel-opencl-icd, xdg-desktop-portal
Description: Local Wayland speech-to-text for Intel Arc GPU (OpenVINO) and CPU (TinyASR)
 BRT ArcVoice v4 is a native Rust + GTK4/libadwaita local speech-to-text
 application for Linux Wayland desktops (KDE Plasma 6, GNOME, Hyprland, Sway).
 Supports Intel Arc GPU models via on-demand OpenVINO (Whisper Large-v3 Turbo,
 Whisper Large-v3, GigaAM-v3 E2E) and out-of-the-box CPU recognition and live
 streaming via Telegram TinyASR. No model weights or OpenVINO libraries are
 bundled in this package.
EOF

OUT_DEB="${OUT_DIR}/brt-arcvoice_${VERSION}_${DISTRO_TAG}_amd64.deb"
dpkg-deb --root-owner-group --build -Zxz "$STAGE" "$OUT_DEB"
ls -lh "$OUT_DEB"
