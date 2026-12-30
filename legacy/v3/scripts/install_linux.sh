#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 ByReT (FqU)
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "$(readlink -f "${BASH_SOURCE[0]}")")" && pwd)"
ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
APP_DIR="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
AUTOSTART_DIR="${XDG_CONFIG_HOME:-$HOME/.config}/autostart"
BIN_DIR="$HOME/.local/bin"

mkdir -p "$APP_DIR" "$AUTOSTART_DIR" "$BIN_DIR"
chmod +x "$ROOT/scripts/launch_linux.sh" "$ROOT/src/arc_voice_linux.py" "$ROOT/src/arc_voice_toggle.py"
ln -sfn "$ROOT/src/arc_voice_toggle.py" "$BIN_DIR/arc-voice-toggle"

# Remove legacy desktop entry if present so kwin_wayland frees Ctrl+Alt+S
if [ -f "$APP_DIR/arc-voice-toggle.desktop" ]; then
    rm -f "$APP_DIR/arc-voice-toggle.desktop"
fi
if command -v gdbus >/dev/null 2>&1; then
    gdbus call --session --dest org.kde.kglobalaccel --object-path /kglobalaccel \
        --method org.kde.KGlobalAccel.setShortcut \
        '["arc-voice-toggle.desktop", "_launch", "ArcVoice: Запись / Стоп", "ArcVoice: Запись / Стоп"]' \
        '[]' 4 >/dev/null 2>&1 || true
    gdbus call --session --dest org.kde.kglobalaccel --object-path /kglobalaccel \
        --method org.kde.KGlobalAccel.unregister "arc-voice-toggle.desktop" "_launch" >/dev/null 2>&1 || true
fi
if command -v kwriteconfig6 >/dev/null 2>&1; then
    kwriteconfig6 --file kglobalshortcutsrc --group services --group "arc-voice-toggle.desktop" --key "_launch" --delete >/dev/null 2>&1 || true
fi

# 1. Main application launcher in KDE menu
cat > "$APP_DIR/arc-voice.desktop" <<EOF
[Desktop Entry]
Type=Application
Version=1.0
Name=ArcVoice Linux
Comment=Локальный голосовой ввод на Intel GPU
Exec=/bin/bash "$ROOT/scripts/launch_linux.sh"
Icon=$ROOT/assets/icon_ready.png
Terminal=false
Categories=Utility;AudioVideo;
StartupNotify=false
EOF

# 2. Hidden global shortcut helper for KDE Plasma (Ctrl+Alt+S) via stable symlink
cat > "$APP_DIR/arcvoice-toggle.desktop" <<EOF
[Desktop Entry]
Type=Application
Version=1.0
Name=ArcVoice: Запись / Стоп
Comment=Переключить запись голоса ArcVoice
Exec=/usr/bin/python3 "$BIN_DIR/arc-voice-toggle"
Icon=$ROOT/assets/icon_ready.png
Terminal=false
NoDisplay=true
StartupNotify=false
X-KDE-Shortcuts=Ctrl+Alt+S
X-KDE-GlobalAccel-CommandShortcut=true
EOF

# 3. Autostart minimized into system tray
cat > "$AUTOSTART_DIR/arc-voice.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=ArcVoice Linux
Comment=Local GPU speech recognition
Exec=/bin/bash "$ROOT/scripts/launch_linux.sh" --minimized
Icon=$ROOT/assets/icon_ready.png
Terminal=false
Categories=Utility;AudioVideo;
X-KDE-autostart-after=panel
EOF

# 4. Register Ctrl+Alt+S in KDE Plasma 6 kglobalaccel
if command -v kwriteconfig6 >/dev/null 2>&1; then
    kwriteconfig6 --file kglobalshortcutsrc --group services --group "arcvoice-toggle.desktop" --key "_launch" "Ctrl+Alt+S,Ctrl+Alt+S,ArcVoice: Запись / Стоп"
fi

update-desktop-database "$APP_DIR" >/dev/null 2>&1 || true
kbuildsycoca6 --noincremental >/dev/null 2>&1 || true

# Apply live in kwin_wayland kglobalaccel (Plasma 6 Wayland) + fallback restart
if command -v gdbus >/dev/null 2>&1; then
    gdbus call --session --dest org.kde.kglobalaccel --object-path /kglobalaccel \
        --method org.kde.KGlobalAccel.doRegister \
        '["arcvoice-toggle.desktop", "_launch", "ArcVoice: Запись / Стоп", "ArcVoice: Запись / Стоп"]' >/dev/null 2>&1 || true
    gdbus call --session --dest org.kde.kglobalaccel --object-path /kglobalaccel \
        --method org.kde.KGlobalAccel.setShortcut \
        '["arcvoice-toggle.desktop", "_launch", "ArcVoice: Запись / Стоп", "ArcVoice: Запись / Стоп"]' \
        '[201326675]' 4 >/dev/null 2>&1 || true
fi
if systemctl --user is-active plasma-kglobalaccel.service >/dev/null 2>&1; then
    systemctl --user restart plasma-kglobalaccel.service
fi

echo "ArcVoice Linux установлен:"
echo "  - Меню приложений: $APP_DIR/arc-voice.desktop"
echo "  - Автозапуск:      $AUTOSTART_DIR/arc-voice.desktop"
echo "  - Глобальный хоткей KDE: Ctrl+Alt+S -> $APP_DIR/arcvoice-toggle.desktop (через $BIN_DIR/arc-voice-toggle)"
