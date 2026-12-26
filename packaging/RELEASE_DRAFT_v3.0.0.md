# BRT ArcVoice 3.0.0

Linux release-candidate packages prepared on `dev/release-readiness-v3` (branched from `build/packaging-v3` at `3ce1ea936b`). This draft is not a published release. The project license is undecided and is intentionally omitted from the packages.

## Packages

- `brt-arcvoice_3.0.0_debian-13_amd64.deb` — Debian 13 Trixie (`210,659,672` bytes)
- `brt-arcvoice_3.0.0_debian-14_amd64.deb` — Debian testing Forky snapshot used by BRT-Build (`210,659,780` bytes; Debian 14 is not a stable release)
- `brt-arcvoice-3.0.0-1.fedora-45.x86_64.rpm` — Fedora 45 (`217,067,464` bytes)
- `brt-arcvoice-3.0.0-linux-x86_64.tar.gz` — portable archive (`204,801,844` bytes); extract and run `./arc-voice`

SHA-256:

```
cb1a8b8826bbb05d3a81c35b24b85dc1c79f67dc6a1b61e37eb98e147f51cd3c  brt-arcvoice-3.0.0-linux-x86_64.tar.gz
a087babeeaa5cfff6e64cfea014ae543e06092e76720ce3970928338081eea4d  brt-arcvoice_3.0.0_debian-13_amd64.deb
de224899f0a3f4a5ef637ee7086ca0f3a9c222de761cce8965250feba4897dfa  brt-arcvoice_3.0.0_debian-14_amd64.deb
d273959b6acbabc06520789d5bbf33c3b67da1ff202576f028e0027d7d912281  brt-arcvoice-3.0.0-1.fedora-45.x86_64.rpm
```

Each package bundles CPython 3.14.10, PySide6 Essentials 6.12.0, shiboken6 6.12.0, OpenVINO 2026.4.1 / GenAI 2026.4.1.0, and NumPy 2.5.4 from `uv.lock`, along with third-party license notices under `/usr/share/doc/brt-arcvoice/`. Model weights, GPU drivers, user settings and tokens are excluded. Intel OpenCL and the kernel driver stay on the operating system.

After installation the commands are `arc-voice` and `arc-voice-toggle`. Shortcut registration and autostart are opt-in:

```
/usr/lib/brt-arcvoice/kde-setup.sh
```

Installation does not run `install_linux.sh`.

## Highlights

- `FqU/Qwen3-ASR-1.7B-OpenVINO-FP16-INT8` pinned to immutable commit `a99850c0b1778aa3bc8172d389f17ad4a22a9fef` (snapshot `fp16-int8-bb0740b326c4a687`), with all 17 files verified by size and SHA-256.
- Hardened model manager: in-place repair for corrupted installed models, strict HTTP 200/206/416 and `Content-Range` validation, automatic recovery for oversized/corrupted partials, disk-space checks, in-process and cross-process locking, symlink and traversal protection, safe ownership marker handling, pipeline release before active-model deletion, and clean shutdown during downloads.
- Verified on Intel Arc B580 (GPU-only `ASRPipeline`, no CPU fallback) with both Qwen3-ASR 1.7B and Whisper Large-v3 Turbo FP16, Russian/English/auto-detect, Qwen context hints, offline import, and UI/tray switching.
- Immutable SHA pin on `BRT-Build` in GitHub Actions (`publish: false`).

## Limits

- Live KDE Plasma 6 tray rendering, physical `Ctrl+Alt+S` trigger, interactive microphone capture into `Ctrl+V`/`Ctrl+Shift+V` target apps, and real non-`uinput` host tests remain to be signed off in a live session/VM.
- Fedora RPM removal deletes all packaged files and leaves 462 empty directories under `/usr/lib/brt-arcvoice` due to upstream BRT-Build v1 (`nFPM 2.49.2`) emitting file entries only. User data under XDG `arcvoice` directories is preserved.
- There is no Windows V3 package. Historical Windows scripts are retained for reference only.
- Project license decision and public release publishing remain pending owner approval.

See `packaging/TEST_REPORT.md`, `packaging/HOST-REQUIREMENTS.txt`, and `ARCVOICE_RELEASE_READINESS.md`.
