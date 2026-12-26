#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 ByReT (FqU)
# Install, upgrade, launch without models, and remove one package.
# Run inside the target distribution. Does not run install_linux.sh.
set -eu
export PYTHONDONTWRITEBYTECODE=1
export PYTHONPYCACHEPREFIX=/tmp/arcvoice-pyc

kind="$1"
package="$1"
if [ "$#" -ne 2 ]; then
    echo "usage: accept.sh deb|rpm PACKAGE" >&2
    exit 2
fi
kind="$1"
package="$2"

home="$(mktemp -d)"
export HOME="$home"
export XDG_CONFIG_HOME="$home/config"
export XDG_DATA_HOME="$home/data"
export XDG_CACHE_HOME="$home/cache"
export XDG_RUNTIME_DIR="$home/runtime"
mkdir -p "$XDG_CONFIG_HOME" "$XDG_DATA_HOME" "$XDG_CACHE_HOME" "$XDG_RUNTIME_DIR"
chmod 700 "$XDG_RUNTIME_DIR"

install_pkg() {
    if [ "$kind" = "deb" ]; then
        dpkg -i "$package"
    elif rpm -q brt-arcvoice >/dev/null 2>&1; then
        dnf reinstall -y "$package"
    else
        dnf install -y "$package"
    fi
}

install_pkg
install_pkg

test -x /usr/bin/arc-voice
test -x /usr/bin/arc-voice-toggle
test -f /usr/share/applications/arc-voice.desktop
test -f /usr/share/applications/arcvoice-toggle.desktop
test ! -e /usr/lib/brt-arcvoice/app/install_linux.sh

if [ "$kind" = "deb" ]; then
    dpkg-deb -I "$package" | grep -q install_linux && {
        echo "maintainer script references install_linux.sh" >&2
        exit 1
    }
    # grep -q returns 1 when absent. The && above only fires on a match.
    :
fi

/usr/lib/brt-arcvoice/runtime/bin/python3.14 /usr/lib/brt-arcvoice/packaging_check.py > /tmp/arc-import.txt
grep -q packaging-import-ok /tmp/arc-import.txt

/usr/lib/brt-arcvoice/runtime/bin/python3.14 - <<'PY'
import os
os.environ["LANG"] = "C"
from PySide6.QtCore import QLocale
assert QLocale.system().language() != QLocale.Language.Russian
os.environ["LANG"] = "ru_RU.UTF-8"
# QLocale.system caches the first result in this process, so use a child.
PY
/usr/lib/brt-arcvoice/runtime/bin/python3.14 -c 'import os; os.environ["LANG"]="ru_RU.UTF-8"; from PySide6.QtCore import QLocale; raise SystemExit(0 if QLocale.system().language()==QLocale.Language.Russian else 1)'

set +e
timeout 25s env QT_QPA_PLATFORM=offscreen /usr/bin/arc-voice --minimized
launch_rc=$?
set -e
if [ "$launch_rc" -ne 124 ] && [ "$launch_rc" -ne 0 ]; then
    echo "offscreen launch failed with $launch_rc" >&2
    exit 1
fi
log="$XDG_CACHE_HOME/arcvoice/arc_voice_linux.log"
grep -q "Starting ArcVoice Linux" "$log"
grep -q "uinput init failed" "$log" || grep -q "uinput virtual keyboard initialized" "$log"

# A second process must return while the first still holds the lock.
timeout 20s env QT_QPA_PLATFORM=offscreen /usr/bin/arc-voice --minimized >/tmp/arc-one.log 2>&1 &
first=$!
sleep 3
if ! kill -0 "$first" 2>/dev/null; then
    echo "first launch exited before the single-instance check" >&2
    cat /tmp/arc-one.log >&2 || true
    exit 1
fi
timeout 10s /usr/bin/arc-voice --minimized
kill "$first" 2>/dev/null || true
wait "$first" || true

mkdir -p "$XDG_DATA_HOME/arcvoice"
printf keep > "$XDG_DATA_HOME/arcvoice/imported-marker"

if [ "$kind" = "deb" ]; then
    dpkg --remove brt-arcvoice
else
    dnf remove -y brt-arcvoice
fi

test ! -e /usr/bin/arc-voice
test ! -e /usr/bin/arc-voice-toggle
test ! -e /usr/share/applications/arc-voice.desktop
if [ -e /usr/lib/brt-arcvoice ]; then
    leftover="$(find /usr/lib/brt-arcvoice -type f | wc -l)"
    if [ "$leftover" -ne 0 ]; then
        echo "packaged files remained:" >&2
        find /usr/lib/brt-arcvoice -type f | head -50 >&2
        exit 1
    fi
    # nFPM lists files, not directory entries. RPM erase removes the files
    # and leaves the empty directories. dpkg removes the directories too.
    echo "empty directories after erase: $(find /usr/lib/brt-arcvoice -type d | wc -l)"
    find /usr/lib/brt-arcvoice -depth -type d -empty -delete
fi
test ! -e /usr/lib/brt-arcvoice
test -f "$XDG_DATA_HOME/arcvoice/imported-marker"
echo "accept-ok $kind"
