#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 ByReT (FqU)
# Package and accept one BRT-Build environment. The runtime stage is already built.
set -eu
env_name="$1"
family="$2"
image="$3"
deb="$4"
rpm="$5"

SRC=/src
DIST="$SRC/dist/$env_name"
rm -rf "$DIST"
mkdir -p "$DIST"

if [ "$family" = "apt" ]; then
    export DEBIAN_FRONTEND=noninteractive
    apt-get update
    apt-get install -y --no-install-recommends \
        python3 ca-certificates binutils dpkg-dev \
        libgl1 libegl1 libwayland-client0 libwayland-cursor0 libwayland-server0 libxkbcommon0 \
        libxkbcommon-x11-0 libxcb-cursor0 libffi8 libatomic1 libpng16-16t64 \
        libzstd1 ocl-icd-libopencl1 libxcb1 libx11-6 libfontconfig1 libfreetype6 \
        libglib2.0-0t64 libglib2.0-bin libdbus-1-3 zlib1g libstdc++6 libgcc-s1 \
        pipewire-bin pipewire-pulse pulseaudio-utils wl-clipboard \
        desktop-file-utils libnotify-bin libkf6config-bin libkf6service-bin
else
    dnf install -y --setopt=install_weak_deps=False \
        python3 ca-certificates binutils rpm-build \
        mesa-libGL mesa-libEGL libwayland-client libwayland-cursor libwayland-server libxkbcommon \
        libxkbcommon-x11 xcb-util-cursor libffi libatomic libpng libzstd ocl-icd \
        libxcb libX11 fontconfig freetype glib2 dbus-libs zlib libstdc++ libgcc \
        pipewire-utils pipewire-pulseaudio pulseaudio-utils wl-clipboard \
        desktop-file-utils libnotify kf6-kconfig kf6-kservice
fi

export BRT_CONFIG=brt-build.yml
export BRT_VERSION=
export BRT_ARCH=x86-64
export BRT_JOB_ARCH=x86-64
export BRT_ENV="$env_name"
export BRT_IMAGE="$image"
export BRT_DEB="$deb"
export BRT_RPM="$rpm"
export BRT_APPIMAGE=0
export BRT_WINDOWS=0
export BRT_OS=linux
export BRT_SOURCE="$SRC"
export BRT_DIST="$DIST"
export BRT_WORK=/tmp/brt-work
export BRT_TOOL_CACHE=/tmp/brt-tools
export BRT_PYTHON=python3

python3 /brt/scripts/brt_build.py package
kind=deb
if [ "$rpm" = "1" ]; then
    kind=rpm
fi
# shellcheck disable=SC2086
sh "$SRC/packaging/accept.sh" "$kind" "$DIST"/*."$kind"
python3 /brt/scripts/brt_build.py verify
echo "image-ok $env_name"
