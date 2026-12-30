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

## Phase 1 — Rust Core Engine & Backends (`NEXT`)
**Goal:** Headless, fully tested Rust core library + CLI smoke runner covering all 3 engines, audio/VAD, Wayland I/O, and downloads.

1. **Cargo scaffold & vendoring:**
   - Initialize root `Cargo.toml` (`GPL-3.0-or-later`), vendor `third_party/tinyasr/` (~764 KB pure Rust from commit `c2e03f2`, API v10, Apache-2.0 `LICENSE`, zero `models/`).
   - Pin crates.io `openvino = "0.11.2"` and `openvino-genai = "0.11.2"` (`runtime-linking`).
2. **Core infrastructure:**
   - XDG config (`config_v4.json`), rotating logger (`arcvoice.log`), single-instance flock & Unix IPC socket (`toggle`, `start`, `stop`, `cancel`, `show`, `status`, `quit`), and early CLI dispatch before GTK.
3. **ASR backends (`AsrBackend` trait with reserved `Parakeet TDT 0.6B v3` slot):**
   - `TinyAsrBackend`: batch + native live `Session` (with monotonic `clock`/`low_cpu`) + `tinylid` auto-detect + context biasing.
   - `OpenVinoRuntime`: dynamic discovery (`$XDG_DATA_HOME/arcvoice/runtime/` or override), `dlopen` loader, and `--precompile` cold-compile isolation helper.
   - `WhisperOpenVinoBackend`: `Whisper Large-v3 Turbo` (*Recommended*) + `Whisper Large-v3`.
   - `GigaAmOpenVinoBackend`: pure-Rust 64-bin HTK log-mel extractor (numerically verified against `torchaudio`), cached greedy RNN-T loop (`encoded_len` as `i32`), pure-Rust SentencePiece `tokenizer.model` decoder, and Silero VAD >25 s segmentation.
4. **Audio, post-processing & Wayland I/O:**
   - PipeWire `pw-record` capture, live `pactl` source enumeration, chimes + mute toggle, Silero VAD silence trimming & auto-stop on pause, system `ffmpeg` file decoder.
   - User replacement dictionary engine (`dictionary.json`), trailing space option.
   - `wl-paste`/`wl-copy` clipboard save/restore + `/dev/uinput` (`Ctrl+V` / `Ctrl+Shift+V`) + `Copy only` fallback.
5. **Model & runtime store:**
   - Resumable HTTP Range downloader with SHA-256 verification, atomic rename, in-place repair, partial cleanup, OpenVINO runtime installer, and dynamic Hugging Face catalog search for all 38 independent TinyASR packs.

**Phase 1 Exit Criteria:**
- Unit tests pass offline (manifest verification, range resume/416, replacement dictionary, HTK log-mel accuracy vs reference, SentencePiece decode, VAD chunking).
- Hardware tests on Intel Arc B580 pass for GigaAM-v3 across 1 s / 5 s / 11 s / 20 s / >30 s clips and silence.
- Repeated GPU model switch stress test (`Whisper ↔ GigaAM`, 10+ warm switches + cold compile isolation) exits cleanly with zero SIGSEGV.

---

## Phase 2 — GTK4 + Relm4 GUI, HUD, Tray & Shortcuts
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
