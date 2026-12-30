# BRT ArcVoice 3.0.0

Linux release-candidate packages prepared on `dev/release-readiness-v3` (branched from `build/packaging-v3` at `3ce1ea936b`). This draft is not a published release.

**License:** BRT™ ArcVoice source code is licensed under **GNU General Public License v3.0 or later (`GPL-3.0-or-later`)**. Combined Linux binary packages bundling PySide6/Qt 6.12.0 are distributed under **GNU GPL v3.0 (`GPL-3.0`)**. Third-party ASR models are excluded and keep their own licenses (Whisper: MIT; Qwen3-ASR: Apache-2.0).

**Platform support:** **Linux is the only officially supported platform.** Windows is not on the project roadmap. Historical Windows scripts retained in the repository are **Experimental / Unsupported — provided as is.**

## Packages

- `brt-arcvoice_3.0.0_debian-13_amd64.deb` — Debian 13 Trixie (`209,759,336` bytes)
- `brt-arcvoice_3.0.0_debian-14_amd64.deb` — Debian testing Forky snapshot used by BRT-Build (`209,759,380` bytes; Debian 14 is not a stable release)
- `brt-arcvoice-3.0.0-1.fedora-45.x86_64.rpm` — Fedora 45 (`216,184,715` bytes)
- `brt-arcvoice-3.0.0-linux-x86_64.tar.gz` — portable archive (`203,940,435` bytes); extract and run `./arc-voice`

SHA-256:

```
9e87fe52ccf5406885ecf4e9819834b8765b4bcc56e2d62ae55663de0fe11012  brt-arcvoice-3.0.0-linux-x86_64.tar.gz
f55849f315a281fad7173071c59359f174fa96bdff769be8ca651355bf926a20  brt-arcvoice_3.0.0_debian-13_amd64.deb
33627bcf9b0623bcc1094f6ec79b1b838547d0a107e99264686b1fd6c1c2febb  brt-arcvoice_3.0.0_debian-14_amd64.deb
0654ccd252e0ae7e740a9ca53090de13661786330c7b628d9db3c1f12cf4274e  brt-arcvoice-3.0.0-1.fedora-45.x86_64.rpm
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
- Network redistribution of combined binaries follows GPLv3 §6(d) (see `CORRESPONDING-SOURCE.txt` and `LICENSE_AUDIT.md` for exact versioned upstream source references).
- No Windows builds are planned or supported.

See `docs/LICENSE_AUDIT.md`, `packaging/TEST_REPORT.md`, `packaging/HOST-REQUIREMENTS.txt`, and `docs/ARCVOICE_RELEASE_READINESS.md`.
