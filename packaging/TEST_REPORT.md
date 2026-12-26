# BRT ArcVoice 3.0.0 packaging test report

Base commits: `main` at `8748fddbc3943f58f39f308ba06eb59859c3c428202b33810af672bb9225fef9`, `build/packaging-v3` (PR #1) at `3ce1ea936b1a028e394e9cbf773fd37a49947c8ad7a641911e5dd86d659e52ef`.
Rebuilt on local branch `dev/release-readiness-v3` with BRT-Build (`cbf4efdd97b1e7118942059c5dd51e171f920c1182796f21ecec9c47bf3d50e0` / tag `v1`, `nFPM 2.49.2`).
Inference architecture (`openvino_genai.ASRPipeline`, GPU-only, separate caches) was preserved unchanged.

Checksums for the rebuilt artifacts:

```
cb1a8b8826bbb05d3a81c35b24b85dc1c79f67dc6a1b61e37eb98e147f51cd3c  brt-arcvoice-3.0.0-linux-x86_64.tar.gz
a087babeeaa5cfff6e64cfea014ae543e06092e76720ce3970928338081eea4d  brt-arcvoice_3.0.0_debian-13_amd64.deb
de224899f0a3f4a5ef637ee7086ca0f3a9c222de761cce8965250feba4897dfa  brt-arcvoice_3.0.0_debian-14_amd64.deb
d273959b6acbabc06520789d5bbf33c3b67da1ff202576f028e0027d7d912281  brt-arcvoice-3.0.0-1.fedora-45.x86_64.rpm
```

| Artifact | Size (bytes) | Environment |
| --- | ---: | --- |
| `brt-arcvoice_3.0.0_debian-13_amd64.deb` | 210659672 | Debian 13.8 Trixie, glibc 2.41, `debian@sha256:3cda3ca472ce45507a5109c6a3907093e24d9ae67d55954c9a07a45665dafba2` |
| `brt-arcvoice_3.0.0_debian-14_amd64.deb` | 210659780 | Debian testing Forky snapshot 2026-11-23, glibc 2.43, `debian@sha256:f3671d5a279b1ae356c7318ce6cdb84c600c2063d708ee97d3cce607bebfb85a` |
| `brt-arcvoice-3.0.0-1.fedora-45.x86_64.rpm` | 217067464 | Fedora 45, glibc 2.44, `docker.io/library/fedora@sha256:a7d72ba2745b100a3351087472e5ee7b2450af7cf331e7673007e3817612839c` |
| `brt-arcvoice-3.0.0-linux-x86_64.tar.gz` | 204801844 | assembled on Debian forky build host, same stage as the packages |

The payload bundles CPython 3.14.10, PySide6 Essentials 6.12.0, shiboken6 6.12.0, OpenVINO 2026.4.1, OpenVINO GenAI 2026.4.1.0, OpenVINO Tokenizers 2026.4.1.0, OpenVINO Telemetry 2025.2.0 and NumPy 2.5.4 from `uv.lock`, with `glibc` ceiling `2.34` (`PySide6/QtCore.abi3.so`). `usr/share/doc/brt-arcvoice/THIRD-PARTY.txt` and `licenses/` include CPython PSF-2.0, OpenVINO/GenAI/Tokenizers/Telemetry Apache-2.0 + third-party lists, NumPy licenses, and Qt/PySide6 LGPL-3.0 / GPL-3.0 texts (from `/usr/share/common-licenses`).

Content audit across all 4 artifacts (DEB 13: 5,674 entries; DEB 14: 5,674 entries; RPM 45: 5,163 entries; portable tar.gz: 5,678 entries): zero model weights, caches, `__pycache__`, `.pyc`, logs, audio files, tokens, `config_v3.json`, `install_linux.sh`, `.venv`, `.git`, `.env`, or `GEMINI.md`. One harmless 0-byte `site-packages/.lock` file created by `uv pip install --target` is present in all 4 archives. `snapshots.json` inside the stage pins `qwen3.revision` to `a99850c0b1778aa3bc8172d389f17ad4a22a9fef` (`fp16-int8-bb0740b326c4a687`).

## What passed

- Unit and Qt offscreen lifecycle suite (`QT_QPA_PLATFORM=offscreen ... unittest discover -v -s . -p test_*.py`): **24 tests, OK** (all 5 original `test_model_store.py` tests + 16 new model-store hardening tests + 3 `test_lifecycle.py` tests).
- `packaging/run_one_image.sh` + `packaging/accept.sh` + `brt_build.py verify` in each pinned container:
  - Debian 13: `accept-ok deb`, `DEB install, run, and removal checks passed`, `image-ok debian-13`.
  - Debian 14: `accept-ok deb`, `DEB install, run, and removal checks passed`, `image-ok debian-14`.
  - Fedora 45: `accept-ok rpm`, `RPM install, run, and removal checks passed`, `image-ok fedora-45`.
- Note on `brt_build.py verify` on Debian: `accept.sh` sets `PYTHONDONTWRITEBYTECODE=1` and removes cleanly, whereas upstream `brt_build.py verify` runs `packaging_check.py` without `PYTHONDONTWRITEBYTECODE=1`, so `dpkg` prints `__pycache__` non-empty warnings on `verify`'s own remove step.
- Note on Fedora RPM erase: RPM removes all packaged files and leaves **462 empty directories** under `/usr/lib/brt-arcvoice`, because BRT-Build v1 (`nFPM 2.49.2`) emits file entries only (`iter_stage_files`). No dangerous `rm -rf` script was added; the fix belongs upstream in `root-keeper/BRT-Build`.
- Host isolated Intel Arc B580 GPU & Hugging Face verification (run outside containers with isolated XDG dirs; `/home/fqu/AI-Models` used strictly read-only):
  - All 17 files of `FqU/Qwen3-ASR-1.7B-OpenVINO-FP16-INT8` at `a99850c0b1778aa3bc8172d389f17ad4a22a9fef` match `snapshots.json`, remote sizes, LFS OIDs and `SHA256SUMS`.
  - Real HTTPS download, cancel at 3.77s (`1,057,354` partial bytes, `dest_exists=False`), HTTP Range resume (`90.20s`, 25.2–31.4 MiB/s), and 17-file SHA-256 verification (`5.22s`).
  - Qwen3 cold load `15.21s` / warm load `0.88s` (27 cache files in `cache/arcvoice/qwen3`); RU/EN/auto/context recognition passed (`0.364–1.141s`, RTF `0.074–0.313`).
  - Whisper cold load `9.41s` / warm load `0.83s` (20 cache files in `cache/arcvoice/whisper`); RU/EN/auto recognition passed (`0.115–0.391s`, RTF `0.021–0.107`).
  - Offline locally imported Whisper verified and inferred on GPU inside `unshare -r -n` (no network).
  - UI (`cmb_model`) and tray (`tray_model_actions`) model switching, VRAM release (`2329.3 -> 1008.4 MiB`, `2473.6 -> 1006.2 MiB`, quit `2363.4 -> 1008.7 MiB`), settings persistence, single-instance lock, IPC socket (`0o600`), and `arc_voice_toggle.py`.
  - No-GPU refusal in `C` and `ru_RU.UTF-8` locales without marking installed models damaged.
  - Graceful `SIGTERM` exit during model load (`rc=0`, `2.62s`) and active PipeWire recording (`rc=0`, `0.16s`, `stopped_pw=True`).
  - Isolated `packaging/kde-setup.sh` dry run (temp XDG dirs, empty `DBUS_SESSION_BUS_ADDRESS`).

## Not verified (requires live Plasma session, VM, or owner action)

- Tray icon rendering and context menu interaction on a live KDE Plasma 6 Wayland panel (`offscreen` does not implement a tray).
- Physical `Ctrl+Alt+S` shortcut registration and trigger via live `kglobalaccel`, plus real login autostart.
- Live PipeWire microphone speech capture into interactive `Ctrl+V` / `Ctrl+Shift+V` target applications.
- Real host test without `/dev/uinput` write permission (copy-only path was verified in unit tests).
- Boot and interactive test inside `BRT-Debian14-QA` VM.
- Fresh GitHub Actions CI run on `dev/release-readiness-v3` (branch not pushed).

## Windows

Historical Windows scripts remain unmodified and are not part of the Linux 3.0.0 release. See `ARCVOICE_RELEASE_READINESS.md` for the separate Windows 11 x86_64 experimental port plan.
