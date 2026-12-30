# BRT™ ArcVoice v4 — Feature Roadmap, Architecture & Handoff Specification

This document is the canonical feature specification for **ArcVoice v4** on Linux (Wayland). Related documents:
- [AGENTS.md](../AGENTS.md) — AI agent rules and constraints
- [docs/ARCHITECTURE.md](ARCHITECTURE.md) — Rust + GTK4/Relm4 system design & dataflows
- [docs/MODEL_SOURCE.md](MODEL_SOURCE.md) — Hugging Face links, pinned revisions, SHA-256 checksums, and OpenVINO runtime provenance
- [docs/ROADMAP.md](ROADMAP.md) — Phased implementation plan & exit criteria
- [docs/HANDOFF.md](HANDOFF.md) — Session handoff state, local paths, and next steps

---

## 1. Development Workflow, Migration & Platform Policy

### 1.1 Local Branching & Repository Hygiene (Owner Policy)
- Work on v4 **locally on the current Git branch without pushing to GitHub** until explicitly approved by the project owner.
- **Do not discard existing v3 code blindly:** when migrating to the new v4 architecture, move superseded v3 code that does not fit the new architecture into `legacy/`, and write all new v4 code outside `legacy/`.
- **Linux-only (final):** Windows support is completely and permanently dropped. Existing historical/experimental Windows files remain untouched in `legacy/` as-is; no Windows parity, fixes, or builds will be developed.

### 1.2 Multi-Distribution & Multi-Compositor Linux Target
- Remove hard-coded KDE Plasma and distro-specific assumptions from the core runtime.
- **Confirmed minimum distribution baseline:**
  - **Ubuntu 24.04 LTS+** (`glibc 2.39`, `GTK 4.14`, `libadwaita 1.5`)
  - **Debian 13 (Trixie)+** (including Debian 14 Forky)
  - **Fedora** (current supported releases)
  - **Arch Linux** (`PKGBUILD` / AUR)
- Target major Wayland compositors (**KDE Plasma 6, GNOME, Hyprland, Sway**).
- **Global shortcuts (native cross-DE approach):**
  - Integrate **`xdg-desktop-portal` (`GlobalShortcuts`)** (via Rust `ashpd`) as the primary native cross-DE shortcut mechanism (supported by KDE Plasma 6, GNOME 48+, Hyprland).
  - Keep an **in-app KDE shortcut setup button** (`Ctrl+Alt+S`) and the lightweight `arc-voice-toggle` IPC helper as fallbacks for Sway or older desktop environments (such as Ubuntu 24.04 / GNOME 46).
- **Target packaging formats (all built in headless Podman containers; no VM needed):**
  - Native **`.deb`** (Debian 13/14 & Ubuntu 24.04+)
  - Native **`.rpm`** (Fedora)
  - **Arch Linux** (`PKGBUILD` / AUR)
  - Portable **`AppImage`** built on **Ubuntu 24.04 LTS** base (`glibc 2.39`, `libadwaita 1.5`), with **`.tar.gz`** kept as a fallback/companion archive if needed.
