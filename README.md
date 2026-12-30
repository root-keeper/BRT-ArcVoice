# BRT™ ArcVoice

> **Language / Язык:** **English** | [Русский (README.ru.md)](README.ru.md)

**Local Wayland speech-to-text for Linux — built in Rust + GTK4 / Relm4 (`libadwaita`).**

BRT™ ArcVoice runs 100% locally on **Intel Arc / Xe GPUs (OpenVINO)** and **x86-64 CPUs (Telegram TinyASR)**. Press a global shortcut (e.g., `Ctrl+Alt+S`) to dictate directly into any focused Wayland application (`Ctrl+V`, `Ctrl+Shift+V` for terminals, or `Copy only`) while automatically preserving your clipboard.

---

## Platform Support Policy

**Linux (Wayland) is the only officially supported platform for BRT™ ArcVoice.**

- **Verified & targeted distributions:** Ubuntu 24.04 LTS+, Debian 13 (Trixie), Debian 14 (Forky), Fedora 42+, and Arch Linux.
- **Compositors:** KDE Plasma 6 Wayland, Hyprland, Sway (full floating `gtk4-layer-shell` HUD), and GNOME Wayland (system tray + audio chimes fallback).
- **Hardware:** Intel Arc / Xe GPUs via OpenVINO + any x86-64 CPU via Telegram TinyASR. NVIDIA CUDA and AMD ROCm are not supported.
- **Legacy code:** Windows is permanently unsupported and not on the roadmap. Historical Windows scripts stay untouched in `legacy/` (**Experimental / Unsupported — provided as is**), and the archived v3.0.0 Python/Qt implementation lives under `legacy/v3/`.

---

## What's New in 4.0.0

ArcVoice 4.0.0 is a complete ground-up rewrite from Python/PySide6 to native **Rust + GTK4 / Relm4 (`libadwaita`)**:

- **~55× smaller packages:** Native `.deb`/`.rpm` packages shrink from `~210 MiB` (v3.0.0) to **`3.6–3.9 MiB`** by removing CPython/Qt and moving OpenVINO to a SHA-256-verified on-demand runtime download.
- **CPU speech recognition & native Real-Time streaming out of the box:** Integrated pure-Rust **Telegram TinyASR** (38 on-demand language packs covering 75 languages, `tinylid` auto-detection, live streaming).
- **New GPU engines & broader language coverage:** Added **GigaAM-v3 E2E** (high-accuracy Russian with punctuation & capitalization) and **Whisper Large-v3** alongside **Whisper Large-v3 Turbo**, with a searchable **100-language picker** (native script, English, Russian, and ISO codes).
- **Isolated GPU worker (`--gpu-worker`) with 100% VRAM reclamation:** GPU inference runs in an isolated child process so idle Batch `Standby`, model switches, and CPU switches reliably return GPU memory to **`0.0 MiB`**.
- **Floating Wayland HUD & full Wayland UX:** 9-position non-focusable `gtk4-layer-shell` HUD with live streaming preview, `xdg-desktop-portal` GlobalShortcuts, audio/video file transcription via `ffmpeg`, Silero VAD silence trimming & configurable pause auto-stop, recent transcript history, and an experimental Replacement Dictionary.
- **Removed in 4.0.0:** `Qwen3-ASR` (`1.7B` / `0.6B`), Python runtime, and Qt/PySide6 UI (preserved in `legacy/v3/`).

---

## Supported ASR Models

No model weights are bundled in the repository or packages. Models are downloaded inside **Models** with resumable HTTP Range transfers, SHA-256 verification, in-place repair, and optional custom storage folder selection (or imported offline from a local directory).

