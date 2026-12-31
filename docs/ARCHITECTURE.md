# BRT™ ArcVoice v4 — System Architecture

This document describes the ArcVoice v4 design and the 4.1 implementation checkpoint. Consult [Section H](v4.1_features.md#section-h--410-execution-record) for verified behavior, known failures and pending release gates.

---

## 1. High-Level Design & Process Topology

ArcVoice v4 is a **single compiled Rust binary** (`arc-voice`) with zero Python/Qt runtime overhead and zero GIL contention:

- **Fast CLI/IPC early exit (before `gtk::init()`):**
  - Invoking `arc-voice --toggle`, `arc-voice --cancel`, `arc-voice --status`, or `arc-voice --show` (or via a `arc-voice-toggle` symlink) inspects `argv` before initializing GTK, sends a one-line command over `$XDG_RUNTIME_DIR/arc_voice.sock`, and exits in ~1 ms.
  - Invoking `arc-voice --precompile <model-id>` runs an isolated headless OpenVINO GPU shader compilation pass (used to isolate cold GPU shader compilation from the live GTK process).
  - `arc-voice --gpu-worker <model-id>` receives binary requests through a private socket pair connected to its standard streams. The child redirects driver output away from the protocol. The parent sets read and write deadlines, reaps the child on exit and retries an interrupted Batch request once. A failed Live session stops without replaying committed text. Measure release against the worker and device baseline.
- **Main UI thread (GTK4 + Relm4 + `libadwaita 1.5+`):**
  - Renders the main window, Model Manager, Replacement Dictionary editor, Transcript History, and `gtk4-layer-shell` floating HUD.
  - Background workers handle capture, model transfers, OpenVINO compilation, ASR inference, KDE and login entry setup, source enumeration and manual clipboard copies. Short-lived helpers have deadlines and capped output.
- **Background worker threads (`std::thread` / `tokio` runtime):**
  - **IPC listener thread:** single-instance flock (`$XDG_RUNTIME_DIR/arc_voice.lock`) + Unix socket (`0o600`).
  - **Audio capture & VAD thread:** streams mono 16 kHz `f32` PCM from PipeWire (`pw-record`), computes live RMS for the HUD, runs Silero VAD for silence trimming / auto-stop / segmentation.
  - **Engine coordinator thread:** owns the active `Box<dyn AsrBackend>`, handles model loading/unloading, idle VRAM timer (Batch mode only), parallel load-while-recording, and inference execution.
  - The application owns the Model Manager and its transfer service across window closes. Workers publish progress and completion back to GTK. The store verifies GPU snapshots, shared TinyASR files and the selected pack before activation. Repairs and deletion use ownership and digest checks.
  - **System tray thread (`ksni`):** D-Bus `StatusNotifierItem` menu synced with application state.

---

## 2. Repository and crate layout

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
│   ├── controller.rs           # Engine lifecycle, model inventory and capture coordination
│   ├── controller/live_input.rs # Session checks and bounded Live input and history
│   ├── helper_process.rs       # Bounded desktop helper I/O and cleanup
│   ├── model_paths.rs          # Shared CLI/GUI import validation and discovery
│   ├── persist.rs              # Private atomic settings publication
│   ├── ipc.rs                  # Unix socket server/client & single-instance flock
│   ├── audio/
│   │   ├── capture.rs          # PipeWire pw-record streaming & live pactl source enumeration
│   │   ├── vad.rs              # Silero VAD wrapper (silence trim, auto-stop on pause, >25s chunking)
│   │   ├── chimes.rs           # Synthesized WAV chimes via pw-play + mute toggle
│   │   └── file_decode.rs      # System ffmpeg decoder -> 16 kHz mono f32 PCM
│   ├── asr/
│   │   ├── mod.rs              # AsrBackend trait, Capabilities, TranscriptChunk, ModelKind
│   │   ├── gpu_cache.rs        # Worker leases, usage reporting and idle cleanup
│   │   ├── gpu_worker.rs       # Isolated --gpu-worker subprocess proxy
│   │   ├── live_window.rs      # Shared VAD + sliding-window LocalAgreement streaming adapter
│   │   ├── tinyasr_backend.rs  # Native Rust TinyASR (batch + live Session + tinylid)
│   │   ├── openvino_rt.rs      # On-demand OpenVINO C/C++ runtime discovery, dlopen & precompile
│   │   ├── whisper_backend.rs  # openvino-genai WhisperPipeline (Large-v3 Turbo & Large-v3 + opt-in live)
│   │   └── gigaam_backend.rs   # Core openvino GigaAM-v3 e2e_rnnt (HTK log-mel + cached RNN-T + SPM + opt-in live)
│   ├── languages.rs            # 100-language Whisper native-script catalog + cross-language search
│   ├── postprocess/
│   │   └── dictionary.rs       # User replacement dictionary rules engine & JSON storage
│   ├── store/
│   │   ├── mod.rs              # Model & runtime manifest store, SHA-256 verify, atomic rename, repair
│   │   ├── archive.rs          # Bounded archive extraction and sibling staging
│   │   ├── runtime.rs          # Compact and official runtime installation
│   │   ├── snapshot.rs         # Managed GPU snapshots
│   │   ├── tiny.rs             # Transactional TinyASR packs and support files
│   │   ├── http.rs             # Proxy and CA policy, interruptible network waits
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

Every recognition backend implements a unified trait that can accommodate the Rust TDT decoder planned for [Parakeet in v4.2.0](v4.2_features.md).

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
   - Whisper and GigaAM set `CACHE_DIR` per engine and use [OpenVINO size-optimized caching](https://docs.openvino.ai/2026/openvino-workflow/running-inference/optimize-inference/optimizing-latency/model-caching-overview.html). Each engine holds a shared directory lock until its compiled objects are gone. Only an exclusive holder may prune recognized files. Model deletion skips external imports and refuses a busy cache.
   - Batch mode for both; **opt-in experimental live mode** for Whisper Large-v3 Turbo using VAD + sliding-window LocalAgreement (commits only text prefix confirmed across consecutive passes).
3. **`GigaAmOpenVinoBackend` (Intel Arc GPU via core `openvino 0.11.2` `runtime-linking`, CPU optional):**
   - Loads `v3_e2e_rnnt_{encoder,decoder,joint}.{xml,bin}` (FP16 IR) via `openvino::Core::compile_model` with `RwPropertyKey::CacheDir`.
   - Pure-Rust frontend:
     - 64-bin HTK log-mel spectrogram (`sr=16000`, `n_fft=320`, `win_length=320`, `hop_length=160`, `center=false`, `ln(clamp(1e-9, 1e9))`), stored C-contiguous `[1, 64, T]` `f32`.
     - Cached greedy RNN-T decoding loop (`encoded_len` read as **`i32`**, `blank_id = 1024`, `max_symbols_per_step = 10`, skipping redundant decoder calls on `blank`).
     - Lightweight protobuf reader for `tokenizer.model` (1024 SentencePiece tokens, `▁` → space; zero C++ `libsentencepiece` dependency).
   - **Long audio (>25 s):** split at pauses via Silero VAD and join decoded segments.
   - The pinned encoder uses two frame buckets and a valid-key mask applied in memory. See [the encoder notes](MODEL_SOURCE.md#runtime-adaptation-of-the-gigaam-encoder). Other graphs keep their original sequence lengths. Experimental Live re-decodes an open utterance and commits on pauses or stable agreement.

---

## 4. On-Demand OpenVINO Runtime Loading (`runtime-linking`)

The GUI first requests the [pinned compact runtime](MODEL_SOURCE.md#6-on-demand-openvino-genai-cc-runtime). Only specific HTTP availability errors allow a fallback to Intel. A custom model store also receives managed runtime downloads under `runtime/`. The default is `$XDG_DATA_HOME/arcvoice/runtime/` with an optional `ARCVOICE_RUNTIME_DIR` override. A valid imported runtime takes priority. A stale selection remains visible and can be reset. An explicit CLI path must work or the command fails.

- `openvino_rt.rs` accepts direct libraries, `lib/` and Intel's `runtime/lib/intel64/` with separate TBB. Search is limited to two wrapper levels and 32 candidates. Directory lists above 128 wrapper entries or 256 library entries are rejected for fallback scans. Explicit roots can be symlinks. Discovered child directories cannot be links or staging directories.
- Discovery checks local x86-64 ELF shared objects and required dependencies. Loading preloads dependencies with `RTLD_NOW | RTLD_GLOBAL` for Intel archives without RUNPATH. Explicit `openvino_sys::library::load_from` and `openvino_genai::load_from` select the C APIs without modifying process environment variables. A loaded process uses a single runtime. Use fresh workers when changing runtime.
- `store/http.rs` shares reqwest, native certificate roots and proxy handling across catalog and artifact requests. Artifact requests poll a cancellation flag while waiting for the network. The catalog caller does not expose cancellation. `downloader.rs` checks pinned file lengths, accepts exact ranges, restarts on full responses and retries once without Range on 416. Publication still requires caller digest checks. See [HTTP range semantics](https://www.rfc-editor.org/rfc/rfc9110.html#section-14.4) and [native root configuration](https://docs.rs/rustls-native-certs/latest/rustls_native_certs/).
- `store/archive.rs` extracts in private sibling staging, defers links until regular files exist and publishes by rename. The runtime installer checks available space, propagates cancellation and verifies the digest and library layout before publication. Conflicting existing data is preserved.
- The controller reconciles inventory and selected paths after install, import or reset. It activates the first usable model from NoModel and can select an installed TinyASR CPU pack if the GPU is unavailable. Separate `--precompile` and `--gpu-worker` processes isolate compilation and GPU ownership.

---

## 5. Audio, Modes, VRAM Lifecycle & Wayland Output

### 5.1 Batch vs. Real-Time Dataflow
- **Batch Mode (all models):**
  1. Shortcut triggers `pw-record` capture immediately.
  2. If the selected GPU model was unloaded due to idle timeout, model warm-load starts **in parallel** on the engine thread while the user speaks.
  3. On stop (manual shortcut or optional Silero VAD auto-stop on pause): optional VAD silence trimming → `transcribe_batch` → Replacement Dictionary → optional trailing space → clipboard save → `wl-copy` + `/dev/uinput` paste → guarded clipboard restore after 300 ms. The transcript remains in history if copying fails.
  4. On `cancel`: kill `pw-record`, discard PCM buffer, no inference, clipboard untouched.
- **Model-switch debounce & delayed GPU unload:**
  - UI model selection applies a **`1.5 s` debounce** so rapid dropdown browsing does not trigger thrashing loads.
  - Switching from a GPU model to CPU `TinyASR` retains the retired `--gpu-worker` for a **`12 s` grace period** (reuse on a quick switch back, otherwise the child exits).
  - Switching directly to a *different* GPU model terminates the previous `--gpu-worker` **immediately** before spawning the next one so two GPU workers never coexist in VRAM.
- **Optional hot-standby CPU fallback (`keep_tinyasr_preloaded`):**
  - Off by default; when enabled, keeps `TinyASR` preloaded in RAM (**~75–130 MiB peak RSS** measured on `en-ru-uk`) alongside the active GPU model for CPU fallback on supported failure paths.
- **Real-Time Mode (`TinyASR` native; `Whisper Turbo` & `GigaAM-v3` opt-in experimental):**
  1. Idle VRAM auto-unload and Silero VAD auto-stop on pause are **disabled** while Real-Time mode is active (continuous dictation; always-on listening refinements tracked in [docs/v4.1_features.md](v4.1_features.md)).
  2. Save eligible UTF-8 text just before the first actual paste. A selection change between commits refreshes that snapshot. Silence and a missing keyboard require no clipboard snapshot.
  3. Feed PCM to the active stream through a 512 KiB queue. A stalled decoder reports an overload instead of silently dropping audio. Live capture retains no full recording.
     - `StreamEvent::Partial(text)` updates the floating HUD only.
     - `StreamEvent::Commit(text)` runs Replacement Dictionary + spacing and inserts via `wl-copy` + `/dev/uinput` (`Ctrl+V` or `Ctrl+Shift+V`).
  4. At session end (`finish`), flush final commit, restore saved text only if the last copy still matches, and retain up to 64 KiB of recent UTF-8 output in the session history entry.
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
| `~/.cache/arcvoice/arcvoice.log` (+ `.1`, `.2`) | Private rotating log with lifecycle, device and sanitized error events |
| `$XDG_RUNTIME_DIR/arc_voice.{sock,lock}` | Single-user IPC socket (`0o600`) and single-instance lock |

Settings and dictionary writes use private sibling files and atomic replacement. Identical settings are skipped. The two numeric settings apply immediately and share a 300 ms write delay. Other writes and shutdown flush the latest settings.

The controller compares clipboard bytes before sending paste keys and before restoration. A changed or unreadable selection suppresses that action. Since Wayland selection changes and key events are separate, this is a best-effort check. Copy-only Live retains recent combined text when the final selection is still owned.