- **OpenVINO Runtime delivery (Confirmed — Option 3: On-demand download from inside the app):**
  - Application packages (`.deb`, `.rpm`, Arch, `AppImage`, `.tar.gz`) remain lightweight (~10–15 MB) and do **not** bundle OpenVINO `.so` binaries; `Telegram TinyASR` (CPU) works out of the box immediately after install.
  - When a user enables Intel Arc GPU models (`Whisper` / `GigaAM`), ArcVoice downloads a pinned, **SHA-256-verified** OpenVINO + OpenVINO GenAI C/C++ runtime archive (from Intel's official archive and/or a dedicated GitHub Release asset that preserves upstream `LICENSE` and `*-third-party-programs.txt` notices) into `~/.local/share/arcvoice/runtime/openvino-<ver>/`, and loads it dynamically via `runtime-linking` (`dlopen`).
  - Include a "Select local OpenVINO folder" option for fully offline installations.

### 1.3 Core Architecture & GUI Stack (Confirmed)
- **Single Rust binary topology:** one compiled Rust binary runs the GTK4 UI thread alongside fully decoupled background Rust threads (no GIL) for PipeWire capture, VAD, model download/verification, idle VRAM unload, and parallel load-while-recording. The same binary can also serve the lightweight `--toggle` / `--cancel` IPC trigger before initializing GTK (preserving instant `arc-voice-toggle` hotkey latency).
- **Confirmed GUI stack:** **Rust + GTK4 + Relm4** (`libadwaita`, `ksni` for D-Bus `StatusNotifierItem` system tray, `gtk4-layer-shell` for Wayland HUD, `ashpd` for `xdg-desktop-portal` `GlobalShortcuts`).
- **Extensible ASR backend trait:** define a clean `AsrBackend` / `ModelKind` abstraction from day one so adding future architectures — specifically **Parakeet TDT 0.6B v3** together with its TDT decoder — slots cleanly into the engine without refactoring the UI or pipeline orchestration.
- **Design guidance note:** Follow **GNOME Human Interface Guidelines (HIG)** for GTK4/`libadwaita`. Do not apply web-only skills (such as `gemini-frontend-design`) to native GTK4 desktop UI.
- **Build environment:** Use **Podman** headless containers (no dedicated VM required) for cross-distro package builds (`.deb`, `.rpm`, Arch `PKGBUILD`, and portable `AppImage` with `.tar.gz` fallback).

---

## 2. Transcription Modes

### 2.1 Dual-Mode Switcher: Batch vs. Real-Time
Provide an explicit mode switch between:
1. **End-of-Recording (Batch) Mode:** Push-to-talk capture followed by full-utterance recognition on stop. Supported by all models.
2. **Real-Time (Live Streaming) Mode:** Streams recognized text into the focused input field as the user speaks.
   - **Confirmed Wayland insertion strategy:** display unstable partial hypotheses (`partial`) in the floating HUD, and commit finalized chunks (`commit`) into the target window via `wl-copy` + `/dev/uinput` paste (`Ctrl+V` / `Ctrl+Shift+V`), saving the user's original clipboard once at session start and restoring it once at session end. No custom IME and no fragile `Backspace`-based rewriting.
   - **Per-model live support (confirmed):**
     - **Telegram TinyASR:** primary, first-class real-time streaming model (native `tinyasr_session_push` streaming + `beam=4` second pass). Always available as CPU fallback **and** explicitly selectable as a primary model in the model selector dropdown.
     - **Whisper Large-v3 Turbo:** opt-in **experimental** real-time mode (enabled via an experimental toggle; sliding-window / LocalAgreement over VAD).
     - **GigaAM-v3 E2E (`e2e_rnnt`):** opt-in **experimental** real-time mode (enabled via an experimental toggle; VAD-bounded sliding window — ~78 ms full inference on Intel Arc B580 easily sustains real-time updates).
     - **Whisper Large-v3 (non-turbo):** **Batch mode only** in v4.0 (no Real-Time toggle in Settings; 32-layer live streaming optimization planned later — see [docs/v4.1_features.md](v4.1_features.md)).

---

## 3. Model Lineup, Provenance & Rust/OpenVINO Compatibility Audit

### 3.1 Confirmed v4 Models
| Model | Target Device | Live Mode | UI Label / Role | Source & Provenance Strategy |
| --- | --- | --- | --- | --- |
| **Whisper Large-v3 Turbo** | Intel Arc GPU (OpenVINO) | Experimental (opt-in) | **Recommended** primary GPU model | Official Intel OpenVINO repo (`OpenVINO/whisper-large-v3-turbo-fp16-ov`, MIT) |
| **Whisper Large-v3** (non-turbo) | Intel Arc GPU (OpenVINO) | No (Batch only) | Optional higher-accuracy / slower GPU alternative | Official Intel OpenVINO repo (`OpenVINO/whisper-large-v3-fp16-ov`, Apache-2.0) |
| **GigaAM v3 E2E (`e2e_rnnt`)** | Intel Arc GPU (OpenVINO IR) / CPU | Experimental (opt-in) | High-accuracy Russian ASR (with punctuation & capitalization) | **Own verified OpenVINO IR export** published at [`FqU/GigaAM-v3-E2E-RNNT-OpenVINO-FP16`](https://huggingface.co/FqU/GigaAM-v3-E2E-RNNT-OpenVINO-FP16) (pinned commit `6391ced2edf81573ea7c79c30769865632e35f37`, `SHA256SUMS`, derived from `ai-sage/GigaAM-v3`, MIT) — do not rely on third-party community ports |
| **Telegram TinyASR** | CPU (Rust SIMD) | Native (first-class) | Primary selectable CPU model & **CPU fallback** | Official `TelegramMessenger/TinyASR` (Apache-2.0); **not bundled**, each of the 38 language packs downloads independently on demand with HF language search |

### 3.2 Future Backlog Models (Post-v4)
- **NVIDIA Parakeet TDT 0.6B v3:** strong multilingual (25 European languages + RU/EN) FastConformer-TDT model. Native Rust crate `parakeet-rs` exists (via ONNX Runtime `ort` or `burn`), and OpenVINO IR execution via core `openvino` crate + a custom Rust TDT decoder (~200–300 LOC) is also feasible. **Architecture requirement:** leave explicit room in the v4 `AsrBackend` trait and model catalog schema so Parakeet + its TDT decoder can be integrated cleanly later without architectural churn.

### 3.3 Dynamic Language Selection & Hugging Face Search for TinyASR
- Do **not** pre-bundle TinyASR weights in application packages.
- Add **on-demand Hugging Face catalog/search** in the Model Manager so users can browse, search, and download any of the 38 TinyASR language packs (covering 75 languages, e.g., `en-ru-uk`, French, German, Spanish, etc.) directly from `TelegramMessenger/TinyASR`, with checksum verification and resumable downloads.
- Preserve existing UI localization (Russian and English, extensible to additional locales).

### 3.4 Rust Bindings & OpenVINO Compatibility Audit (Verified 2026-12-30)
Checked directly against `intel/openvino-rs` (`v0.11.2`), `openvinotoolkit/openvino.genai` (`src/c/include/openvino/genai/c/`), and Hugging Face repositories:

| Model | Rust / OpenVINO Readiness | Verified Findings |
| --- | --- | --- |
| **Telegram TinyASR** | **Native Rust (vendored `third_party/tinyasr/`)** | Vendor pure-Rust `src/` + `Cargo.toml` + `LICENSE` (~764 KB, commit `c2e03f2`, API v10, `Apache-2.0`, excluding the 1.3 GB `models/` directory) until upstream publishes `0.2.0` (v10+) on crates.io. Zero FFI, zero OpenVINO dependency. |
| **Whisper Large-v3 Turbo & Large-v3** | **Supported in Rust (`openvino-genai` crate)** | `intel/openvino-rs` `0.11.2` provides `WhisperPipeline::with_properties` (supports `CACHE_DIR`), `WhisperGenerationConfig`, `WhisperDecodedResults`, `PerfMetrics`, and `runtime-linking` (`dlopen` of `libopenvino_genai_c.so`). Official Intel `OpenVINO/whisper-large-v3-turbo-fp16-ov` and `OpenVINO/whisper-large-v3-fp16-ov` both use the exact same pipeline. **Packaging note:** the Python wheel does not ship `libopenvino_genai_c.so`; use Intel's official OpenVINO GenAI C/C++ runtime archive. |
| **GigaAM v3 E2E (`e2e_rnnt`)** | **Supported in Rust (core `openvino` crate)** | Does **not** require `openvino-genai` — loads standard OpenVINO IR (`.xml`/`.bin`) via `openvino::Core::compile_model` on Intel Arc GPU or CPU. Architecture: `encoder` (~425 MB FP16) + `decoder` (~2 MB) + `joint` (~1.3 MB) + `tokenizer.model` (SentencePiece, 1024 tokens, 250 KB), `MIT` license. Requires ~150–250 LOC pure-Rust frontend: 64-bin HTK log-mel (`sample_rate=16000`, `n_fft=320`, `win_length=320`, `hop_length=160`, `center=false`), RNN-T greedy decode loop, and SentencePiece decoding. |
| **Qwen3-ASR 1.7B & 0.6B** | **Not supported in `openvino-rs` (removed from v4)** | Upstream `openvinotoolkit/openvino.genai` does not expose `ASRPipeline` in its C API (`src/c/include/openvino/genai/c/` only has `llm_pipeline.h`, `vlm_pipeline.h`, `whisper_pipeline.h`, `text2speech_pipeline.h`). **Owner decision:** remove Qwen3-ASR (`1.7B` and `0.6B`) from v4 entirely due to inferior accuracy-to-size ratio compared to Whisper Large-v3 Turbo and lack of native Rust C-API support (both C++ shim and Python worker options rejected). |
| **Parakeet TDT 0.6B v3** | **Feasible (post-v4 backlog)** | Native Rust crate `parakeet-rs` exists (ONNX `ort` / `burn`), and OpenVINO IR graphs can also run through core `openvino` crate with a custom Rust TDT decoder. |

---

## 4. Dictation UX & Productivity Features

### 4.1 Multi-Distro Floating HUD Indicator
- Non-focus-stealing compact floating HUD showing recording state, elapsed time, live microphone level (RMS), recognition progress, and live partial text in real-time mode.
- **KDE Plasma 6 / Hyprland / Sway:** full `gtk4-layer-shell` overlay (anchored without stealing keyboard focus or appearing in Alt+Tab) with **9 selectable screen positions** (`Bottom Center`, `Bottom Left`, `Bottom Right`, `Top Center`, `Top Left`, `Top Right`, `Middle Left`, `Middle Right`, `Center`).
- **GNOME fallback (confirmed as intentional tech debt):** because GNOME Mutter does not support `wlr-layer-shell` and per-recording desktop notifications are intrusive, GNOME falls back cleanly to **tray icon state (`ksni`) + audio chimes only** (zero focus stealing, zero notification spam).

### 4.2 Clipboard, Paste & Tray Controls
- **Clipboard preservation:** save the user's existing clipboard content before auto-paste and restore it automatically afterward (with size/MIME safety checks).
- **Paste mode in system tray:** expose `Ctrl+V`, `Ctrl+Shift+V`, and `Copy only` switching directly in the tray context menu (matching the main window).
- **Trailing space option:** optional toggle to append a trailing space after each recognized utterance for smoother sequential dictation.

### 4.3 Recording Control & History
- **Quick recording cancellation:** IPC `cancel` command and UI/hotkey action to abort an active recording cleanly without running inference or modifying the clipboard.
- **Recent transcript history:** in-memory list of recent transcriptions (e.g., last 15–20 items) with one-click copy, without persisting transcripts to disk by default.

### 4.4 Audio, VAD & File Transcription
- **Live microphone list refresh:** refresh PipeWire audio input sources dynamically without restarting ArcVoice (essential for Bluetooth headsets and hot-plugged USB microphones).
- **Audio feedback cues:** clean chimes without a volume slider (optional mute/unmute toggle).
- **VAD silence trimming:** trim leading/trailing silence and dead air via VAD before inference to reduce latency and suppress hallucinations.
- **Auto-stop on pause (VAD):** optional hands-free mode in **Batch mode** (configurable in **seconds: `1.0–30.0 s`, step `0.5 s`, default `6.0 s`**, recommended `5–7 s`). Automatically disabled during Real-Time streaming with a one-time dismissible notice dialog (`"Don't show this again"`).
- **Searchable multilingual language picker:** dynamically adapts to the active model — `GigaAM-v3` locked to Russian, `TinyASR` limited to installed pack languages, `Whisper Turbo` / `Whisper Large-v3` displaying all **99 official Whisper languages** in native script (`العربية`, `中文`, `Русский`, …) with cross-language EN/RU/native/code/alias search (`"arabic"` finds `العربية`).
- **Preloaded CPU fallback (optional):** disabled by default (`keep_tinyasr_preloaded`); when enabled, keeps `TinyASR` resident in RAM (`~75–130 MiB`) for instant CPU takeover if a GPU worker fails.
- **Audio file transcription (Drag-and-Drop):** support dragging and dropping audio files (`.wav`, `.mp3`, `.ogg`, `.m4a`, video containers, etc.) or selecting them via file picker, decoded to 16 kHz mono `f32le` via **system `ffmpeg`** (universal format support including Telegram `.ogg` Opus; stable CLI flags across older LTS versions such as Debian 12/13 and Ubuntu 24.04).

### 4.5 Built-in User Replacement Dictionary (GUI Editor — Experimental)
- **Status in v4.0:** marked as **Experimental** in README and Release Notes pending longer-term real-world testing against recurring ASR misspellings and domain vocabulary.
- Local post-processing replacement dictionary for domain terms, proper nouns, and recurring ASR corrections.
- Provide a **full built-in GUI editor** (add, edit, remove, enable/disable rules) with inline grey placeholder examples for literal and regex entries plus live preview, designed for practical, manageable user dictionaries rather than raw JSON editing.

---

## 5. Resource Management & Maintenance

### 5.1 Mode-Aware Idle GPU VRAM Unload & Parallel Load-on-Record
- **Configurable idle timeout (`N` minutes):** in **Batch (end-of-recording)** mode, automatically unload the active GPU model from VRAM after `N` minutes of inactivity.
- **Disabled in Real-Time mode:** when **Real-Time** mode is selected, keep the model resident in memory and do **not** auto-unload on idle to guarantee zero-latency live streaming.
- **Parallel load while recording:** in Batch mode, when the user triggers recording after an idle unload, start PipeWire audio capture immediately while loading the cached OpenVINO model into VRAM in parallel (decoupled from the UI).

### 5.2 Log Rotation
- Enforce log size limits and rotation for `~/.cache/arcvoice/arc_voice_linux.log` (e.g., capped size with 1–2 rotated backups).

---

## 6. Explicitly Out of Scope (Rejected / Removed)

To keep ArcVoice focused and maintainable, the following are explicitly excluded from v4:
- **Qwen3-ASR (`1.7B` and `0.6B`)**: removed from v4 (weak accuracy-to-weight ratio vs. Whisper Large-v3 Turbo; missing upstream OpenVINO GenAI C API; C++ shim and Python worker rejected).
- **Non-Intel GPU backends** (NVIDIA CUDA / AMD ROCm): excluded due to inability to test on real hardware; non-Intel systems are served via the **TinyASR CPU fallback**.
- **Automatic terminal window detection** for `Ctrl+Shift+V` switching: unnecessary complexity; manual tray/window toggle is sufficient.
- **Manual "Release VRAM now" button:** exiting (`Quit`) releases VRAM; idle auto-unload covers background savings.
- **Context hint presets:** removed alongside Qwen3-ASR.
- **Chime volume slider:** unnecessary UI clutter.
- **Bundling TinyASR model weights** inside DEB/RPM/Arch/AppImage packages: all models remain separately downloaded from Hugging Face.
- **Windows support:** permanently dropped; legacy Windows scripts stay untouched in `legacy/`.

---

## 7. Implementation Roadmap (Next Steps)

All core architectural and product decisions for ArcVoice v4 are now locked in. Recommended phased execution (locally on the current branch, without pushing to GitHub, migrating superseded v3 files into `legacy/`):

1. **Phase 0 — Technical Spike & Risk Verification (before full rewrite):**
   - Verify `dlopen` (`runtime-linking`) of Intel's OpenVINO + OpenVINO GenAI C/C++ runtime archive (`libopenvino_c.so`, `libopenvino_genai_c.so`, GPU plugin) from a user directory (`~/.local/share/arcvoice/runtime/...`) with `openvino-rs` `0.11.2` on Intel Arc B580 (check `$ORIGIN` / `RUNPATH` and `WhisperPipeline` GPU inference + `CACHE_DIR`).
   - Run a one-time export of `ai-sage/GigaAM-v3` (`e2e_rnnt`) to OpenVINO IR FP16, verify accuracy & speed on Intel Arc B580, and prepare the pinned Hugging Face repository + `SHA256SUMS`.
   - Smoke-test `dkaraush/tinyasr` (`en-ru-uk.tzf.gz` + `silero_vad.onnx` + `tinylid.bin.gz`) directly from Rust on the host CPU (AVX2) in both batch and live streaming modes.
2. **Phase 1 — Repository Migration & Rust Core Engine:**
   - Move superseded v3 Python/Qt/packaging files into `legacy/` (preserving untouched Windows legacy files).
   - Scaffold the Rust Cargo workspace/crate: `AsrBackend` trait (with explicit extension point for future `Parakeet TDT 0.6B v3` + TDT decoder), `TinyAsrBackend`, `WhisperOpenVinoBackend`, `GigaAmOpenVinoBackend`, PipeWire capture + live source refresh, Silero VAD (trimming + auto-stop), system `ffmpeg` file decoder, `wl-copy`/`wl-paste` clipboard save/restore + `/dev/uinput`, replacement dictionary engine, rotating logger, and Hugging Face / OpenVINO runtime downloader with HTTP Range resume & SHA-256 verification.
3. **Phase 2 — GTK4 + Relm4 GUI, HUD, Tray & Shortcuts:**
   - Build the GNOME HIG-aligned `libadwaita 1.5+` main window, Model Manager (with TinyASR HF language search + OpenVINO runtime installer), in-app Replacement Dictionary editor, in-memory Transcript History, Drag-and-Drop audio transcription, `ksni` system tray (with paste mode switcher), `gtk4-layer-shell` floating HUD (with GNOME tray+chimes fallback), and `ashpd` `GlobalShortcuts` + KDE setup / `arc-voice-toggle` fallback.
4. **Phase 3 — Live Streaming Mode & Idle VRAM Management:**
   - Wire Batch vs. Real-Time mode switching (`TinyASR` native live, `Whisper Large-v3 Turbo` opt-in experimental live), HUD partial preview + commit-chunk insertion, and Batch-only idle GPU VRAM unload (`N` minutes) + parallel load-while-recording.
5. **Phase 4 — Cross-Distro Podman Packaging & Verification:**
   - Set up headless Podman build pipelines for `.deb` (Debian 13/14, Ubuntu 24.04+), `.rpm` (Fedora), Arch `PKGBUILD`, and Ubuntu 24.04-based `AppImage` (+ `.tar.gz` fallback), plus license/notice audits and hardware acceptance tests.

### 7.1 Phase 0 Verification Results (2026-12-30)

Verified locally on Debian 14 x86-64, Intel Arc B580 (12 GB VRAM), Intel Core i5-10400F (AVX2), `rustc 1.99.1`, `ffmpeg 9.1`.
All model artifacts were stored under `/home/fqu/AI-Models/speech/` and all OpenVINO runtime/cache/export/Cargo artifacts under `/home/fqu/.cache/arcvoice-v4-spike/` (nothing placed under `~/.local/` or inside the repo, to avoid Btrfs/Snapper phantom snapshots).

- **Local repository archival:** v3 Python/Qt/packaging files moved to `legacy/v3/` (existing Windows files in `legacy/` untouched); committed locally on `main` (`1acec95`, no push).
- **Standalone Rust spike binary size:** **`2.4 MiB`** (`release`, combining `tinyasr` + `openvino 0.11.2` + `openvino-genai 0.11.2` with `runtime-linking`; **note:** always use crates.io `openvino`/`openvino-genai` `0.11.2`, not the `intel/openvino-rs` git repo, because Cargo otherwise clones massive upstream submodules like `oneDNN`/`level-zero`).
- **OpenVINO GenAI `2026.5.1.0` C++ runtime (`openvino_genai_ubuntu24_2026.5.1.0_x86_64.tar.gz`):**
  - Official archive: `137 MiB` download / `394 MiB` extracted.
  - **Trimmed runtime subset** (Core + GenAI C + CPU + GPU + Tokenizers + GGUF + TBB + `cache.json` + Intel licenses, dropping 149 MB NPU compiler and unused frontends): `144 MiB` uncompressed / **`47 MiB` `.tar.gz`** / **`38 MiB` `.tar.zst`**.
  - **Critical `dlopen` finding:** Intel's `.so` files ship **without `RPATH`/`RUNPATH`**. Setting `OPENVINO_INSTALL_DIR` alone fails (`libopenvino_c.so.2651: cannot open shared object file`). Passing `LD_LIBRARY_PATH` fixes it 100%; for Phase 1/4, patch `RUNPATH=$ORIGIN` via `patchelf` when creating the GitHub Release runtime archive (and/or preload dependency libraries in order via `dlopen`).
- **GigaAM-v3 `e2e_rnnt` OpenVINO IR FP16 export (`/home/fqu/AI-Models/speech/gigaam-v3-e2e-rnnt-ov/`, `428 MiB`, `SHA256SUMS`):**
  - Exported from `ai-sage/GigaAM-v3@e2e_rnnt` (`torch 2.6.0+cpu` + `openvino 2026.5.1`, `compress_to_fp16=True`). Note: `modeling_gigaam.py` triggers a static `transformers` check for optional `pyannote`; skip it during export.
  - **Exact output match with PyTorch:** `True` (character-for-character identical Russian Pushkin transcript with punctuation & capitalization).
  - **Encoder output dtype gotcha:** `encoded_len` is **`int32_t` (`i32`)**, not `i64`.
- **Measured Phase 0 Rust Benchmarks (`ru_sample.wav` 11.29 s, `en_sample.wav` 11.00 s):**

| Engine / Model | Device | Cold Load | Warm Reload | Infer Time (11 s clip) | RTF / Speed | Notes |
| --- | --- | ---: | ---: | ---: | ---: | --- |
| **Telegram TinyASR** (`en-ru-uk.tzf`, 37 MiB) | CPU (4t, AVX2) | `0.251s` | — | RU `0.401s` / EN `0.270s` | `0.0355` (28× RT) / `0.0246` (41× RT) | Batch RSS `56.9 MiB`; `tinylid` `0.035s` load, RU `0.939` (`179 ms`), EN `0.881` (`142 ms`) |
| **Telegram TinyASR** (Live, 100 ms chunks) | CPU (4t, AVX2) | — | — | RU `4.784s` | `0.4237` (2.4× RT) | `commits=2`, `partials=30`, peak RSS `116.2 MiB` |
| **Whisper Large-v3 Turbo** (`openvino-genai 0.11.2` `dlopen`) | Intel Arc B580 | `9.55s` | `0.59s` | RU `0.244s` / EN `0.155s` | `0.0216` (46× RT) / `0.0141` (71× RT) | Clean transcripts on both RU & EN |
| **GigaAM-v3 `e2e_rnnt`** (`openvino 0.11.2` `dlopen`, cached RNN-T) | Intel Arc B580 | `6.96s` (Py) / `0.37s` (cached) | `0.34s` | RU `0.0785s` (enc `9.2 ms`) | **`0.0070` (143× RT)** | Exact PyTorch match; 78 tokens decoded in pure Rust |

- **Same-process switching note:** `tinyasr` → `WhisperPipeline` → `GigaAM` (`ov::Core`) executed end-to-end in one process (`EXIT_ALL=0`). One earlier cold-compile run hit SIGSEGV right after `WhisperPipeline` cold shader compilation before `GigaAM` started; as a lightweight mitigation, Phase 1 isolates/restricts cold GPU shader compilation (e.g., via a headless `--precompile` subprocess) and stress-tests repeated warm GPU switching.



