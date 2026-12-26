# BRT ArcVoice 3.0.0

Linux release-candidate packages prepared on `dev/release-readiness-v3` (branched from `build/packaging-v3` at `3ce1ea936b`). This draft is not a published release.

**License:** BRT™ ArcVoice source code is licensed under **GNU General Public License v3.0 or later (`GPL-3.0-or-later`)**. Combined Linux binary packages bundling PySide6/Qt 6.12.0 are distributed under **GNU GPL v3.0 (`GPL-3.0`)**. Third-party ASR models are excluded and keep their own licenses (Whisper: MIT; Qwen3-ASR: Apache-2.0).

**Platform support:** **Linux is the only officially supported platform.** Windows is not on the project roadmap. Historical Windows scripts retained in the repository are **Experimental / Unsupported — provided as is.**

## Packages

- `brt-arcvoice_3.0.0_debian-13_amd64.deb` — Debian 13 Trixie (`209,756,944` bytes)
- `brt-arcvoice_3.0.0_debian-14_amd64.deb` — Debian testing Forky snapshot used by BRT-Build (`209,756,958` bytes; Debian 14 is not a stable release)
- `brt-arcvoice-3.0.0-1.fedora-45.x86_64.rpm` — Fedora 45 (`216,182,154` bytes)
- `brt-arcvoice-3.0.0-linux-x86_64.tar.gz` — portable archive (`203,933,508` bytes); extract and run `./arc-voice`

SHA-256:

```
ae6bb570a6e21c0c0c71817b54964874efa4db452fccda5895be10545258bfce  brt-arcvoice-3.0.0-linux-x86_64.tar.gz
3243a055d6dfae229e311b8965ec6805e18dd929d90f0b6b6cd10c2264c106ea  brt-arcvoice_3.0.0_debian-13_amd64.deb
0b42d2674b7d70e8229bcd15ebf39daf4f60e2ea869dc1d5819246dd367d0381  brt-arcvoice_3.0.0_debian-14_amd64.deb
a95dde5f8afaa9c2fca8b6404cbc1d6386e1eedfb814d391f4d4368131d6d58f  brt-arcvoice-3.0.0-1.fedora-45.x86_64.rpm
```

Each package bundles CPython 3.14.10 (with unused `_dbm.so` / Berkeley DB 6.0.19 AGPL-3.0 stripped), PySide6 Essentials 6.12.0, shiboken6 6.12.0, OpenVINO 2026.4.1 / GenAI 2026.4.1.0, and NumPy 2.5.4 from `uv.lock`, along with `LICENSE`, `NOTICE`, `THIRD-PARTY.txt`, `CORRESPONDING-SOURCE.txt`, and `licenses/` under `/usr/share/doc/brt-arcvoice/` (and at the root of the portable archive). Model weights, GPU drivers, user settings and tokens are excluded. Intel OpenCL and the kernel driver stay on the operating system.

After installation the commands are `arc-voice` and `arc-voice-toggle`. Shortcut registration and autostart are opt-in:

```
/usr/lib/brt-arcvoice/kde-setup.sh
```

Installation does not run `install_linux.sh`.

## Highlights

- `GPL-3.0-or-later` licensing finalized with official `LICENSE`, `NOTICE`, `LICENSE_AUDIT.md`, SPDX headers, RPM `License: GPL-3.0-or-later`, `CORRESPONDING-SOURCE.txt`, and stripped unused Berkeley DB `_dbm.so`.
- `FqU/Qwen3-ASR-1.7B-OpenVINO-FP16-INT8` pinned to immutable commit `a99850c0b1778aa3bc8172d389f17ad4a22a9fef` (snapshot `fp16-int8-bb0740b326c4a687`), with all 17 files verified by size and SHA-256.
- Hardened model manager: in-place repair for corrupted installed models, strict HTTP 200/206/416 and `Content-Range` validation, automatic recovery for oversized/corrupted partials, disk-space checks, in-process and cross-process locking, symlink and traversal protection, safe ownership marker handling, pipeline release before active-model deletion, and clean shutdown during downloads.
- Verified on Intel Arc B580 (GPU-only `ASRPipeline`, no CPU fallback) with both Qwen3-ASR 1.7B and Whisper Large-v3 Turbo FP16, Russian/English/auto-detect, Qwen context hints, offline import, and UI/tray switching.
- Immutable SHA pin on `BRT-Build` in GitHub Actions (`publish: false`).

## Limits

- Live KDE Plasma 6 tray rendering, physical `Ctrl+Alt+S` trigger, interactive microphone capture into `Ctrl+V`/`Ctrl+Shift+V` target apps, and real non-`uinput` host tests remain to be signed off in a live session/VM.
- Fedora RPM removal deletes all packaged files and leaves 462 empty directories under `/usr/lib/brt-arcvoice` due to upstream BRT-Build v1 (`nFPM 2.49.2`) emitting file entries only. User data under XDG `arcvoice` directories is preserved.
- Public redistribution of combined binaries requires fulfilling GPLv3 §6(d) / §6(b) Corresponding Source obligations (see `CORRESPONDING-SOURCE.txt` and `LICENSE_AUDIT.md`).
- No Windows builds are planned or supported.

See `LICENSE_AUDIT.md`, `packaging/TEST_REPORT.md`, `packaging/HOST-REQUIREMENTS.txt`, and `ARCVOICE_RELEASE_READINESS.md`.
