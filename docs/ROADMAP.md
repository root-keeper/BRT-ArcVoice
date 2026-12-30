# BRT™ ArcVoice v4 — Implementation Roadmap

All development runs **locally on `main`** without pushing to GitHub until owner sign-off. Superseded v3 code is archived under `legacy/v3/`.

---

## Phase 0 — Technical Spike & Risk Verification (`DONE` — 2026-12-30)
- [x] Archive v3 Python/Qt/packaging into `legacy/v3/` (local commit `1acec95`), keeping Windows legacy files untouched.
- [x] Verify `dkaraush/tinyasr` (`en-ru-uk` + `silero_vad` + `tinylid` + `tinypar`) natively in Rust on CPU AVX2 (batch 28–41× RT, live 2.4× RT, 57–116 MiB RSS).
- [x] Verify `openvino-genai 0.11.2` `runtime-linking` (`dlopen`) + `WhisperPipeline` on Intel Arc B580 (cold `9.55s`, warm `0.59s`, RU `0.244s`, EN `0.155s`).
- [x] Export `ai-sage/GigaAM-v3@e2e_rnnt` to OpenVINO IR FP16 (`/home/fqu/AI-Models/speech/gigaam-v3-e2e-rnnt-ov/`, 428 MiB, `SHA256SUMS`), verify exact PyTorch match, and run from Rust `openvino 0.11.2` on Arc B580 (warm `0.34s`, encoder `9.2 ms`, total `78.5 ms` / 143× RT).
- [x] Measure OpenVINO GenAI `2026.5.1.0` trimmed runtime (`38 MiB` `.tar.zst` / `47 MiB` `.tar.gz`) and identify missing `RUNPATH=$ORIGIN` pitfall.
- [x] Complete v4 documentation suite (`AGENTS.md`, `docs/ARCHITECTURE.md`, `docs/MODEL_SOURCE.md`, `docs/ROADMAP.md`, `docs/HANDOFF.md`, `docs/v4_features.md`).

**Pending owner milestone before Phase 1 download integration:**
- Upload `/home/fqu/AI-Models/speech/gigaam-v3-e2e-rnnt-ov/` to owner's Hugging Face repo and record the URL + pinned commit SHA in `docs/MODEL_SOURCE.md`.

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

## Phase 2 — GTK4 + Relm4 GUI, HUD, Tray & Shortcuts (`NEXT`)
**Goal:** Complete GNOME HIG-compliant desktop application usable daily on KDE Plasma 6, GNOME, Hyprland, and Sway.

1. **Main Window (`libadwaita 1.5+` / Relm4):**
   - Model selector (`Whisper Large-v3 Turbo (Recommended)`, `Whisper Large-v3`, `GigaAM-v3 E2E`, `TinyASR` + active language pack), language selector, paste mode, microphone selector with live refresh (↻), Batch vs. Real-Time mode toggle, VAD options, audio file Drag-and-Drop & file picker, in-memory Transcript History (last 15–20 items, 1-click copy), RU/EN localization.
2. **Dialogs:**
   - **Model Manager:** install/resume/repair/delete models, Hugging Face language search for independent TinyASR packs, OpenVINO GPU runtime download & local-folder override.
   - **Replacement Dictionary Editor:** add/edit/remove/toggle rules directly in GUI.
3. **Desktop Integration:**
   - **`ksni` system tray:** recording indicator, model switch, paste mode switch (`Ctrl+V` / `Ctrl+Shift+V` / `Copy only`), open window, quit.
   - **Floating HUD (`gtk4-layer-shell`):** non-focusable pill with timer, live RMS meter, status, and live partial text on KDE/Hyprland/Sway; clean tray+chimes fallback on GNOME.
   - **Global Shortcuts:** `ashpd` `xdg-desktop-portal` `GlobalShortcuts` + in-app KDE shortcut setup button + `arc-voice-toggle` fallback.

**Phase 2 Exit Criteria:**
- Full E2E dictation verified on KDE Plasma 6 Wayland (hotkey, HUD, tray, auto-paste + clipboard restore, cancel, history, dictionary, audio file drag-and-drop, live mic refresh).
- Clean startup and CPU fallback verified without OpenVINO installed.

---

## Phase 3 — Live Streaming Mode & Mode-Aware Idle VRAM Unload
**Goal:** Polish real-time dictation and zero-waste VRAM lifecycle.

1. **Real-Time Streaming Mode:**
   - Native streaming for `TinyASR`.
   - Opt-in experimental live streaming for `Whisper Large-v3 Turbo` and `GigaAM-v3 E2E` (VAD + sliding window / LocalAgreement).
   - Session-level clipboard save once on start, commit-chunk paste during speech, HUD `Partial` preview, single clipboard restore on stop.
2. **Mode-Aware Idle GPU VRAM Unload & Parallel Load-on-Record:**
   - Configurable `N`-minute idle timeout active **only** in Batch mode (disabled in Real-Time mode).
   - Parallel PipeWire capture + OpenVINO warm-load from cache on hotkey trigger after idle unload.

**Phase 3 Exit Criteria:**
- Live dictation verified in browser, editor, and terminal with clipboard preservation.
- Idle unload frees VRAM after `N` minutes in Batch mode, never unloads in Real-Time mode, and parallel load-on-record introduces zero perceptible recording cutoff.

---

## Phase 4 — Cross-Distro Podman Packaging & Release Prep
**Goal:** Reproducible ~10–15 MiB packages for all target distros + trimmed OpenVINO runtime release asset.

1. Build trimmed OpenVINO GenAI `2026.5.1.0` `.tar.zst` (~38 MiB) / `.tar.gz` (~47 MiB) with `patchelf --set-rpath '$ORIGIN'` and upstream Intel notices + `SHA256SUMS`.
2. Headless Podman build pipelines (no VM needed):
   - `.deb` for Debian 13/14 and Ubuntu 24.04+
   - `.rpm` for Fedora
   - Arch Linux `PKGBUILD` (AUR-ready)
   - Portable `AppImage` (Ubuntu 24.04 LTS base, `glibc 2.39`, `libadwaita 1.5`, compiled GResources/GSettings, host DRI/OpenCL preserved) + `.tar.gz` fallback
3. License & notice audit (`GPL-3.0-or-later`, `third_party/tinyasr` Apache-2.0, zero bundled model weights or OpenVINO `.so`).
4. Container & live desktop acceptance tests before owner approves any `git push` or release tag.

---

## Post-v4 Backlog
- **NVIDIA Parakeet TDT 0.6B v3** backend + TDT decoder (using the reserved `AsrBackend` slot; verify `CC-BY-4.0` license constraints before shipping).
- Switch `third_party/tinyasr/` back to crates.io once upstream publishes `tinyasr 0.2.0` (API v10+).
- Tracked tech debt: GNOME HUD remains tray + chimes only unless Mutter adopts a layer-shell / non-focusable overlay protocol.
