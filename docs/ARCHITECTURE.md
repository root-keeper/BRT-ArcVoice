# BRT™ ArcVoice v4 — System Architecture

This document describes the technical architecture of **ArcVoice v4** (Linux Wayland, single Rust binary + GTK4/Relm4).

---

## 1. High-Level Design & Process Topology

ArcVoice v4 is a **single compiled Rust binary** (`arc-voice`) with zero Python/Qt runtime overhead and zero GIL contention:

- **Fast CLI/IPC early exit (before `gtk::init()`):**
  - Invoking `arc-voice --toggle`, `arc-voice --cancel`, `arc-voice --status`, or `arc-voice --show` (or via a `arc-voice-toggle` symlink) inspects `argv` before initializing GTK, sends a one-line command over `$XDG_RUNTIME_DIR/arc_voice.sock`, and exits in ~1 ms.
  - Invoking `arc-voice --precompile <model-id>` runs an isolated headless OpenVINO GPU shader compilation pass (used to isolate cold GPU shader compilation from the live GTK process).
  - Invoking `arc-voice --gpu-worker <model-id>` runs an isolated binary-framed GPU inference subprocess (stdin/stdout IPC; FD 1 is duplicated before loading OpenVINO and redirected to stderr so driver prints cannot corrupt framing). Terminating the worker guarantees **100% GPU VRAM reclamation (`0.0 MiB`)**, working around OpenVINO GenAI / Intel compute-runtime retaining ~1 GiB inside the process after `ov_genai_whisper_pipeline_free()`.
- **Main UI thread (GTK4 + Relm4 + `libadwaita 1.5+`):**
  - Renders the main window, Model Manager, Replacement Dictionary editor, Transcript History, and `gtk4-layer-shell` floating HUD.
  - Never blocks on audio capture, model downloads, OpenVINO compilation, or ASR inference.
- **Background worker threads (`std::thread` / `tokio` runtime):**
  - **IPC listener thread:** single-instance flock (`$XDG_RUNTIME_DIR/arc_voice.lock`) + Unix socket (`0o600`).
  - **Audio capture & VAD thread:** streams mono 16 kHz `f32` PCM from PipeWire (`pw-record`), computes live RMS for the HUD, runs Silero VAD for silence trimming / auto-stop / segmentation.
  - **Engine coordinator thread:** owns the active `Box<dyn AsrBackend>`, handles model loading/unloading, idle VRAM timer (Batch mode only), parallel load-while-recording, and inference execution.
  - **Download manager tasks:** resumable HTTPS transfers (HTTP Range 200/206/416 recovery), SHA-256 verification, atomic publish, and Hugging Face catalog search.
  - **System tray thread (`ksni`):** D-Bus `StatusNotifierItem` menu synced with application state.

---

## 2. Planned Repository & Crate Layout