| Model | Device | Batch | Real-Time | Languages | Approx. Size | License | Source |
| --- | --- | :---: | :---: | --- | ---: | --- | --- |
| **Whisper Large-v3 Turbo (FP16)** *(Recommended)* | Intel Arc GPU | Yes | Opt-in Experimental | 100 (99 + Cantonese `yue`) + Auto | `1.52 GiB` | `MIT` | [OpenVINO/whisper-large-v3-turbo-fp16-ov](https://huggingface.co/OpenVINO/whisper-large-v3-turbo-fp16-ov) |
| **Whisper Large-v3 (FP16)** *(Max accuracy)* | Intel Arc GPU | Yes | Planned (v4.1) | 100 + Auto | `~3.0 GiB` | `Apache-2.0` | [OpenVINO/whisper-large-v3-fp16-ov](https://huggingface.co/OpenVINO/whisper-large-v3-fp16-ov) |
| **GigaAM-v3 E2E (`e2e_rnnt`, FP16)** | Intel Arc GPU | Yes *(Recommended)* | Opt-in Experimental | Russian (`ru`) | `428 MiB` | `MIT` | [FqU/GigaAM-v3-E2E-RNNT-OpenVINO-FP16](https://huggingface.co/FqU/GigaAM-v3-E2E-RNNT-OpenVINO-FP16) (from [ai-sage/GigaAM-v3](https://huggingface.co/ai-sage/GigaAM-v3/tree/e2e_rnnt)) |
| **Telegram TinyASR** | x86-64 CPU (SIMD) | Yes | **Native (Default)** | 38 packs / 75 langs + `tinylid` Auto | `~30–38 MiB` / pack | `Apache-2.0` (VAD: `MIT`) | [TelegramMessenger/TinyASR](https://huggingface.co/TelegramMessenger/TinyASR) |

### Reference Benchmarks
Measured on **Debian 14 x86-64**, **Intel Core i5-10400F (AVX2)**, **Intel Arc B580 (12 GB VRAM)**, **OpenVINO GenAI 2026.5.1.0** on an 11.29 s Russian / 11.00 s English speech clip:

| Model | Warm Load | RU Latency (RTF) | EN Latency (RTF) | Notes |
| --- | ---: | ---: | ---: | --- |
| **GigaAM-v3 E2E FP16** (Arc B580) | `0.34 s` | `0.079 s` (`0.007` — 143× RT) | — | Russian only, punctuation & casing |
| **Whisper Large-v3 Turbo FP16** (Arc B580) | `0.59 s` | `0.244 s` (`0.022` — 46× RT) | `0.155 s` (`0.014` — 71× RT) | Best all-round multilingual GPU engine |
| **TinyASR `en-ru-uk`** (CPU AVX2) | `0.25 s` | `0.40 s` (`0.036`) | `0.27 s` (`0.025`) | Native real-time streaming; `~75–130 MiB` RAM |

---

## Key Features

- **Real-Time Streaming & Batch Modes:**
  - **Real-Time:** Displays live partial text in the floating HUD and pastes committed chunks directly into the active window, saving your clipboard at session start and restoring it at session end.
  - **Batch:** Records until you press the shortcut again (or until configurable Silero VAD pause auto-stop triggers), trims silence, transcribes in one pass, and inserts the full transcript.
- **Smart GPU Memory Management:**
  - Isolated `--gpu-worker` process frees **100% of VRAM (`0.0 MiB`)** when unloading.
  - Batch-mode idle auto-unload (`Standby`, configurable timeout) with automatic parallel warm-load as soon as you start recording or drop a file.
  - `1.5 s` UI model-switch debounce (prevents churn while clicking through models) and `12 s` grace period when switching GPU → `TinyASR`.
  - Optional **Preloaded CPU Fallback** in Settings keeps `TinyASR` hot in RAM (`~75–130 MiB`) to take over immediately if GPU inference fails.
- **Searchable 100-Language Picker:**
  - Displays languages in their native scripts (e.g., `العربية`, `日本語`, `Русский`, `Deutsch`) while supporting instant cross-language search by English name, Russian name, native script, ISO code, or common aliases.
  - Automatically restricts options to the active model (`ru` for GigaAM-v3, installed pack languages + `Auto` for TinyASR, all 100 + `Auto` for Whisper).
- **Wayland Desktop Integration:**
  - Non-focusable floating HUD (`gtk4-layer-shell`) with **9 screen positions** (corners, edges, center) and audio level visualization.
  - System tray (`ksni` / StatusNotifierItem) with live model & paste-mode switching; closing the window hides it to tray without unnecessary background redraws.
  - Global shortcuts via `xdg-desktop-portal` (`GlobalShortcuts`), one-click KDE Plasma 6 helper setup, and instant `arc-voice --toggle` / `arc-voice-toggle` CLI dispatch.
- **Silero VAD & Audio/Video File Transcription:**
  - Configurable Batch auto-stop on speech pause in seconds (`1.0–30.0 s`, step `0.5 s`, default `6.0 s`, recommended `5–7 s`).
  - Drag-and-Drop or pick audio/video files (`.wav`, `.mp3`, `.ogg`, `.opus`, `.flac`, `.m4a`, `.mp4`, `.mkv`, `.webm`, etc.) decoded locally via system `ffmpeg`.
- **History & Replacement Dictionary *(Experimental)*:**
  - Keeps the last 20 transcripts in memory for one-click copying (never persisted to disk).
  - Built-in GUI **Replacement Dictionary** for literal and regex post-processing rules with live preview. Currently marked **Experimental** pending longer-term real-world dictation tuning.
- **Bilingual Interface:** Full English and Russian UI (selectable in Settings).

---

## Install from Release Packages (v4.0.0)

Download packages from the [GitHub Releases](https://github.com/root-keeper/BRT-ArcVoice/releases) page and verify them with `sha256sum -c SHA256SUMS.txt`:

| Target | Package | Size | Install / Run |
| --- | --- | ---: | --- |
| **Ubuntu 24.04 LTS+** | `brt-arcvoice_4.0.0_ubuntu24.04_amd64.deb` | `3.6 MiB` | `sudo apt install ./brt-arcvoice_4.0.0_ubuntu24.04_amd64.deb` |
| **Debian 13 (Trixie) / 14 (Forky)** | `brt-arcvoice_4.0.0_debian13_amd64.deb` | `3.6 MiB` | `sudo apt install ./brt-arcvoice_4.0.0_debian13_amd64.deb` |
| **Fedora 42+** | `brt-arcvoice-4.0.0-1.fc42.x86_64.rpm` | `3.9 MiB` | `sudo dnf install ./brt-arcvoice-4.0.0-1.fc42.x86_64.rpm` |
| **Arch Linux (AUR-ready)** | `PKGBUILD` | `2.1 KiB` | `makepkg -si` |
| **Universal Linux (Portable)** | `BRT-ArcVoice-4.0.0-x86_64.AppImage` | `27 MiB` | `chmod +x BRT-ArcVoice-4.0.0-x86_64.AppImage && ./BRT-ArcVoice-4.0.0-x86_64.AppImage` |
| **Portable Archive (Fallback)** | `brt-arcvoice-4.0.0-linux-x86_64.tar.gz` | `5.1 MiB` | Extract and run `./arc-voice` |

> **Ubuntu 24.04 note:** Ubuntu Noble's apt repositories do not include `libgtk4-layer-shell0`, so the Ubuntu 24.04 `.deb` privately bundles the ~60 KiB MIT-licensed `libgtk4-layer-shell.so.0` (`v1.0.4`) in `/usr/lib/brt-arcvoice/`. Kubuntu, Hyprland, and Sway users on 24.04 get full floating HUD support with zero extra PPAs.

### On-Demand OpenVINO GPU Runtime
Application packages intentionally exclude OpenVINO `.so` binaries (~140+ MiB).
- **CPU (`TinyASR`)** works immediately without OpenVINO.
- **Intel Arc GPU models (`Whisper`, `GigaAM-v3`):** Open **Models** inside ArcVoice and click **Download** on the OpenVINO GenAI `2026.5.1.0` runtime (SHA-256 verified), **or** download the trimmed `openvino-genai-2026.5.1.0-linux-x86_64-trimmed.tar.zst` (`34 MiB`) / `.tar.gz` (`46 MiB`) release asset, extract it, and point **Models → Open folder** (or `ARCVOICE_RUNTIME_DIR`) to it.

### Host Runtime Requirements
- **Audio & Clipboard:** PipeWire (`pw-record`, `pw-play`), `pactl` (`pulseaudio-utils`), `wl-clipboard` (`wl-copy`, `wl-paste`), and optional `ffmpeg` (for file transcription).
- **Intel Arc GPU acceleration (optional):** Intel compute runtime (`intel-opencl-icd` on Debian/Ubuntu, `intel-compute-runtime` on Fedora/Arch) and access to `/dev/dri/renderD*` (`render` / `video` group).
- **Auto-Paste (`/dev/uinput`):** Sending `Ctrl+V` / `Ctrl+Shift+V` requires write permission to `/dev/uinput`. Without it, ArcVoice cleanly falls back to **Copy only**. Example udev rule:
  ```sh
  echo 'KERNEL=="uinput", MODE="0660", GROUP="input", OPTIONS+="static_node=uinput"' \
    | sudo tee /etc/udev/rules.d/99-arcvoice-uinput.rules
  sudo usermod -aG input "$USER"
  sudo udevadm control --reload-rules && sudo udevadm trigger /dev/uinput
  ```
  *(Re-login after adding your user to `input`.)*

### Global Shortcuts Setup
- **Wayland Portal (`xdg-desktop-portal`):** ArcVoice requests a GlobalShortcuts binding automatically when supported by your compositor.
- **KDE Plasma 6:** Use the built-in shortcut setup button in **Settings**, or bind `Ctrl+Alt+S` in *System Settings → Keyboard → Shortcuts* to `arc-voice-toggle` (or `arc-voice --toggle`).
- **Hyprland:** `bind = CTRL ALT, S, exec, arc-voice-toggle`
- **Sway:** `bindsym Control+Mod1+s exec arc-voice-toggle`
- **GNOME Wayland:** *Settings → Keyboard → Custom Shortcuts* → command `arc-voice-toggle` (or `arc-voice --toggle`).

---

## CLI & Scripting

`arc-voice` dispatches IPC and CLI commands instantaneously before initializing GTK4:

```sh
arc-voice                         # Launch GUI (or raise existing window)
arc-voice --minimized             # Launch minimized to system tray
arc-voice --toggle                # Start/stop recording (same as `arc-voice-toggle`)
arc-voice --start | --stop | --cancel | --show | --status | --quit
arc-voice --list-mics             # List PipeWire input sources
arc-voice --search-tinyasr fr     # Search TinyASR language packs on Hugging Face
arc-voice --transcribe whisper-turbo audio.wav --lang auto
arc-voice --transcribe tinyasr:en-ru-uk audio.mp3 --live
arc-voice --transcribe gigaam-v3 speech.ogg --lang ru
arc-voice --help
```

---

## Privacy & XDG Files Layout

All speech recognition runs **100% locally**. Network access occurs only when you explicitly search or download models/runtime from Hugging Face or Intel's archive. Recorded audio stays in RAM; recent transcript history is kept in memory only and cleared on exit. Note that pasted text passes through the Wayland clipboard, where third-party clipboard managers may retain it.

| Default Path | Purpose |
| --- | --- |
| `~/.config/arcvoice/config_v4.json` | Settings, selected model/language, microphone, paste mode, HUD position, dictionary rules, custom model dir |
| `~/.local/share/arcvoice/models/` | Downloaded model snapshots (overridable in **Models → Storage folder**) |
| `~/.local/share/arcvoice/runtime/` | On-demand OpenVINO GenAI C/C++ runtime (overridable via `ARCVOICE_RUNTIME_DIR`) |
| `~/.cache/arcvoice/` | Per-model OpenVINO GPU shader caches and rotating `arcvoice.log` |
| `$XDG_RUNTIME_DIR/arc_voice.sock` | Single-user local IPC control socket |

---

## Build from Source & Packaging

### Requirements
- Rust `>= 1.93` (`edition = "2024"`)
- `GTK 4.14+`, `libadwaita 1.5+`, `pkg-config`, and `gtk4-layer-shell` dev headers (optional via `--no-default-features` for GNOME-only builds)

```sh
git clone https://github.com/root-keeper/BRT-ArcVoice.git
cd BRT-ArcVoice
cargo build --release
cargo test
```

Hardware regression tests (requires Intel Arc GPU + local models + Wayland session):

```sh
cargo test --release --test hw_regression -- --ignored --test-threads=1 --nocapture
```

### Reproducible Cross-Distro Packaging (Podman)
Builds Ubuntu 24.04 `.deb`, Debian 13/14 `.deb`, Fedora 42 `.rpm`, `AppImage`, `.tar.gz`, `PKGBUILD`, trimmed OpenVINO runtime, and `SHA256SUMS.txt` sequentially with a `4.5 GiB` container memory cap:

```sh
bash packaging/build_all.sh
python3 packaging/audit_packages.py /home/fqu/.cache/arcvoice-v4-spike/dist-v4
```

---

## Documentation

- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) — Rust + GTK4/Relm4 architecture, `AsrBackend` traits, isolated `--gpu-worker`, Wayland HUD & runtime loading
- [docs/MODEL_SOURCE.md](docs/MODEL_SOURCE.md) — Model provenance, pinned Hugging Face commits, SHA-256 digests, OpenVINO runtime URLs
- [docs/LICENSE_AUDIT.md](docs/LICENSE_AUDIT.md) — Third-party license compatibility audit and icon provenance
- [docs/ROADMAP.md](docs/ROADMAP.md) — Implementation phases, test suites, and tracked tech debt
- [docs/v4_features.md](docs/v4_features.md) & [docs/v4.1_features.md](docs/v4.1_features.md) — Feature specification & future roadmap (always-on Real-Time listening, Whisper Large-v3 live, Parakeet TDT 0.6B v3)
- [AGENTS.md](AGENTS.md) — Engineering rules & contributor guide for adding new ASR models or languages

---

## Licensing & Trademarks

- **BRT™ ArcVoice source code and icons:** GNU General Public License v3.0 or later (**`GPL-3.0-or-later`**) — see [LICENSE](LICENSE), [NOTICE](NOTICE), and [packaging/THIRD-PARTY.txt](packaging/THIRD-PARTY.txt).
- **Vendored pure-Rust library (`third_party/tinyasr`):** `Apache-2.0` (source only; no model weights bundled).
- **Ubuntu 24.04 `.deb` & `AppImage` bundled `libgtk4-layer-shell`:** `MIT`.
- **On-demand OpenVINO runtime (excluded from app packages):** `Apache-2.0` (retains upstream Intel `LICENSE` and `*-third-party-programs.txt` notices).
- **ASR models (excluded from repo and packages, not relicensed under GPL):**
  - `OpenVINO/whisper-large-v3-turbo-fp16-ov`: `MIT`
  - `OpenVINO/whisper-large-v3-fp16-ov`: `Apache-2.0`
  - `FqU/GigaAM-v3-E2E-RNNT-OpenVINO-FP16`: `MIT`
  - `TelegramMessenger/TinyASR`: `Apache-2.0` (`Silero VAD`: `MIT`)
- **Trademarks:** The `BRT™` trademark is not licensed under GPLv3 (Section 7(e)).

---

> **Language / Язык:** **English** | [Читать на русском (README.ru.md)](README.ru.md)
