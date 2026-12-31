# BRT™ ArcVoice 4.1.0 development handoff

**Status on 2026-12-31** · Local development, release blocked. The published v4.0.0 is a pre-release. v3.0.0 remains stable. No push, main merge, tag, release, host install, desktop reconfiguration or physical microphone capture is authorized.

## Resume here

- Use the existing checkout and branch `release/v4.1.0`. Remote HEAD, main and v4.0.0 matched `b3b43d3` at intake. Commit `ed85301` preserves the previously uncommitted audit byte for byte. Check `git status -sb` and `git log -8 --oneline` before resuming.
- The [current register](v4.1_features.md#section-h--410-execution-record) tracks evidence, remaining checks and new findings. Sections A–G are the historical audit. The owner permits feature work once blockers are resolved and automated baseline workflows succeed. Section F and final package gates remain mandatory before stable publication.
- Local environment only — source `~/.cache/arcvoice-41/env` from the checkout for builds, isolated XDG paths, temporary directories and test commands. It disconnects the host Wayland display and session bus. Keep them disconnected for tests. Logs and build output are under `$AV/logs` and `$CARGO_TARGET_DIR`. Test profiles, diagnostic runtimes and any new models belong under `$M` (`~/AI-Models/arcvoice-v4.1-dev`). Read existing models under `$SPEECH`, artifacts and fixtures under `$V4` without modifying them. Use a private compositor and DBus session for GUI tests. Do not run legacy desktop tests on the owner's session.
- Latest verified change — `15729e4` (runtime layout, binding, staged extraction). `bash "$AV/check" name` runs the offline suite into a named log. `bash "$AV/check-runtime"` tests both real distributions with the most recently built runtime regression binary. Logs in `$AV/logs`.
- Next operation — AUD-002/006. Replace the broken zero-size fallback, verify range/cancellation/proxy behavior and implement a pinned atomic installer under the selected storage root. GUI/worker E2E and all release gates remain open.

## Historical v4.0 development record

The original 2026-12-30 notes below describe pre-audit evidence only. They do not establish acceptance of 4.1.

### v4.0 implementation report (2026-12-30)

- **Completed:**
  - All v4 product, model, GUI, and packaging decisions are finalized ([docs/v4_features.md](v4_features.md), [docs/ARCHITECTURE.md](ARCHITECTURE.md)).
  - Superseded v3 Python/Qt/packaging files are archived under `legacy/v3/` (commit `1acec95` on `main`; Windows legacy scripts in `legacy/` untouched).
  - **Phase 0 hardware & Rust verification is complete** (`docs/v4_features.md` §7.1):
    - `Telegram TinyASR` (`en-ru-uk`, native Rust CPU AVX2): batch 28–41× RT, live 2.4× RT, 57–116 MiB RSS.
    - `Whisper Large-v3 Turbo` (`openvino-genai 0.11.2` `dlopen`, Intel Arc B580): cold `9.55s`, warm `0.59s`, RU `0.244s`, EN `0.155s`.
    - `GigaAM-v3 e2e_rnnt` (own FP16 OpenVINO IR export, `openvino 0.11.2` `dlopen`, Intel Arc B580): exact PyTorch match, warm `0.34s`, encoder `9.2 ms`, total **`78.5 ms` (143× RT)**.
    - Trimmed OpenVINO GenAI `2026.5.1.0` runtime measured at **`38 MiB` `.tar.zst` / `47 MiB` `.tar.gz`** (`144 MiB` unpacked).
  - Full documentation suite written before Phase 1 code begins (`AGENTS.md`, `docs/ARCHITECTURE.md`, `docs/MODEL_SOURCE.md`, `docs/ROADMAP.md`, `docs/HANDOFF.md`, `docs/v4_features.md`).
  - **Phase 1 (Rust core engine, backends & regression suite) is complete** (`docs/ROADMAP.md`):
    - Vendored `third_party/tinyasr/` (832 KiB, API v10, Apache-2.0, zero `models/`); reclaimed 3.3 GiB git cache.
    - Root `arc-voice` crate (`Cargo.toml`, `GPL-3.0-or-later`, release binary `6.4 MiB`) implementing `config`, `logging`, `ipc`, `audio/{capture,vad,chimes,file_decode}`, `postprocess/dictionary`, `wayland/{clipboard,uinput}`, `asr/{mod,openvino_rt,tinyasr_backend,whisper_backend,gigaam_backend}`, `store/{mod,downloader,hf_catalog}`, and headless CLI (`src/main.rs`).
    - Self-contained `RTLD_NOW | RTLD_GLOBAL` OpenVINO preloader works with `LD_LIBRARY_PATH` unset.
    - Offline regressions (`cargo test`): **19/19 passed** (0 warnings in `arc-voice`).
    - Hardware regressions (`hw_regression`, `env -u LD_LIBRARY_PATH`): **7/7 passed** (including `max_abs_diff = 0.000750` HTK log-mel, exact GigaAM-v3 match on 11.29s, 1s/5s/20s/35.9s chunked/silence, TinyASR batch/live/`tinylid`, Whisper Turbo without `LD_LIBRARY_PATH`, and **6/6 round-trips / 12 GPU switches `Whisper ↔ GigaAM` + `--precompile` with zero SIGSEGV**).
  - **Phase 2 (GTK4 + Relm4 `libadwaita 1.5+` GUI, HUD, Tray, Shortcuts & combined regressions) is complete** (`docs/ROADMAP.md`):
    - Added `build.rs` (dev-only rpath when `gtk4-layer-shell` lives outside `/usr/lib*`/`/lib*`), `src/history.rs`, `src/controller.rs`, `src/wayland/shortcuts.rs` (`ashpd 0.14` `GlobalShortcuts` + KDE Plasma 6 `Ctrl+Alt+S` + autostart), and `src/ui/{mod,i18n,tray,hud,dict_dialog,models_dialog,app}.rs`.
    - Extended `src/config.rs` (`HudPosition`, `ui_language`, `autostart`, backward-compatible with Phase 1 JSON) and updated `src/main.rs` (fast pre-GTK IPC exit + `--minimized` / `--smoke-gui`).
    - Combined offline regressions (`cargo test`): **36/36 passed** (19 Phase 1 + 8 extended Phase 1 + 9 Phase 2), zero warnings in `arc-voice`.
    - Combined hardware & live KDE Plasma 6 Wayland regressions (`hw_regression`, `env -u LD_LIBRARY_PATH`): **11/11 passed**, confirming `layer_shell=true`, `wl-copy` returning in `0.005s`, real PipeWire microphone names, automatic CPU fallback without OpenVINO (`fallback=true:model=tinyasr:en-ru-uk:state=ready:tinyasr:en-ru-uk:CPU`), GPU GigaAM startup with isolated `--precompile`, IPC `--status`/`--quit`, 6/6 GPU switches (zero SIGSEGV), and 3-engine `Controller` E2E with dictionary.
    - `--no-default-features` check passed (clean GNOME fallback build). Release binary: **`17 MiB` unstripped / `13 MiB` stripped**.
    - **Owner-verified live polish (`2026-12-30`):** fixed critical `wl-copy` piped-stderr daemon hang (`Stdio::null()` + `wait()`), fixed live Wayland auto-paste (**`Ctrl+V` verified working by owner on KDE Plasma 6 Wayland** via eager `/dev/uinput` init with `80 ms` settle + `70 ms` post-`wl-copy` delay + `300 ms` restore delay), resolved real PipeWire mic names from `pactl` `properties`, added 9-position HUD placement, added GUI **Models storage folder** picker (`custom_models_dir`), hid Download buttons on installed runtime/models, added `ComboRow` hover tooltips + installed-only model dropdown + hero spinner + grey literal/regex dictionary placeholders, and immediate tray/HUD/dialog UI language switching with restart toast for the main window.
  - **Phase 3 (live streaming during active speech, Batch-only idle GPU VRAM unload & parallel load-on-record) is complete** (`docs/ROADMAP.md`):
    - Added shared VAD + sliding-window LocalAgreement streaming adapter (`src/asr/live_window.rs`, `SileroVad::chunk_probability`), `TinyASR` live `tinylid` auto-detect + `Event::Replace` deduplication (`src/asr/tinyasr_backend.rs`), and opt-in experimental live streaming for `GigaAM-v3 E2E` (`src/asr/gigaam_backend.rs`) and `Whisper Large-v3 Turbo` (`src/asr/whisper_backend.rs`; `Whisper Large-v3` remains Batch-only).
    - Upgraded `src/controller.rs` with `AudioCaptureHandle` / `CaptureFactory`, dedicated `"arcvoice-live-stream"` worker (live `PartialText` + commit-chunk paste **during active speech**, smart spacing via `format_live_chunk`, single session clipboard save/restore, clean cancel), `EngineState::Standby` Batch-only idle VRAM unload (exempt in Real-Time/CPU/0), auto-reload on Batch→RealTime switch, and parallel warm-load while recording / decoding audio files.
    - Updated `src/ui/hud.rs` (`update_partial`), `src/ui/i18n.rs` (replaced all Phase 2 placeholder strings in EN/RU + `lbl_status_standby`), `src/ui/app.rs` (`Standby` state handling + accurate mode subtitles), and `src/main.rs` (`--transcribe ... --live`).
    - Combined offline regressions (`cargo test`): **52/52 passed** (27 Phase 1 + 9 Phase 2 + 12 Phase 3 `regression_phase3_streaming_and_vram` + 4 whole-app `integration_full_app`), zero warnings in `arc-voice`.
    - Combined hardware & live KDE Plasma 6 Wayland regressions (`hw_regression`, `env -u LD_LIBRARY_PATH`): **17/17 passed** (all 11 Phase 1/2 + 6 Phase 3 tests incl. `hw_phase3_gpu_worker_releases_100_percent_vram`: `Whisper Turbo` `1786.8 MiB → 0.0 MiB`, `GigaAM-v3` `652.8 MiB → 0.0 MiB` after worker exit).
    - **Owner live-test fixes (`2026-12-30`):** added isolated `--gpu-worker` subprocess (`src/asr/gpu_worker.rs`), `1.5 s` UI switch debounce + `12 s` delayed GPU unload on GPU→`TinyASR` switch, optional `keep_tinyasr_preloaded` hot-standby CPU fallback (`~75–130 MiB` peak RSS), monotonic `align_uncommitted_start` fix for `GigaAM-v3` live repetition, 100-language native-script searchable picker (`src/languages.rs`: 99 Whisper + `yue`), Settings redirect/highlight on unenabled GPU Real-Time, `"Don't show again"` dialogs for `GigaAM-v3` live and Real-Time VAD auto-stop, VAD pause in seconds (`1.0–30.0 s`, step `0.5 s`, default `6.0 s`), `docs/v4.1_features.md`, and contributor guide in `AGENTS.md`.
  - **Phase 4 (cross-distro Podman packaging, trimmed OpenVINO runtime & acceptance tests) is complete** (`docs/ROADMAP.md`):
    - Built in Snapper-safe `/home/fqu/.cache/arcvoice-v4-spike/dist-v4/` with strict `--memory=4500m` & `CARGO_BUILD_JOBS=2`:
      - `brt-arcvoice_4.0.0_ubuntu24.04_amd64.deb` (`3.6 MiB`, private MIT `gtk4-layer-shell v1.0.4`)
      - `brt-arcvoice_4.0.0_debian13_amd64.deb` (`3.6 MiB`)
      - `brt-arcvoice-4.0.0-1.fc42.x86_64.rpm` (`3.9 MiB`)
      - `BRT-ArcVoice-4.0.0-x86_64.AppImage` (`27 MiB`, Ubuntu 24.04 `glibc 2.39` base) + `brt-arcvoice-4.0.0-linux-x86_64.tar.gz` (`5.1 MiB`)
      - `packaging/PKGBUILD` (Arch Linux / AUR-ready)
      - `openvino-genai-2026.5.1.0-linux-x86_64-trimmed.tar.zst` (`34 MiB`) & `.tar.gz` (`46 MiB`, `patchelf --set-rpath '$ORIGIN'` + Intel notices) + `SHA256SUMS`
    - Passed `packaging/audit_packages.py`, container install tests (`ubuntu:24.04`, `debian:trixie`, `fedora:42`), live host trimmed-OpenVINO tests (`whisper-turbo` & `gigaam-v3` without `LD_LIBRARY_PATH`), and live cross-distro **AppImage** `--smoke-gui` on Debian 14 KDE Plasma 6 Wayland + Intel Arc B580 (`layer_shell=true:fallback=false:model=gigaam-v3:state=ready:gigaam-v3:Intel GPU`).