```text
.
├── Cargo.toml                  # Workspace / main binary crate (GPL-3.0-or-later)
├── AGENTS.md                   # AI agent rules and project map
├── assets/                     # App icons (icon_ready.png, icon_rec.png)
├── docs/                       # v4 documentation suite
├── third_party/
│   └── tinyasr/                # Vendored pure-Rust tinyasr (~764 KB, API v10, Apache-2.0, NO models/)
├── src/
│   ├── main.rs                 # Early CLI/IPC dispatch (--toggle/--cancel/--precompile) -> GTK app
│   ├── config.rs               # XDG paths, settings schema, atomic JSON persistence
│   ├── ipc.rs                  # Unix socket server/client & single-instance flock
│   ├── audio/
│   │   ├── capture.rs          # PipeWire pw-record streaming & live pactl source enumeration
│   │   ├── vad.rs              # Silero VAD wrapper (silence trim, auto-stop on pause, >25s chunking)
│   │   ├── chimes.rs           # Synthesized WAV chimes via pw-play + mute toggle
│   │   └── file_decode.rs      # System ffmpeg decoder -> 16 kHz mono f32 PCM
│   ├── asr/
│   │   ├── mod.rs              # AsrBackend trait, Capabilities, TranscriptChunk, ModelKind
│   │   ├── gpu_worker.rs       # Isolated --gpu-worker subprocess proxy (100% VRAM reclamation)
│   │   ├── live_window.rs      # Shared VAD + sliding-window LocalAgreement streaming adapter
│   │   ├── tinyasr_backend.rs  # Native Rust TinyASR (batch + live Session + tinylid)
│   │   ├── openvino_rt.rs      # On-demand OpenVINO C/C++ runtime discovery, dlopen & precompile
│   │   ├── whisper_backend.rs  # openvino-genai WhisperPipeline (Large-v3 Turbo & Large-v3 + opt-in live)
│   │   └── gigaam_backend.rs   # Core openvino GigaAM-v3 e2e_rnnt (HTK log-mel + cached RNN-T + SPM + opt-in live)
│   ├── languages.rs            # 99-language Whisper native-script catalog + cross-language search
│   ├── postprocess/
│   │   └── dictionary.rs       # User replacement dictionary rules engine & JSON storage
│   ├── store/
│   │   ├── mod.rs              # Model & runtime manifest store, SHA-256 verify, atomic rename, repair
│   │   ├── downloader.rs       # Resumable HTTP Range downloader with cancellation
│   │   └── hf_catalog.rs       # Dynamic Hugging Face search/listing for TinyASR language packs
│   ├── wayland/
│   │   ├── clipboard.rs        # wl-paste / wl-copy with MIME/size-checked save & restore
│   │   ├── uinput.rs           # /dev/uinput virtual keyboard (Ctrl+V / Ctrl+Shift+V)
│   │   └── shortcuts.rs        # ashpd xdg-desktop-portal GlobalShortcuts + KDE setup helper
│   ├── ui/
│   │   ├── app.rs              # Relm4 root window (GNOME HIG / libadwaita 1.5+)
│   │   ├── hud.rs              # gtk4-layer-shell non-focusable HUD (KDE/Hyprland/Sway)
│   │   ├── tray.rs             # ksni system tray (model switch, paste mode switch, record, quit)
│   │   ├── models_dialog.rs    # Model Manager + TinyASR HF search + OpenVINO runtime installer
│   │   ├── dict_dialog.rs      # Built-in Replacement Dictionary GUI editor
│   │   └── i18n.rs             # RU / EN localization layer
│   └── logging.rs              # Size-capped rotating logger (~/.cache/arcvoice/arcvoice.log)
├── packaging/                  # Podman build scripts (.deb, .rpm, Arch PKGBUILD, AppImage, .tar.gz)
└── legacy/                     # Archived v1/v2 Windows scripts + legacy/v3/ Python/Qt app (untouched)
```

---

## 3. ASR Engine Abstraction (`AsrBackend`)

Every recognition backend implements a unified trait designed for easy future expansion (explicitly including **Parakeet TDT 0.6B v3** + its TDT decoder):

```rust
pub enum ModelKind {
    TinyAsr { pack_id: String },
    WhisperLargeV3Turbo,
    WhisperLargeV3,
    GigaAmV3E2eRnnt,
    // Reserved post-v4 extension point:
    // ParakeetTdt06bV3,
}

pub struct BackendCapabilities {
    pub device: ExecutionDevice,        // Cpu | IntelGpu
    pub supports_live_native: bool,     // true for TinyASR
    pub supports_live_experimental: bool, // true for Whisper Turbo & GigaAM-v3
    pub supports_context_biasing: bool, // true for TinyASR
    pub max_chunk_sec: Option<f32>,     // Some(25.0) for GigaAM-v3
}

pub enum StreamEvent {
    Partial(String), // Shown in HUD only (unstable)
    Commit(String),  // Finalized chunk -> post-process & insert into active window
}

pub trait AsrBackend: Send {
    fn capabilities(&self) -> BackendCapabilities;
    fn transcribe_batch(&mut self, pcm_16k: &[f32], req: &TranscribeRequest) -> Result<TranscribeResult>;
    fn start_stream(&mut self, req: &TranscribeRequest) -> Result<Box<dyn AsrStream + '_>> { /* ... */ }
}
```

### 3.1 Backend Implementation Details
1. **`TinyAsrBackend` (CPU, AVX2/SIMD, always available):**
   - Uses vendored pure-Rust `third_party/tinyasr/` (API v10, `#![deny(unsafe_code)]`, Apache-2.0).
   - Loads one language pack (e.g., `en-ru-uk.tzf`) + `silero_vad.onnx` (+ optional `tinylid.bin` for auto-detect and `tinypar.tpar`).
   - Supports **batch** (`Transcription::new`) and **native live streaming** (`Session::new` with monotonic `clock` / `low_cpu` tuning).
   - Language packs are independent (~30–38 MiB each) and downloaded individually on demand from `TelegramMessenger/TinyASR`.
