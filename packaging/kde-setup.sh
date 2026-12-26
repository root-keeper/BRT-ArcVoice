#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 ByReT (FqU)
# Opt-in KDE Plasma shortcut and autostart registration.
# Not invoked by package maintainer scripts.
set -eu

BASE="$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)"
LAUNCH="$BASE/app/launch_linux.sh"
if [ -x /usr/bin/arc-voice-toggle ] && [ "$BASE" = "/usr/lib/brt-arcvoice" ]; then
    TOGGLE="/usr/bin/arc-voice-toggle"
else
    TOGGLE="env LD_LIBRARY_PATH=$BASE/runtime/lib PYTHONDONTWRITEBYTECODE=1 $BASE/runtime/bin/python3.14 $BASE/app/arc_voice_toggle.py"
fi
ICON="$BASE/app/icon_ready.png"
APP_DIR="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
AUTOSTART_DIR="${XDG_CONFIG_HOME:-$HOME/.config}/autostart"

if [ ! -x "$LAUNCH" ]; then
    echo "kde-setup: missing $LAUNCH" >&2
    exit 1
fi

mkdir -p "$APP_DIR" "$AUTOSTART_DIR"

cat > "$APP_DIR/arc-voice.desktop" <<EOF
[Desktop Entry]
Type=Application
Version=1.0
Name=ArcVoice Linux
Comment=Local speech-to-text on Intel GPU
Exec=$LAUNCH
Icon=$ICON
Terminal=false
Categories=Utility;AudioVideo;
StartupNotify=false
EOF

cat > "$APP_DIR/arcvoice-toggle.desktop" <<EOF
[Desktop Entry]
Type=Application
Version=1.0
Name=ArcVoice: Запись / Стоп
Comment=Переключить запись голоса ArcVoice
Exec=$TOGGLE
Icon=$ICON
Terminal=false
NoDisplay=true
StartupNotify=false
X-KDE-Shortcuts=Ctrl+Alt+S
X-KDE-GlobalAccel-CommandShortcut=true
EOF

cat > "$AUTOSTART_DIR/arc-voice.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=ArcVoice Linux
Comment=Local Speech-to-Text on Intel GPU
Exec=$LAUNCH --minimized
Icon=$ICON
Terminal=false
Categories=Utility;AudioVideo;
X-KDE-autostart-after=panel
EOF

if command -v kwriteconfig6 >/dev/null 2>&1; then
    kwriteconfig6 --file kglobalshortcutsrc --group services --group "arcvoice-toggle.desktop" \
        --key "_launch" "Ctrl+Alt+S,Ctrl+Alt+S,ArcVoice: Запись / Стоп"
fi
if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "$APP_DIR" >/dev/null 2>&1 || true
fi
if command -v kbuildsycoca6 >/dev/null 2>&1; then
    kbuildsycoca6 --noincremental >/dev/null 2>&1 || true
fi
if command -v gdbus >/dev/null 2>&1; then
    gdbus call --session --dest org.kde.kglobalaccel --object-path /kglobalaccel \
        --method org.kde.KGlobalAccel.doRegister \
        '["arcvoice-toggle.desktop", "_launch", "ArcVoice: Запись / Стоп", "ArcVoice: Запись / Стоп"]' \
        >/dev/null 2>&1 || true
fi

echo "ArcVoice user integration written:"
echo "  $APP_DIR/arc-voice.desktop"
echo "  $APP_DIR/arcvoice-toggle.desktop"
echo "  $AUTOSTART_DIR/arc-voice.desktop"
echo "Shortcut registration is active only after this script runs."
