# BRT ArcVoice 3.0.0 packaging test report

Control commit: `8748fddbc3943f58f39f308ba06eb59859c3c428202b33810af672bb9225fef9`.
Packages were built from `build/packaging-v3` with BRT-Build v1 (`nFPM 2.49.2`).
The application sources were not rearchitected.

Checksums for these artifacts are in `dist/SHA256SUMS.txt`. That file is not committed (`/dist/` is ignored). GitHub Actions rebuilds the same inputs and records its own checksums.

| Artifact | Size | Environment |
| --- | ---: | --- |
| `brt-arcvoice_3.0.0_debian-13_amd64.deb` | 210586866 | Debian 13.8 Trixie, glibc 2.41, `debian@sha256:3cda3ca472ce45507a5109c6a3907093e24d9ae67d55954c9a07a45665dafba2` |
| `brt-arcvoice_3.0.0_debian-14_amd64.deb` | 210587006 | Debian testing Forky snapshot 2026-11-23, glibc 2.43, `debian@sha256:f3671d5a279b1ae356c7318ce6cdb84c600c2063d708ee97d3cce607bebfb85a` |
| `brt-arcvoice-3.0.0-1.fedora-45.x86_64.rpm` | 217021897 | Fedora 45, glibc 2.44, `docker.io/library/fedora@sha256:a7d72ba2745b100a3351087472e5ee7b2450af7cf331e7673007e3817612839c` |
| `brt-arcvoice-3.0.0-linux-x86_64.tar.gz` | 204696585 | assembled on the build host, same stage as the packages |

The payload bundles CPython 3.14.10, PySide6 Essentials 6.12.0, OpenVINO 2026.4.1 and the other Linux wheels from `uv.lock`. The RPM payload has 5134 paths and zero `__pycache__` entries. The portable archive has zero `.pyc` entries. Model weights, caches, user settings and tokens are not included. `install_linux.sh` is not in the package and is not called by a maintainer script. Shortcut registration stays in `kde-setup.sh`, which installation does not run.

## What passed

`packaging/run_one_image.sh` installed the declared runtime libraries, packed the stage, then ran `packaging/accept.sh` and `brt_build.py verify` inside each pinned image.

- Debian 13: `accept-ok deb`, then "DEB install, run, and removal checks passed".
- Debian 14: `accept-ok deb`, then "DEB install, run, and removal checks passed".
- Fedora 45: `accept-ok rpm`, then "RPM install, run, and removal checks passed".

Each acceptance run installed the package twice (Debian `dpkg -i` twice; Fedora `dnf install` then `dnf reinstall`), launched without a model under `QT_QPA_PLATFORM=offscreen`, required the log lines "Starting ArcVoice Linux" and either "uinput init failed" or "uinput virtual keyboard initialized", checked that a second process returns while the first holds the lock, and checked that an XDG data marker survives removal. `packaging_check.py` printed `packaging-import-ok`. `LANG=C` is not Russian; a separate process with `LANG=ru_RU.UTF-8` is `QLocale.Russian`.

On the build host, with a fresh XDG tree, the staged `launch_linux.sh --minimized` stayed up until `timeout` (exit 124). The log recorded "Starting ArcVoice Linux", "uinput virtual keyboard initialized", and "OpenVINO pipeline released | resident VRAM: 0.0 MB -> 0.0 MB". Locale followed the same C / ru_RU split. `unittest discover` of `test_*.py` ran 5 tests, OK. That suite is the offline model-store check. Qwen was not downloaded.

Fedora erase removed every packaged file and left 462 empty directories under `/usr/lib/brt-arcvoice`. nFPM records files, not directory entries, and RPM does not remove unowned directories. The acceptance script counts remaining files, fails if any exist, then deletes only empty directories so the tree check can pass. Debian removed the directories as well. BRT-Build verify checks packaged file paths and passed on all three images.

## What this does not show

These containers have no `/dev/dri` and no Plasma session. The build-host OpenVINO device list was `['CPU', 'GPU']`. That line is recorded in `openvino-devices.txt` as a property of the build machine. It is not a package property and it is not an inference result. CPU is not an application fallback.

Not run, because the required session or model files were not available:

- tray visibility on real KDE Plasma Wayland (offscreen prints `QPlatformNativeInterface::systemTrayWindowChanged` and does not implement a tray)
- physical Ctrl+Alt+S, login autostart, and `kde-setup.sh` against a live `kglobalaccel`
- PipeWire microphone capture
- copy-only mode without uinput (this host can open `/dev/uinput`)
- offline import of the two verified snapshots
- HTTPS download, resume, digest rejection, confirmation and deletion (the Qwen revision pin is still pending; the weights were not fetched)
- GPU inference and VRAM release with a loaded model
- boot of the local `BRT-Debian14-QA` VM; the pinned Debian 14 container was used instead

## Windows

`win11` is a local libvirt domain, powered off, with SPICE graphics and a spicevmc channel. It has no qemu guest agent and no SSH. The Windows scripts are the historical Tk/pystray implementation and hardcode `C:\Intel\whisper`. They do not contain the Linux V3 Qt, PipeWire or model-manager behavior. No portable EXE was built, and those sources are not labeled ArcVoice V3. A port was not started.