2. **`WhisperOpenVinoBackend` (Intel Arc GPU via `openvino-genai 0.11.2` `runtime-linking`):**
   - Serves both **Whisper Large-v3 Turbo** (*Recommended*) and **Whisper Large-v3** (non-turbo).
   - Uses `WhisperPipeline::with_properties(path, "GPU", &[("CACHE_DIR", cache_dir)])`.
   - Batch mode for both; **opt-in experimental live mode** for Whisper Large-v3 Turbo using VAD + sliding-window LocalAgreement (commits only text prefix confirmed across consecutive passes).
3. **`GigaAmOpenVinoBackend` (Intel Arc GPU via core `openvino 0.11.2` `runtime-linking`, CPU optional):**
   - Loads `v3_e2e_rnnt_{encoder,decoder,joint}.{xml,bin}` (FP16 IR) via `openvino::Core::compile_model` with `RwPropertyKey::CacheDir`.
   - Pure-Rust frontend:
     - 64-bin HTK log-mel spectrogram (`sr=16000`, `n_fft=320`, `win_length=320`, `hop_length=160`, `center=false`, `ln(clamp(1e-9, 1e9))`), stored C-contiguous `[1, 64, T]` `f32`.
     - Cached greedy RNN-T decoding loop (`encoded_len` read as **`i32`**, `blank_id = 1024`, `max_symbols_per_step = 10`, skipping redundant decoder calls on `blank`).
     - Lightweight protobuf reader for `tokenizer.model` (1024 SentencePiece tokens, `▁` → space; zero C++ `libsentencepiece` dependency).
   - **Long audio (>25 s):** split at pauses via Silero VAD and join decoded segments.
   - **Opt-in experimental live mode:** VAD-bounded sliding window re-decoding the open utterance every ~0.5–1.0 s (viable because full inference on Intel Arc B580 takes ~78 ms), showing `Partial` in HUD and emitting `Commit` on pauses / LocalAgreement stability.

---

## 4. On-Demand OpenVINO Runtime Loading (`runtime-linking`)

