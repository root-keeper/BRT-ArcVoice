# BRT™ ArcVoice

> **Language / Язык:** **English** | [Русский (README.ru.md)](README.ru.md)

**Local speech-to-text and voice dictation for Linux Wayland.**

BRT™ ArcVoice turns speech into text completely offline, using either an Intel Arc / Xe GPU (via OpenVINO) or a standard x86-64 CPU (via Telegram TinyASR). Press a global shortcut to dictate directly into the active window or copy the result to your clipboard, or drop an audio/video file to transcribe it locally.

---

## Why ArcVoice

- **Private by design:** Recognition runs locally on your machine; recorded audio is never sent to a cloud service.
- **Works with or without an Intel GPU:** Use Intel Arc / Xe GPU acceleration for Whisper and GigaAM-v3, or run lightweight CPU recognition and live streaming with Telegram TinyASR.
- **Built for Wayland desktops:** Native GTK4 / libadwaita desktop app with a non-focusable floating HUD, system tray controls, global shortcuts, and clipboard preservation.
- **Compact packages:** Application packages exclude model weights and the OpenVINO GPU runtime, downloading only the components you actually use on demand.

---

## Key Features

- **Two dictation modes:**
  - **Batch mode:** Records until you press the shortcut again (or until a configurable speech pause triggers auto-stop), trims silence, and inserts the full transcript.
  - **Real-Time mode:** Shows live partial text in the floating HUD and inserts finalized phrases as you speak. Native on TinyASR; available as an opt-in experimental option for Whisper Large-v3 Turbo and GigaAM-v3 E2E.
- **Flexible text output:** Automatically pastes into the focused window via `Ctrl+V` or `Ctrl+Shift+V` (for terminals) while saving and restoring your existing clipboard, or works in **Copy only** mode without extra system permissions.
- **Floating HUD and system tray:** Non-focusable on-screen indicator with 9 screen positions and a live microphone level meter, paired with a system tray icon for quick recording, model switching, and paste-mode selection.
- **Audio and video file transcription:** Drag and drop or pick local audio/video files (such as `.wav`, `.mp3`, `.ogg`, `.opus`, `.flac`, `.m4a`, `.mp4`, `.mkv`, `.webm`) for offline transcription using system `ffmpeg`.
- **Automatic GPU memory management:** GPU models unload automatically after an idle period in Batch mode or when switching engines, releasing the video memory they occupied and reloading when you start dictating again. An optional setting keeps TinyASR preloaded in RAM as a CPU fallback if GPU inference fails.
- **100-language picker with search:** Displays supported languages in their native scripts with search by English name, Russian name, native script, or ISO code, filtered to the active model.
- **Transcript history and Replacement Dictionary *(Experimental)*:** Keeps the last 20 transcripts in memory for one-click copying, and includes an experimental post-processing dictionary with literal and regular-expression rules.
- **On-demand model and runtime manager:** Download, resume, verify (SHA-256), repair, or delete models inside the app, choose a custom storage folder, or point to an existing local directory for offline use.
- **Bilingual UI and CLI control:** Interface available in English and Russian, plus fast command-line triggers (`arc-voice --toggle`, `--transcribe`, etc.) for scripting and compositor shortcuts.

---

## Supported Speech Recognition Models

Model weights are not bundled in the repository or installers. All models — including CPU language packs — are downloaded separately in the **Models** dialog (or imported from a local folder).

| Model | Device | Batch | Real-Time | Languages | Approx. Download |
| --- | --- | :---: | :---: | --- | ---: |
| **Whisper Large-v3 Turbo** *(Recommended)* | Intel Arc / Xe GPU | Yes | Experimental (opt-in) | 100 (99 + Cantonese `yue`) + Auto | ~1.52 GiB |
| **Whisper Large-v3** | Intel Arc / Xe GPU | Yes | Batch only | 100 + Auto | ~3.0 GiB |
| **GigaAM-v3 E2E** | Intel Arc / Xe GPU | Yes *(Recommended)* | Experimental (opt-in) | Russian (`ru`) | ~428 MiB |
| **Telegram TinyASR** | x86-64 CPU | Yes | Native | 38 packs (75 languages) + Auto | ~30–38 MiB / pack (+ ~6 MiB shared) |

