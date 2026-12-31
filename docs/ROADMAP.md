# BRT™ ArcVoice — Implementation roadmap

Development is local on `release/v4.1.0`. The [execution register](v4.1_features.md#section-h--410-execution-record) and [handoff](HANDOFF.md) supersede earlier release readiness claims.

## 4.1.0 sequence

- [x] Prove bounded runtime resolution and staged extraction on compact and official archives (`15729e4`).
- [ ] Stabilize first launch, downloads, model import and activation. Cover with offline regressions and isolated GUI tests.
- [ ] Finish AUD-006 through AUD-021, including worker recovery, resource bounds, CLI parity, desktop integration and packaging controls. Re-audit and reproduce additional issues independently.
- [ ] Pass clean CPU and Intel GPU workflows without overrides, import and fault tests before feature work.
- [ ] Validate continuous dictation, full Large-v3 live, GigaAM live performance and Parakeet TDT on the target hardware.
- [ ] Polish both locales, repeat baseline tests, build and test final packages with Podman. Check provenance, notices, reproducibility and checksums.
- [ ] Complete owner acceptance in Section F and all five release gates. No automatic publication.

## Historical v4.0 milestones

The results below predate the first-launch audit. They describe the original build only.

## Phase 0 — Technical Spike & Risk Verification (`DONE` — 2026-12-30)
- [x] Archive v3 Python/Qt/packaging into `legacy/v3/` (local commit `1acec95`), keeping Windows legacy files untouched.
- [x] Verify `dkaraush/tinyasr` (`en-ru-uk` + `silero_vad` + `tinylid` + `tinypar`) natively in Rust on CPU AVX2 (batch 28–41× RT, live 2.4× RT, 57–116 MiB RSS).
- [x] Verify `openvino-genai 0.11.2` `runtime-linking` (`dlopen`) + `WhisperPipeline` on Intel Arc B580 (cold `9.55s`, warm `0.59s`, RU `0.244s`, EN `0.155s`).
- [x] Export `ai-sage/GigaAM-v3@e2e_rnnt` to OpenVINO IR FP16 (`/home/fqu/AI-Models/speech/gigaam-v3-e2e-rnnt-ov/`, 428 MiB, `SHA256SUMS`), verify exact PyTorch match, and run from Rust `openvino 0.11.2` on Arc B580 (warm `0.34s`, encoder `9.2 ms`, total `78.5 ms` / 143× RT).
- [x] Measure OpenVINO GenAI `2026.5.1.0` trimmed runtime (`38 MiB` `.tar.zst` / `47 MiB` `.tar.gz`) and identify missing `RUNPATH=$ORIGIN` pitfall.
- [x] Complete v4 documentation suite (`AGENTS.md`, `docs/ARCHITECTURE.md`, `docs/MODEL_SOURCE.md`, `docs/ROADMAP.md`, `docs/HANDOFF.md`, `docs/v4_features.md`).

- [x] Publish `/home/fqu/AI-Models/speech/gigaam-v3-e2e-rnnt-ov/` (with Model Card `README.md` and `SHA256SUMS`) to [FqU/GigaAM-v3-E2E-RNNT-OpenVINO-FP16](https://huggingface.co/FqU/GigaAM-v3-E2E-RNNT-OpenVINO-FP16) at pinned commit `6391ced2edf81573ea7c79c30769865632e35f37`, and record it in `docs/MODEL_SOURCE.md` and `src/store/mod.rs`.

---

## Phase 1 — Rust Core Engine & Backends (`DONE` — 2026-12-30)
**Goal:** Headless, fully tested Rust core library + CLI smoke runner covering all 3 engines, audio/VAD, Wayland I/O, and downloads.

- [x] **Cargo scaffold & vendoring:** root `Cargo.toml` (`GPL-3.0-or-later`), vendored `third_party/tinyasr/` (832 KiB pure Rust from commit `c2e03f2`, API v10, Apache-2.0 `LICENSE`, zero `models/`; reclaimed 3.3 GiB git cache), crates.io `openvino = "0.11.2"` & `openvino-genai = "0.11.2"` (`runtime-linking`).
- [x] **Core infrastructure:** `src/config.rs` (XDG paths + atomic `config_v4.json`), `src/logging.rs` (size-capped rotating logger `arcvoice.log` + `.1`/`.2`), `src/ipc.rs` (single-instance `flock` & `0o600` Unix socket for `toggle`/`start`/`stop`/`cancel`/`show`/`status`/`quit`), early CLI dispatch in `src/main.rs`.
- [x] **ASR backends (`AsrBackend` trait with reserved `Parakeet TDT 0.6B v3` slot):**
  - `TinyAsrBackend`: batch + native live `Session` + `tinylid` auto-detect + context biasing.
  - `OpenVinoRuntime`: layout discovery + `RTLD_NOW | RTLD_GLOBAL` preloader (works with `LD_LIBRARY_PATH` unset) + `--precompile` cold-compile isolation helper.
  - `WhisperOpenVinoBackend`: `Whisper Large-v3 Turbo` (*Recommended*) + `Whisper Large-v3`.
  - `GigaAmOpenVinoBackend`: pure-Rust 64-bin HTK log-mel (`max_abs_diff = 0.000750` vs `torchaudio`), cached greedy RNN-T (`encoded_len` as `i32`), pure-Rust SentencePiece protobuf decoder, Silero VAD >25 s chunking.
- [x] **Audio, post-processing & Wayland I/O:** PipeWire `pw-record` capture, live `pactl` source enumeration, chimes + mute toggle, Silero VAD silence trimming & auto-stop on pause, system `ffmpeg` file decoder, Unicode-aware replacement dictionary (`dictionary.json`), trailing space, `wl-paste`/`wl-copy` clipboard save/restore, `/dev/uinput` virtual keyboard (`Ctrl+V` / `Ctrl+Shift+V`) with `CopyOnly` fallback.
- [x] **Model & runtime store:** resumable HTTP Range downloader (200/206/416, `statvfs` check, cancel), SHA-256 & Git-blob SHA-1 verification, atomic rename, in-place repair, `.partial` cleanup, safe `.tar.gz`/`.tar.zst` extraction, pinned manifests (`whisper-turbo`, `whisper-v3`, `gigaam-v3`, `tinyasr-shared`), dynamic HF TinyASR catalog search (`fr-de` verified live).

**Verified Phase 1 Exit Criteria (`2026-12-30`):**
- Offline regression suite: **19/19 passed** (`cargo test`: `regression_config_and_logging`, `regression_dictionary`, `regression_ipc`, `regression_store`, `regression_audio_and_gigaam_math`), zero warnings in `arc-voice`.
- Hardware regression suite (`hw_regression`, run with `env -u LD_LIBRARY_PATH`): **7/7 passed** — HTK log-mel `max_abs_diff = 0.000750`, SentencePiece exact match, Silero VAD trim/auto-stop/35.9s chunking, TinyASR batch/live/`tinylid`, Whisper Turbo `dlopen` without `LD_LIBRARY_PATH`, GigaAM multi-length (1s/5s/11.29s exact match/20s/35.9s chunked/silence), and **6/6 round-trips (12 GPU switches) `Whisper ↔ GigaAM` + `--precompile` with zero SIGSEGV**.
- CLI smoke tests passed (`--list-mics`, `--search-tinyasr fr`, `--transcribe tinyasr:en-ru-uk`, `--transcribe gigaam-v3`, `--transcribe whisper-turbo`). Release binary size: **`6.4 MiB`**.

---

## Phase 2 — GTK4 + Relm4 GUI, HUD, Tray & Shortcuts (`DONE` — 2026-12-30)
**Goal:** Complete GNOME HIG-compliant desktop application usable daily on KDE Plasma 6, GNOME, Hyprland, and Sway.

1. **Main Window (`libadwaita 1.5+` / Relm4):**
   - [x] Model selector (`Whisper Large-v3 Turbo (Recommended)`, `Whisper Large-v3`, `GigaAM-v3 E2E`, `TinyASR` + active language pack), language selector, paste mode, microphone selector with live refresh (↻), Batch vs. Real-Time mode toggle, VAD options, audio file Drag-and-Drop & file picker, in-memory Transcript History (last 20 items, 1-click copy), RU/EN localization (`src/ui/app.rs`, `src/ui/i18n.rs`, `src/history.rs`).
2. **Dialogs:**
   - [x] **Model Manager (`src/ui/models_dialog.rs`):** install/resume/repair/delete models, Hugging Face language search for independent TinyASR packs, OpenVINO GPU runtime download & local-folder override.
   - [x] **Replacement Dictionary Editor (`src/ui/dict_dialog.rs`):** add/edit/remove/toggle rules with live preview directly in GUI.
3. **Desktop Integration:**
   - [x] **`ksni` system tray (`src/ui/tray.rs`):** recording indicator (ARGB32 icons), model switch, paste mode switch (`Ctrl+V` / `Ctrl+Shift+V` / `Copy only`), mute toggle, open window, quit.
   - [x] **Floating HUD (`src/ui/hud.rs`, `gtk4-layer-shell`):** non-focusable pill (`KeyboardMode::None`) with timer, live RMS meter, status, and live partial text on KDE/Hyprland/Sway; clean tray+chimes fallback when built with `--no-default-features` or on GNOME Mutter.
   - [x] **Global Shortcuts (`src/wayland/shortcuts.rs`):** `ashpd` `xdg-desktop-portal` `GlobalShortcuts` + in-app KDE Plasma 6 shortcut setup button (`Ctrl+Alt+S`) + autostart toggle + `arc-voice --toggle` fallback.
4. **Core Engine Orchestration:**
   - [x] Decoupled `Controller` (`src/controller.rs`) with automatic CPU fallback when OpenVINO runtime is absent, injectable `OutputSink` trait, cold GPU `--precompile` isolation (`Stdio::null()` stdout), `deliver_transcript`, and `deliver_stream_pcm` (single session clipboard save/restore).

**Verified Phase 2 Exit Criteria (`2026-12-30`):**
- Combined offline regression suite (`cargo test`): **36/36 passed** — 19 original Phase 1 + 8 extended Phase 1 (`regression_phase1_extended`) + 9 Phase 2 (`regression_phase2_ui_and_controller`), zero warnings in `arc-voice`.
- Combined hardware & live KDE Plasma 6 Wayland suite (`hw_regression`, `env -u LD_LIBRARY_PATH`): **11/11 passed** — all 7 Phase 1 tests + CLI multi-engine/mics smoke (real PipeWire names) + `wl-copy` non-hang check (`0.005s`) + 3-engine `Controller` E2E with dictionary (`TinyASR` → `GigaAM-v3` → `Whisper Turbo`) + live `--smoke-gui` verifying `layer_shell=true`, automatic CPU fallback (`fallback=true:model=tinyasr:en-ru-uk:state=ready:tinyasr:en-ru-uk:CPU`), GPU GigaAM (`fallback=false:model=gigaam-v3:state=ready:gigaam-v3:Intel GPU`), and IPC `--status`/`--quit`.
- `--no-default-features` (no `layer-shell` / GNOME) check passed with zero warnings in `arc-voice`.
- Release binary size: **`17 MiB` unstripped / `13 MiB` stripped** (`libgtk4-layer-shell.so.0` first in `NEEDED`).
- **Owner-verified live polish (`2026-12-30`):**
  - [x] Fixed critical `wl-copy` hang (`Stdio::null()` stderr + `child.wait()`) preventing frozen `"Transcribing…"` state.
  - [x] Fixed live Wayland auto-paste (`Ctrl+V` verified working by owner on KDE Plasma 6 Wayland): eager `/dev/uinput` initialization at startup (`80 ms` settle after `UI_DEV_CREATE`), `70 ms` post-`wl-copy` settle delay before pasting, `300 ms` delay before clipboard restore, and paste status logging.
  - [x] Fixed PipeWire human-readable microphone descriptions using `pactl` `properties` (`device.description`, `alsa.card_name` + `node.nick`, `device.product.name`, etc.).
  - [x] Expanded HUD anchor to 9 screen positions (`Bottom`, `BottomLeft`, `BottomRight`, `Top`, `TopLeft`, `TopRight`, `Left`, `Right`, `Center`).
  - [x] Added GUI-selectable **Models storage folder** (`custom_models_dir`) with free disk space readout; hid Download buttons on already-installed runtime/models (`Active` / `Use` + Repair/Delete icons).
  - [x] Added `SignalListItemFactory` hover tooltips & wider labels on all `adw::ComboRow`s; main model selector shows only installed models; hero spinner during VRAM load/transcribe; grey literal/regex placeholder examples in Dictionary Editor; clearer EN/RU wording (`Скачать` vs `Загрузка в память…`, Phase 3 notes on GPU live mode); UI language switch applies immediately to tray/HUD/dialogs with restart toast for the main window.

---

## Phase 3 — Live Streaming Mode & Mode-Aware Idle VRAM Unload (`DONE` — 2026-12-30)
**Goal:** Polish real-time dictation and zero-waste VRAM lifecycle.

1. **Real-Time Streaming Mode:**
   - [x] Shared VAD + sliding-window LocalAgreement streaming engine (`src/asr/live_window.rs`, `SileroVad::chunk_probability`, pre-roll buffer, silence suppression, punctuation/case-normalized alignment, hard max-window reset).
   - [x] Native live streaming for `TinyASR` (`src/asr/tinyasr_backend.rs`) with `tinylid` auto-language detection for `LanguageChoice::Auto` and `Event::Replace` deduplication (prevents duplicate live pastes when `tinypar` is loaded).
   - [x] Opt-in experimental live streaming for `Whisper Large-v3 Turbo` (`src/asr/whisper_backend.rs`) and `GigaAM-v3 E2E` (`src/asr/gigaam_backend.rs`); `Whisper Large-v3` (non-turbo) explicitly enforced as Batch-only.
   - [x] Dedicated `"arcvoice-live-stream"` worker thread in `Controller` (`src/controller.rs`): single clipboard save on session start, HUD `Partial` updates immediately during speech (`HudOverlay::update_partial`), smart inter-chunk spacing (`format_live_chunk`) + commit-chunk paste while speech is ongoing, clean mid-speech cancel (skips `finish()` flush), single clipboard restore on stop/cancel when chunks were pasted.
   - [x] CLI `--transcribe <model> <file> --live` streaming mode (`src/main.rs`) and updated EN/RU UI strings (`src/ui/i18n.rs`, `src/ui/app.rs`).
2. **Mode-Aware Idle GPU VRAM Unload & Parallel Load-on-Record:**
   - [x] `EngineState::Standby` + configurable `N`-minute idle timeout active **only** in GPU Batch mode (exempt in Real-Time mode, CPU `TinyASR`, and when `idle_unload_minutes = 0`).
   - [x] Switching Batch → Real-Time while in `Standby` immediately warm-reloads the GPU model into VRAM.
   - [x] Parallel `PipeWire` capture (`AudioCaptureHandle` / `CaptureFactory`) + background OpenVINO warm-load from cache on hotkey trigger after idle unload (and parallel warm-load during `ffmpeg` file decode).

**Verified Phase 3 Exit Criteria (`2026-12-30`):**
- Combined offline suite (`cargo test`): **48/48 passed** (27 Phase 1 + 9 Phase 2 + 8 Phase 3 `regression_phase3_streaming_and_vram` + 4 whole-app `integration_full_app`), zero warnings in `arc-voice`.
- Combined hardware & live KDE Plasma 6 Wayland suite (`hw_regression`, `env -u LD_LIBRARY_PATH`): **16/16 passed** (all 11 Phase 1/2 + 5 new Phase 3 tests):
  - `TinyASR` live `auto` (`tinylid` + `tinypar`): RU `commits=2 partials=30`, EN `commits=3 partials=23`, zero `Event::Replace` duplication.
  - `GigaAM-v3` live (Arc B580 + Silero VAD): zero silence hallucinations, 2 utterances across 1 s pause (`commits=15 partials=22`, zero duplicates).
  - `Whisper Large-v3 Turbo` live (Arc B580 + Silero VAD): zero silence hallucinations, RU `commits=9 partials=11`, EN `commits=7 partials=10`, zero duplicates.
  - `Controller` GPU E2E: `Standby` unload → parallel load-on-record (**`45.475 µs`** capture start latency, exact Pushkin match) → Batch→RealTime stays resident → live GPU streaming (`partials=16`, `saves=1`, `restores=1`, `chunks=11`, exact clean text).
  - CLI `--live` passed for `tinyasr:en-ru-uk`, `gigaam-v3`, and `whisper-turbo` with `LD_LIBRARY_PATH` unset.
- **Verified post-feedback polish (`2026-12-30`):**
  - [x] Isolated `--gpu-worker` subprocess ([src/asr/gpu_worker.rs](file:///home/fqu/ai/gemini/ArcVoice%20v3.1.0/src/asr/gpu_worker.rs)) reclaiming **100% VRAM (`0.0 MiB`)** on drop (`Whisper Turbo` `1786.8 MiB → 0.0 MiB`, `GigaAM-v3` `652.8 MiB → 0.0 MiB`).
  - [x] `1.5 s` UI model-switch debounce + `12 s` delayed GPU unload on GPU→`TinyASR` switch (instant reuse within grace; immediate drop when switching to a different GPU model).
  - [x] Optional `keep_tinyasr_preloaded` hot-standby CPU fallback (`~75–130 MiB` peak RSS) with instant failover on GPU load/batch error.
  - [x] Fixed `GigaAM-v3` live repetition bug (`align_uncommitted_start` monotonic guard + `min_commit_words: 3`) + `"Don't show again"` warning dialog.
  - [x] Full searchable multilingual language picker (`src/languages.rs`: all **100** official Whisper Large-v3/Turbo languages — 99 + `yue` — in native script with cross-language EN/RU/native/code/alias search, `GigaAM-v3` locked to Russian, `TinyASR` filtered to pack languages).
  - [x] Redirect + Settings highlight when selecting Real-Time before enabling experimental toggle; `Whisper Large-v3` (non-turbo) Batch-only without toggle (deferred to [docs/v4.1_features.md](v4.1_features.md)); VAD auto-stop pause converted to **seconds (`1.0–30.0 s`, step `0.5 s`, default `6.0 s`, recommended `5–7 s`)** and disabled in Real-Time mode with `"Don't show again"` notice.
  - [x] Updated regression counts: **52/52 offline passed**, **17/17 hardware & live Wayland passed** (`hw_phase3_gpu_worker_releases_100_percent_vram` verified `0.0 MiB` delta on both `Whisper Turbo` and `GigaAM-v3`), zero warnings in `arc-voice`.
- **Note (manual owner check pending):** interactive live dictation directly inside browser, editor, and terminal windows with a physical microphone.

---

## Phase 4 — Cross-Distro Podman Packaging & Release Prep (`DONE` — 2026-12-30)
**Goal:** Reproducible ~10–15 MiB packages for all target distros + trimmed OpenVINO runtime release asset.

1. [x] Built trimmed OpenVINO GenAI `2026.5.1.0` runtime with `patchelf --set-rpath '$ORIGIN'` + all 14 Intel licensing/third-party notices + `SHA256SUMS` (`packaging/trim_openvino.sh`):
   - `openvino-genai-2026.5.1.0-linux-x86_64-trimmed.tar.zst` (`33.4 MiB`) and `.tar.gz` (`46 MiB`), verified live on Intel Arc B580 without `LD_LIBRARY_PATH`.
2. [x] Headless Podman build pipelines (`packaging/build_all.sh`, `packaging/Containerfile.{ubuntu24,debian13,fedora}`, RAM-capped `--memory=4500m`, `CARGO_BUILD_JOBS=2`, Snapper-safe Podman storage under `/home/fqu/.cache/arcvoice-v4-spike/podman-storage`):
   - `brt-arcvoice_4.0.0_ubuntu24.04_amd64.deb` (`3.6 MiB`; builds pinned MIT `gtk4-layer-shell v1.0.4` privately since Ubuntu 24.04 apt lacks it)
   - `brt-arcvoice_4.0.0_debian13_amd64.deb` (`3.6 MiB`; native Debian 13/14 `libgtk4-layer-shell0`)
   - `brt-arcvoice-4.0.0-1.fc42.x86_64.rpm` (`3.9 MiB`; passed `check-buildroot`, `check-rpaths`, `check-files`)
   - `packaging/PKGBUILD` (Arch Linux / AUR-ready, `bash -n` validated)
   - `BRT-ArcVoice-4.0.0-x86_64.AppImage` (`27 MiB`, Ubuntu 24.04 `glibc 2.39` base, bundled GTK4/libadwaita/gtk4-layer-shell + compiled GSettings, host glibc/Mesa/DRI/Wayland/OpenCL preserved) + `brt-arcvoice-4.0.0-linux-x86_64.tar.gz` (`5.1 MiB`)
3. [x] Automated license & content audit (`packaging/audit_packages.py`): **all 7 packages passed** (`GPL-3.0-or-later`, `NOTICE`, `THIRD-PARTY.txt`, `tinyasr-LICENSE` Apache-2.0 present; zero bundled ASR weights, zero OpenVINO `.so` in app packages, zero `GEMINI.md`, zero `_dbm`).
4. [x] Updated `README.md` and `NOTICE` for v4, explicitly marking **Replacement Dictionary** as **Experimental**.
5. [x] Container install tests (`ubuntu:24.04`, `debian:trixie`, `fedora:42` — zero missing `.so`, `--help` OK) + live Debian 14 KDE Plasma 6 Wayland + Intel Arc B580 acceptance tests (**AppImage** `--smoke-gui` `layer_shell=true:fallback=false:model=gigaam-v3:state=ready:gigaam-v3:Intel GPU` + IPC `--status`/`--quit` + trimmed OpenVINO `whisper-turbo` & `gigaam-v3`). Ready for owner review before any `git commit` / `git push` or release tag.

---

## Post-v4 Backlog
- **NVIDIA Parakeet TDT 0.6B v3** backend + TDT decoder (using the reserved `AsrBackend` slot; verify `CC-BY-4.0` license constraints before shipping).
- Switch `third_party/tinyasr/` back to crates.io once upstream publishes `tinyasr 0.2.0` (API v10+).
- Tracked tech debt: GNOME HUD remains tray + chimes only unless Mutter adopts a layer-shell / non-focusable overlay protocol.