Application packages never bundle OpenVINO `.so` binaries:
1. Default runtime install path: `$XDG_DATA_HOME/arcvoice/runtime/openvino-<ver>/` (overridable via config or `ARCVOICE_RUNTIME_DIR` — e.g., `/home/fqu/.cache/...` on Snapper systems).
2. The curated runtime archive (~38 MiB `.tar.zst` / ~47 MiB `.tar.gz`, SHA-256 verified) contains Core + GenAI C API + CPU/GPU plugins + Tokenizers + GGUF + TBB + `cache.json` + Intel Apache-2.0 `LICENSE` and `*-third-party-programs.txt` notices, with `RUNPATH=$ORIGIN` patched via `patchelf` on all `.so` files.
3. Because `openvino` and `openvino-genai` compile with `features = ["runtime-linking"]`, ArcVoice starts cleanly even when OpenVINO is absent, automatically falling back to `TinyASR` on CPU.
4. **Cold GPU shader compilation mitigation:** Phase 0 observed a single transient SIGSEGV when transitioning from cold `WhisperPipeline` shader compilation directly to `GigaAM` (`ov::Core`) in the same process, while warm switches succeeded (`EXIT_ALL=0`). To eliminate risk:
   - Run first-time cold GPU compilation (when a model's `CACHE_DIR` is empty) either via a short-lived `arc-voice --precompile <model-id>` subprocess or disallow switching away during cold compile, and stress-test repeated warm GPU switches in Phase 1.

---

## 5. Audio, Modes, VRAM Lifecycle & Wayland Output

### 5.1 Batch vs. Real-Time Dataflow
- **Batch Mode (all models):**
  1. Shortcut triggers `pw-record` capture immediately.
  2. If the selected GPU model was unloaded due to idle timeout, model warm-load (`0.34–0.59 s` from cache) starts **in parallel** on the engine thread while the user speaks.
  3. On stop (manual shortcut or optional Silero VAD auto-stop on pause): optional VAD silence trimming → `transcribe_batch` → Replacement Dictionary → optional trailing space → clipboard save → `wl-copy` + `/dev/uinput` paste → clipboard restore after ~250 ms → append to in-memory history.
  4. On `cancel`: kill `pw-record`, discard PCM buffer, no inference, clipboard untouched.
- **Model-switch debounce & delayed GPU unload:**
  - UI model selection applies a **`1.5 s` debounce** so rapid dropdown browsing does not trigger thrashing loads.
  - Switching from a GPU model to CPU `TinyASR` retains the retired `--gpu-worker` for a **`12 s` grace period** (instant `0 ms` reuse if switched back; otherwise the child exits and VRAM drops to `0.0 MiB`).
  - Switching directly to a *different* GPU model terminates the previous `--gpu-worker` **immediately** before spawning the next one so two GPU workers never coexist in VRAM.
- **Optional hot-standby CPU fallback (`keep_tinyasr_preloaded`):**
  - Off by default; when enabled, keeps `TinyASR` preloaded in RAM (**~75–130 MiB peak RSS** measured on `en-ru-uk`) alongside the active GPU model so GPU load or inference failures fall back instantaneously to CPU with a UI banner notice.
- **Real-Time Mode (`TinyASR` native; `Whisper Turbo` & `GigaAM-v3` opt-in experimental):**
  1. Idle VRAM auto-unload and Silero VAD auto-stop on pause are **disabled** while Real-Time mode is active (continuous dictation; always-on listening refinements tracked in [docs/v4.1_features.md](v4.1_features.md)).
  2. At session start, save the user's current clipboard once (if text & within size limit).
  3. Feed 100 ms PCM chunks to the active stream:
     - `StreamEvent::Partial(text)` updates the floating HUD only.
     - `StreamEvent::Commit(text)` runs Replacement Dictionary + spacing and inserts via `wl-copy` + `/dev/uinput` (`Ctrl+V` or `Ctrl+Shift+V`).
  4. At session end (`finish`), flush final commit, restore the saved clipboard once, and append the complete utterance to in-memory history.
- **Audio File Transcription (Drag-and-Drop / File Picker):**
  - Shell out to system `ffmpeg -v error -i <path> -vn -ac 1 -ar 16000 -f f32le pipe:1`, run active backend in batch mode (with Silero VAD chunking for GigaAM >25 s), display & copy result.

### 5.2 Wayland Desktop Integration
- **HUD (`gtk4-layer-shell`):** checked at runtime via `gtk4_layer_shell::is_supported()`.
  - Supported (KDE Plasma 6, Hyprland, Sway): non-focusable pill anchored to any of 9 configurable `HudPosition` slots (`bottom`, `bottom_left`, `bottom_right`, `top`, `top_left`, `top_right`, `left`, `right`, `center`) showing timer, live RMS meter, status, and live `Partial` text.
  - Unsupported (GNOME Mutter): intentional fallback to **system tray icon state (`ksni`) + chimes only** (zero focus stealing, zero notification spam).
- **Global Shortcuts:**
  - Primary: `xdg-desktop-portal` `GlobalShortcuts` via `ashpd` (native dialog on KDE Plasma 6, GNOME 48+, Hyprland).
  - Fallback: in-app KDE shortcut setup button + `arc-voice-toggle` CLI command for Sway and older DEs (e.g., Ubuntu 24.04 / GNOME 46).
- **Clipboard Save/Restore:** `wl-paste --list-types` + `wl-paste --type text/plain;charset=utf-8` (skip restoring oversized/binary blobs > 1 MiB to avoid lag), `wl-copy`, and `/dev/uinput` paste with graceful `Copy only` fallback when `/dev/uinput` is unavailable.

---

## 6. XDG Paths & Logging

| Path (respecting `XDG_*` env vars) | Purpose |
| --- | --- |
| `~/.config/arcvoice/config_v4.json` | App settings, selected model, mode, idle timeout (`N` min), paste mode, microphone, experimental live toggles |
| `~/.config/arcvoice/dictionary.json` | User replacement dictionary rules (managed via GUI editor) |
| `~/.local/share/arcvoice/models/` | Managed SHA-256-verified models & `.partial` transfers (overridable via `ARCVOICE_MODELS_DIR` or GUI `custom_models_dir` in `config_v4.json`) |
| `~/.local/share/arcvoice/runtime/` | Managed OpenVINO C/C++ runtime (overridable via `ARCVOICE_RUNTIME_DIR` / local folder) |
| `~/.cache/arcvoice/ov_cache/{whisper-turbo,whisper-v3,gigaam-v3}/` | Separate per-model OpenVINO compiled GPU shader caches |
| `~/.cache/arcvoice/arcvoice.log` (+ `.1`, `.2`) | Size-capped rotating log (e.g., 2 MiB max × 2 backups) |
| `$XDG_RUNTIME_DIR/arc_voice.{sock,lock}` | Single-user IPC socket (`0o600`) and single-instance lock |