*Note:* GPU models additionally require the OpenVINO GPU runtime, which is downloaded on demand in **Models** (or provided locally). TinyASR runs on CPU without OpenVINO, though its language pack and small shared VAD/language-detection files still need to be downloaded once.

For pinned revisions, SHA-256 checksums, and upstream model repositories, see [docs/MODEL_SOURCE.md](docs/MODEL_SOURCE.md).

---

## Supported Platforms & System Requirements

**Linux (Wayland, x86-64) is the only officially supported platform.** Windows is not supported; historical Windows scripts remain archived in [`legacy/`](legacy/) as unsupported code, and the previous Python/Qt v3 implementation is archived in [`legacy/v3/`](legacy/v3/).

### Tested vs. Targeted Environments

- **Hardware-verified setup:** Debian 14 (Forky), KDE Plasma 6 Wayland, Intel Core i5-10400F, Intel Arc B580.
- **Packaged distributions:** Native packages are provided for Ubuntu 24.04 LTS+, Debian 13 (Trixie) / 14 (Forky), Fedora 42+, and Arch Linux (`PKGBUILD`), plus a portable AppImage and `.tar.gz` archive. Clean container installation checks were run on Ubuntu 24.04, Debian 13, and Fedora 42, but not every desktop environment or distribution combination has been tested live on hardware.
- **Wayland compositors:**
  - **KDE Plasma 6, Hyprland, Sway:** Full support including the floating layer-shell HUD (live-verified on KDE Plasma 6).
  - **GNOME Wayland:** Supported with system tray and audio chimes; GNOME does not implement the Wayland layer-shell protocol used for the floating HUD.
- **Hardware:** Intel Arc / Xe GPUs (via OpenVINO) and x86-64 CPUs (via Telegram TinyASR). NVIDIA CUDA and AMD ROCm GPUs are not supported.

### Host Requirements

