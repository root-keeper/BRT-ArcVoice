# Linux packaging handoff

The tested target is Debian forky x86-64, KDE Plasma 6 Wayland, PipeWire and Intel Arc B580. **Linux is the only officially supported platform.** Windows is not on the project roadmap; historical Windows scripts are retained as **Experimental / Unsupported — provided as is.** Other Linux desktops, architectures and GPU stacks need separate qualification. Linux packaging is implemented with BRT-Build (`brt-build.yml`, `.github/workflows/brt-build.yml`, `packaging/`) for Debian 13 Trixie amd64 DEB, Debian 14 Forky testing amd64 DEB, Fedora 45 x86_64 RPM and a portable Linux x86_64 `.tar.gz`. CI publishing remains disabled (`publish: false`).

## Runtime inventory

| Layer | Requirements and checks |
| --- | --- |
| Python | Reproduce Python 3.14 and the Linux selection in `uv.lock`. Include NumPy, PySide6 Essentials, shiboken6, OpenVINO, GenAI, tokenizers and their locked dependencies. Keep the native plugin libraries and OpenVINO GPU plugin discoverable. Git and uv are source installation tools. |
| Qt | Include Qt Core, Gui, Widgets, Wayland platform plugins, image formats and tray support. Check native dependencies with `ldd` on the packaged plugins. Debian hosts typically need libgl1, libegl1, libwayland-client0, libxkbcommon0 and libxcb-cursor0. Test under Wayland without forcing X11. |
| GPU | Host kernel driver, render-node access and Intel OpenCL compute runtime compatible with the card (Debian intel-opencl-icd). Verify `openvino.Core().available_devices` and an actual GPU pipeline. Keep drivers on the host. CPU fallback is disabled. |
| Audio | A running PipeWire session with a session manager such as WirePlumber. Debian pipewire-bin provides pw-record and pw-play. pipewire-pulse and pulseaudio-utils provide the PulseAudio interface and pactl for source enumeration. |
| Clipboard | wl-clipboard provides wl-copy. Auto-paste additionally needs user access to /dev/uinput. Preserve copy-only operation when access is denied. Avoid broad device permission changes. |
| KDE | KGlobalAccel, session D-Bus, libglib2.0-bin (gdbus), libkf6config-bin (kwriteconfig6), libkf6service-bin (kbuildsycoca6), desktop-file-utils and optionally libnotify-bin (notify-send). |
| Downloads | System CA certificates and outbound HTTPS to Hugging Face and its file redirects. Verified local snapshots must work offline. |

## Installation boundaries

- Include arc_voice_linux.py, arc_voice_toggle.py, model_dialog.py, model_store.py, snapshots.json, icon_ready.png and icon_rec.png. Keep resources next to the entry point or adapt the path resolution and test it in a read-only installation. Preserve the helper's ability to launch the app minimized.
- The checkout launcher expects a sibling .venv and the installer assumes writable source files and a logged-in KDE user. Adapt both entry points to stable installed paths. Do not execute install_linux.sh in a package maintainer script. It writes user files, changes shortcuts and can restart a user service. Keep shortcut registration and autostart opt-in.
- Preserve the desktop identifiers arc-voice.desktop and arcvoice-toggle.desktop and the per-user arc_voice.sock and arc_voice.lock runtime paths. Allow access to the Wayland and PipeWire sockets, session bus, GPU and user-selected directories. Sandboxed formats need explicit integration tests for these interfaces and host command execution.
- Exclude weights, partial transfers, compiled blobs, caches, personal configuration, logs, recordings, export folders, the development environment and Git history. Do not remove XDG data or imported folders on upgrade or uninstall. Budget about 3.74 GiB for both primary downloads plus several GiB for compiled caches.
- BRT™ ArcVoice source code is licensed under `GPL-3.0-or-later`. Combined Linux binary packages bundling Qt/PySide6 6.12.0 are distributed under `GPL-3.0`. `packaging/build_stage.py` strips unused CPython `lib-dynload/_dbm.cpython-314-x86_64-linux-gnu.so` (Oracle Berkeley DB 6.0.19, `AGPL-3.0`), removes the 0-byte `site-packages/.lock` left by `uv`, and installs `LICENSE`, `NOTICE`, repository-tracked `CORRESPONDING-SOURCE.txt`, generated `THIRD-PARTY.txt`, and `licenses/` (CPython PSF-2.0, NumPy + `LGPL-2.1.txt` for `libquadmath`, OpenVINO/GenAI/Tokenizers/Telemetry Apache-2.0 + third-party lists, and Qt/PySide6 `LGPL-3.txt` / `GPL-3.txt`) under `usr/share/doc/brt-arcvoice/` (and at the root of the portable archive). Model licenses remain separate. See `LICENSE_AUDIT.md`.
- Known upstream packaging limitation: BRT-Build v1 (`nFPM 2.49.2`) emits file entries only (`iter_stage_files`), so Fedora RPM removal deletes all packaged files but can leave empty directories under `/usr/lib/brt-arcvoice`. No dangerous `rm -rf` maintainer script is added; fixing this properly belongs upstream in `root-keeper/BRT-Build` by emitting `type: dir` entries.

## Acceptance checks for the packaged build

1. Run as an ordinary user with fresh XDG config, cache and data directories. Confirm first launch without models, English and Russian UI, tray visibility, single-instance behavior and graceful exit.
2. Import both verified snapshots offline. Switch through window and tray, check separate caches, GPU memory release, saved context and language after restart. Check failure reporting with no GPU.
3. Test HTTPS download from the pinned FqU revision (`a99850c0b1778aa3bc8172d389f17ad4a22a9fef`), interruption, resume, digest rejection, confirmation and deletion using disposable data. Verify imported files remain unchanged.
4. Test the default and selected microphones, both paste shortcuts and copy-only mode without uinput. Verify physical Ctrl+Alt+S in a disposable KDE session, login startup, upgrades and removal. Check that the installed helper resolves the installed application.