- **Audio and clipboard:** PipeWire (`pw-record`, `pw-play`), `pactl` (`pulseaudio-utils`), and `wl-clipboard` (`wl-copy`, `wl-paste`).
- **File transcription (optional):** `ffmpeg` installed on the host.
- **Intel Arc / Xe GPU acceleration (optional):** Intel GPU compute runtime (`intel-opencl-icd` on Debian/Ubuntu, `intel-compute-runtime` on Fedora/Arch) and user access to `/dev/dri/renderD*` (typically via the `render` or `video` group).
- **Auto-paste (optional):** Write permission to `/dev/uinput`. Without it, ArcVoice runs in **Copy only** mode with no extra privileges required (see [Auto-paste permissions](#optional-auto-paste-permissions) below).

---

## Installation

Download the release package for your distribution from [GitHub Releases](https://github.com/root-keeper/BRT-ArcVoice/releases). You can verify downloaded files against `SHA256SUMS.txt` using `sha256sum -c SHA256SUMS.txt`.

| Distribution / Format | File | Size | Install / Run |
| --- | --- | ---: | --- |
| **Ubuntu 24.04 LTS+** | `brt-arcvoice_4.0.0_ubuntu24.04_amd64.deb` | 3.5 MiB | `sudo apt install ./brt-arcvoice_4.0.0_ubuntu24.04_amd64.deb` |
| **Debian 13 / 14** | `brt-arcvoice_4.0.0_debian13_amd64.deb` | 3.5 MiB | `sudo apt install ./brt-arcvoice_4.0.0_debian13_amd64.deb` |
| **Fedora 42+** | `brt-arcvoice-4.0.0-1.fc42.x86_64.rpm` | 3.8 MiB | `sudo dnf install ./brt-arcvoice-4.0.0-1.fc42.x86_64.rpm` |
| **Arch Linux** | `PKGBUILD` | 2.1 KiB | `makepkg -si` |
| **Portable AppImage (`x86_64`)** | `BRT-ArcVoice-4.0.0-x86_64.AppImage` | 26.1 MiB | `chmod +x BRT-ArcVoice-4.0.0-x86_64.AppImage && ./BRT-ArcVoice-4.0.0-x86_64.AppImage` |
| **Portable Archive (`x86_64`)** | `brt-arcvoice-4.0.0-linux-x86_64.tar.gz` | 5.1 MiB | Extract and run `./arc-voice` |

**Package notes:**
- Native `.deb` and `.rpm` packages are compact (~3.5–3.8 MiB) because they use system GTK4 / libadwaita libraries and leave model weights and the OpenVINO runtime as separate on-demand downloads.
- The **Ubuntu 24.04** `.deb` includes a private copy of `libgtk4-layer-shell` so Kubuntu, Hyprland, and Sway users get floating HUD support without extra repositories.
- The **AppImage** is built on Ubuntu 24.04 (`glibc >= 2.39`) and bundles GTK4, `libadwaita`, and `gtk4-layer-shell`. It still requires a Wayland session and the host tools listed above (PipeWire, `wl-clipboard`, optional `ffmpeg` / Intel compute runtime), plus FUSE on the host (or running with `--appimage-extract-and-run`).
- The **portable `.tar.gz`** expects compatible GTK 4.14+ and `libadwaita 1.5+` libraries on the host system.

### Building from Source

Requires Rust `>= 1.93`, `pkg-config`, GTK 4.14+, `libadwaita 1.5+`, and `gtk4-layer-shell` development headers (or `--no-default-features` to build without layer-shell HUD support):

```sh
git clone https://github.com/root-keeper/BRT-ArcVoice.git
cd BRT-ArcVoice
cargo build --release
```

---

## First Launch & Voice Dictation Setup

1. **Launch ArcVoice** from your application menu or by running `arc-voice`.
2. **Install a speech model** in **Models**:
   - **For CPU usage:** Search the TinyASR catalog and download a language pack (for example, `en-ru-uk`). No OpenVINO download is needed.
   - **For Intel Arc / Xe GPU usage:** First install the **OpenVINO GPU Runtime** (click **Download** to fetch the official ~137 MiB Intel archive automatically, or extract the smaller trimmed runtime archive from the release page — `33.4 MiB` `.tar.zst` or `45.7 MiB` `.tar.gz` — and point to it via **Select Local Folder…** or `ARCVOICE_RUNTIME_DIR`). Then download **Whisper Large-v3 Turbo**, **Whisper Large-v3**, or **GigaAM-v3 E2E**.
   - You can optionally change the **Models storage folder** at the top of the dialog before downloading.
3. **Configure a global shortcut:**
   - **Wayland portal:** Where supported by your desktop, ArcVoice offers shortcut configuration via the system global shortcuts portal in **Settings**.
   - **KDE Plasma 6:** Click **Register KDE Shortcut (Ctrl+Alt+S)** in **Settings**, or bind `arc-voice-toggle` manually in *System Settings → Keyboard → Shortcuts*.
   - **Hyprland:** `bind = CTRL ALT, S, exec, arc-voice-toggle`
   - **Sway:** `bindsym Control+Mod1+s exec arc-voice-toggle`
   - **GNOME Wayland:** Add a custom shortcut in *Settings → Keyboard → Custom Shortcuts* running `arc-voice-toggle` (or `arc-voice --toggle`).
4. **Choose your microphone and insertion mode**, then press your shortcut to start dictating and press it again to stop.

### Optional: Auto-Paste Permissions

Automatic text insertion (`Ctrl+V` / `Ctrl+Shift+V`) works by creating a virtual keyboard through `/dev/uinput`.

- **Without extra permissions:** You do not need to change system permissions to use ArcVoice. If `/dev/uinput` is not writable, the app automatically falls back to **Copy only**, placing each transcript on your clipboard so you can paste it manually.
- **Enabling auto-paste:** Grant your desktop session write access to `/dev/uinput`. A session-scoped `uaccess` udev rule limits access to the active local desktop session:
  ```sh
  echo 'KERNEL=="uinput", TAG+="uaccess", OPTIONS+="static_node=uinput"' \
    | sudo tee /etc/udev/rules.d/70-arcvoice-uinput.rules
  sudo udevadm control --reload-rules && sudo udevadm trigger /dev/uinput
  ```
  If your distribution does not apply `uaccess` to `/dev/uinput`, you can instead grant group access (for example via a dedicated group or the `input` group). Be aware that adding your user to the system `input` group grants processes running under your account access to raw input devices (`/dev/input/*`), not just `/dev/uinput` — if you prefer not to broaden input permissions, use `uaccess` or **Copy only** mode.

### Command-Line Usage

```sh
arc-voice                         # Open GUI (or raise existing window)
arc-voice --minimized             # Start minimized to the system tray
arc-voice --toggle                # Start/stop dictation (same as arc-voice-toggle)
arc-voice --start | --stop | --cancel | --show | --status | --quit
arc-voice --list-mics             # List PipeWire microphones
arc-voice --search-tinyasr fr     # Search TinyASR language packs
arc-voice --transcribe whisper-turbo audio.wav --lang auto
arc-voice --transcribe tinyasr:en-ru-uk audio.mp3 --live
```

---

## Known Limitations

- **Linux Wayland only:** X11 sessions, Windows, and macOS are not supported.
- **GPU vendor support:** Only Intel Arc / Xe GPUs (OpenVINO) are supported for GPU acceleration. Systems with NVIDIA or AMD GPUs can use CPU recognition via Telegram TinyASR.
- **GNOME Wayland HUD:** Because GNOME does not support the layer-shell protocol, the floating HUD is unavailable there; ArcVoice uses the system tray icon and audio chimes instead.
- **Experimental features:**
  - **GPU Real-Time streaming** (Whisper Large-v3 Turbo and GigaAM-v3 E2E) is opt-in in **Settings** and still experimental; GigaAM-v3 live streaming in particular is less smooth than TinyASR, so Batch mode is recommended for maximum accuracy.
  - **Whisper Large-v3** (non-turbo) supports Batch mode only in 4.0.0.
  - **Replacement Dictionary** works end-to-end but is marked experimental while being refined on real-world dictation.
- **VAD pause auto-stop:** Available in Batch mode only; disabled during Real-Time streaming to avoid cutting off ongoing dictation.
- **Auto-paste permissions:** Direct `Ctrl+V` / `Ctrl+Shift+V` insertion requires write access to `/dev/uinput`; otherwise **Copy only** mode is used.

---

## Privacy & Data Locations

Speech recognition runs entirely on your computer. Network connections occur only when you search or download models or the OpenVINO runtime from Hugging Face or Intel's archive. Recorded audio and the recent transcript history (last 20 items) stay in RAM and are cleared on exit. Note that pasted transcripts pass through the Wayland clipboard, where third-party clipboard history managers may store them.

| Default Location | Contents |
| --- | --- |
| `~/.config/arcvoice/` | Application settings (`config_v4.json`) and replacement dictionary rules (`dictionary.json`) |
| `~/.local/share/arcvoice/models/` | Downloaded models (changeable in **Models**) |
| `~/.local/share/arcvoice/runtime/` | On-demand OpenVINO GPU runtime (overridable via `ARCVOICE_RUNTIME_DIR`) |
| `~/.cache/arcvoice/` | OpenVINO GPU compilation caches and rotating log (`arcvoice.log`) |
| `$XDG_RUNTIME_DIR/arc_voice.sock` | Local single-user control socket |

---

## Technical Documentation

Detailed engineering, provenance, and licensing documentation lives in the repository:

- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) — System architecture, audio/streaming pipeline, GPU worker isolation, and Wayland integration
- [docs/MODEL_SOURCE.md](docs/MODEL_SOURCE.md) — Model provenance, pinned Hugging Face commits, SHA-256 checksums, and OpenVINO runtime sources
- [docs/LICENSE_AUDIT.md](docs/LICENSE_AUDIT.md) — License compatibility audit and icon provenance
- [docs/ROADMAP.md](docs/ROADMAP.md) — Development phases, verification summary, and tracked technical debt
- [docs/v4_features.md](docs/v4_features.md) — v4 feature specification and reference measurements
- [docs/v4.1_features.md](docs/v4.1_features.md) — Ideas and candidate work for future minor updates (not committed guarantees)
- [AGENTS.md](AGENTS.md) — Engineering conventions and guide for adding new ASR models or languages

---

## License

- **BRT™ ArcVoice** source code and icons are licensed under the **GNU General Public License v3.0 or later (`GPL-3.0-or-later`)**. See [LICENSE](LICENSE), [NOTICE](NOTICE), and [packaging/THIRD-PARTY.txt](packaging/THIRD-PARTY.txt) for full details and third-party notices.
- **On-demand downloads** (OpenVINO runtime and ASR model weights) are not bundled into the repository or application packages and remain under their respective upstream licenses (`Apache-2.0` / `MIT`; see [docs/MODEL_SOURCE.md](docs/MODEL_SOURCE.md)).
- **Trademarks:** The `BRT™` trademark is not licensed under GPLv3 (Section 7(e)).

---

> **Language / Язык:** **English** | [Читать на русском (README.ru.md)](README.ru.md)
