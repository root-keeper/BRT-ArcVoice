# <img src="assets/icon_ready.png" alt="" width="32" valign="middle"> BRT™ ArcVoice

**English** · [Русский (README.ru.md)](README.ru.md)

Local speech-to-text and voice dictation for Linux Wayland.

BRT™ ArcVoice transcribes speech offline using an Intel Arc / Xe GPU (via OpenVINO) or a standard x86-64 CPU (via Telegram TinyASR). Press a global shortcut to dictate into the active window or copy the result to your clipboard, or drop an audio/video file to transcribe it locally.

## Why ArcVoice

- **Local speech recognition:** Audio is processed on your machine and never sent to cloud services.
- **Intel GPU or CPU:** Use Intel Arc / Xe acceleration for Whisper and GigaAM-v3, or run lightweight CPU recognition and live dictation with Telegram TinyASR.
- **Built for Wayland:** GTK4 / libadwaita desktop app with a floating HUD that does not steal window focus, system tray controls, global shortcuts, and clipboard preservation.
- **Compact packages:** Installers leave out model weights and the optional OpenVINO GPU runtime, downloading only the components you choose.

## Key Features

- **Batch and Real-Time dictation:**
  - **Batch mode** records until you press the shortcut again (or pause long enough for auto-stop), trims silence, and inserts the full transcript.
  - **Real-Time mode** shows live partial text in the floating HUD and inserts finalized phrases as you speak. Supported natively by TinyASR, and available as an opt-in experimental option for Whisper Large-v3 Turbo and GigaAM-v3 E2E.
- **Flexible output:** Pastes into the active window via `Ctrl+V` or `Ctrl+Shift+V` (for terminals) while saving and restoring your clipboard, or runs in **Copy only** mode with no extra system permissions.
- **Floating HUD and system tray:** On-screen indicator with 9 screen positions and a live microphone level meter, paired with a tray menu for recording, model switching, and output mode selection.
- **Audio and video file transcription:** Drag and drop or select local files (`.wav`, `.mp3`, `.ogg`, `.opus`, `.flac`, `.m4a`, `.mp4`, `.mkv`, `.webm`, and other formats supported by `ffmpeg`).
- **Automatic GPU memory unloading:** Unloads idle GPU models in Batch mode and when switching engines to free video memory, reloading them automatically on the next recording. Optionally keeps TinyASR preloaded in RAM as a CPU fallback if GPU inference fails.
- **Searchable 100-language picker:** Lists languages in their native scripts with search by English name, Russian name, native script, or ISO code, filtered to the active model.
- **History and Replacement Dictionary *(Experimental)*:** Keeps the last 20 transcripts in memory for one-click copying, and includes an experimental post-processing dictionary with literal and regular-expression rules.
- **Built-in model manager:** Resumable downloads with SHA-256 verification, in-place repair, deletion, custom storage folder selection, and local folder import for offline setups.
- **Bilingual UI and CLI:** Full English and Russian interface, plus fast CLI commands for scripts and compositor shortcuts.

## Supported Speech Recognition Models

Model weights are not bundled in the repository or installers. All models — including CPU language packs — are downloaded inside the **Models** dialog or imported from a local folder.

| Model | Device | Batch | Real-Time | Languages | Approx. Download |
| --- | --- | :---: | :---: | --- | ---: |
| **Whisper Large-v3 Turbo** *(Recommended)* | Intel Arc / Xe GPU | Yes | Experimental (opt-in) | 100 (99 + Cantonese `yue`) + Auto | ~1.52 GiB |
| **Whisper Large-v3** | Intel Arc / Xe GPU | Yes | Batch only | 100 + Auto | ~3.0 GiB |
| **GigaAM-v3 E2E** | Intel Arc / Xe GPU | Yes *(Recommended)* | Experimental (opt-in) | Russian (`ru`) | ~428 MiB |
| **Telegram TinyASR** | x86-64 CPU | Yes | Native | 38 packs (75 languages) + Auto | ~30–38 MiB / pack (+ ~6 MiB shared) |

GPU models also require the OpenVINO GPU runtime (downloaded in **Models** or provided locally). TinyASR runs on CPU without OpenVINO, though its language pack and small shared VAD/language-detection files still need to be downloaded once.

For pinned revisions, SHA-256 digests, and upstream model repositories, see [docs/MODEL_SOURCE.md](docs/MODEL_SOURCE.md).

## Platforms & System Requirements

**Linux (Wayland, x86-64) is the only officially supported platform.** X11, Windows, and macOS are unsupported. Historical Windows scripts remain archived in [`legacy/`](legacy/), and the v3 Python/Qt implementation is archived in [`legacy/v3/`](legacy/v3/).

- **Tested on hardware:** Debian 14 (Forky), KDE Plasma 6 Wayland, Intel Core i5-10400F, Intel Arc B580.
- **Packaged distributions:** Native packages target Ubuntu 24.04 LTS+, Debian 13 (Trixie) / 14 (Forky), Fedora 42+, and Arch Linux (`PKGBUILD`), alongside a portable AppImage and `.tar.gz` archive. Package installation was verified in clean containers for Ubuntu 24.04, Debian 13, and Fedora 42, not across every desktop and hardware combination.
- **Wayland compositors:** KDE Plasma 6, Hyprland, and Sway support the floating layer-shell HUD (verified on hardware with KDE Plasma 6). GNOME Wayland does not implement the layer-shell protocol and uses the system tray icon and audio chimes instead.
- **Hardware:** Intel Arc / Xe GPUs (OpenVINO) and x86-64 CPUs (Telegram TinyASR). NVIDIA CUDA and AMD ROCm GPUs are not supported.

### Host Dependencies

- **Required:** PipeWire (`pw-record`, `pw-play`), `pactl` (`pulseaudio-utils`), and `wl-clipboard` (`wl-copy`, `wl-paste`).
- **Optional — file transcription:** `ffmpeg`.
- **Optional — Intel Arc / Xe GPU acceleration:** Intel GPU compute runtime (`intel-opencl-icd` on Debian/Ubuntu, `intel-compute-runtime` on Fedora/Arch) and access to `/dev/dri/renderD*` (typically via the `render` or `video` group).
- **Optional — auto-paste:** Write access to `/dev/uinput` (see [Auto-paste permissions](#auto-paste-permissions-optional) below).

## Installation

Version 4.1.0 is in development. The table below describes the published 4.0.0 pre-release.

Download the package for your system from [GitHub Releases](https://github.com/root-keeper/BRT-ArcVoice/releases).

| Distribution / Format | File | Size | Install / Run |
| --- | --- | ---: | --- |
| **Ubuntu 24.04 LTS+** | `brt-arcvoice_4.0.0_ubuntu24.04_amd64.deb` | 3.5 MiB | `sudo apt install ./brt-arcvoice_4.0.0_ubuntu24.04_amd64.deb` |
| **Debian 13 / 14** | `brt-arcvoice_4.0.0_debian13_amd64.deb` | 3.5 MiB | `sudo apt install ./brt-arcvoice_4.0.0_debian13_amd64.deb` |
| **Fedora 42+** | `brt-arcvoice-4.0.0-1.fc42.x86_64.rpm` | 3.8 MiB | `sudo dnf install ./brt-arcvoice-4.0.0-1.fc42.x86_64.rpm` |
| **Arch Linux** | `PKGBUILD` | 2.1 KiB | `makepkg -si` |
| **Portable AppImage (`x86_64`)** | `BRT-ArcVoice-4.0.0-x86_64.AppImage` | 26.1 MiB | `chmod +x BRT-ArcVoice-4.0.0-x86_64.AppImage && ./BRT-ArcVoice-4.0.0-x86_64.AppImage` |
| **Portable Archive (`x86_64`)** | `brt-arcvoice-4.0.0-linux-x86_64.tar.gz` | 5.1 MiB | Extract and run `./arc-voice` |

To verify a downloaded file, place `SHA256SUMS.txt` and the package you downloaded in the same directory and run:

```sh
sha256sum --ignore-missing -c SHA256SUMS.txt
```

**Package notes:**
- Native `.deb` and `.rpm` packages stay around 3.5–3.8 MiB because they link against system GTK4 / libadwaita libraries and download OpenVINO and model weights on demand.
- The **Ubuntu 24.04** `.deb` bundles a private `libgtk4-layer-shell` library so Kubuntu, Hyprland, and Sway users get floating HUD support without extra repositories.
- The **AppImage** is built on Ubuntu 24.04 (`glibc >= 2.39`) and bundles GTK4, `libadwaita`, and `gtk4-layer-shell`. It still relies on a Wayland session, the host tools listed above, and FUSE (or running with `--appimage-extract-and-run`).
- The **portable `.tar.gz`** requires compatible GTK 4.14+ and `libadwaita 1.5+` libraries on the host.

<details>
<summary><strong>Building from source</strong></summary>

Requires Rust `>= 1.93`, `pkg-config`, GTK 4.14+, `libadwaita 1.5+`, and `gtk4-layer-shell` development headers (pass `--no-default-features` to build without layer-shell HUD support):

```sh
git clone https://github.com/root-keeper/BRT-ArcVoice.git
cd BRT-ArcVoice
cargo build --release
```

</details>

## First Launch & Voice Dictation Setup

1. **Launch ArcVoice** from your application menu or by running `arc-voice`.
2. **Download a model** in **Models**:
   - Choose a storage folder before downloading if you need to keep large files on another drive. New runtime downloads also use that folder.
   - **CPU** — Download the recommended `en-ru-uk` pack or search the TinyASR catalog. You can also import a local TinyASR folder.
   - **Intel Arc / Xe GPU** — Click **Download** under **OpenVINO GPU Runtime** or choose a local runtime folder. ArcVoice verifies the compact 33.4 MiB download. If the server reports it unavailable, the installer can use the official 136.2 MiB Intel archive. Then download or import Whisper Large-v3 Turbo, Whisper Large-v3 or GigaAM-v3 E2E.
   - You can close **Models** during a transfer. Reopen it to check progress or cancel. The first usable model activates automatically. Resetting an imported folder leaves its files untouched.
3. **Set up a global shortcut:**
   - **Wayland portal:** Where supported by your desktop, configure shortcuts directly in **Settings** through the system global shortcuts portal.
   - **KDE Plasma 6:** Click **Register KDE Shortcut (Ctrl+Alt+S)** in **Settings**, or bind `arc-voice-toggle` in *System Settings → Keyboard → Shortcuts*.
   - **Hyprland:** `bind = CTRL ALT, S, exec, arc-voice-toggle`
   - **Sway:** `bindsym Control+Mod1+s exec arc-voice-toggle`
   - **GNOME Wayland:** Bind `arc-voice-toggle` (or `arc-voice --toggle`) in *Settings → Keyboard → Custom Shortcuts*.
4. **Select your microphone and output mode**, then press your shortcut to start recording and press it again to stop.

### Auto-Paste Permissions (Optional)

Automatic text pasting (`Ctrl+V` / `Ctrl+Shift+V`) sends keystrokes via `/dev/uinput`.

- **No extra permissions required for basic use:** If `/dev/uinput` is not writable, ArcVoice automatically falls back to **Copy only** and places each transcript in your clipboard for manual pasting.
- **Enabling auto-paste:** A session-scoped `uaccess` udev rule grants `/dev/uinput` access only to the active local desktop session:
  ```sh
  echo 'KERNEL=="uinput", TAG+="uaccess", OPTIONS+="static_node=uinput"' \
    | sudo tee /etc/udev/rules.d/70-arcvoice-uinput.rules
  sudo udevadm control --reload-rules && sudo udevadm trigger /dev/uinput
  ```
  If your distribution does not apply `uaccess` to `/dev/uinput`, you can grant access through a dedicated group or the system `input` group instead. Note that membership in the `input` group allows processes running under your user account to read raw input devices (`/dev/input/*`), not just `/dev/uinput` — prefer `uaccess` or **Copy only** mode if you want to avoid broader input permissions.

<details>
<summary><strong>Command-line reference (CLI)</strong></summary>

```sh
arc-voice                         # Open GUI (or raise existing window)
arc-voice --minimized             # Start minimized to the system tray
arc-voice --toggle                # Start/stop dictation (same as arc-voice-toggle)
arc-voice --start
arc-voice --stop
arc-voice --cancel
arc-voice --show
arc-voice --status
arc-voice --quit
arc-voice --list-mics             # List PipeWire microphones
arc-voice --search-tinyasr fr     # Search TinyASR language packs
arc-voice --transcribe whisper-turbo audio.wav --lang auto
arc-voice --transcribe tinyasr:en-ru-uk audio.mp3 --live
```

In 4.1, `--transcribe` uses installed models and folders selected in the GUI. To use different files for one run, pass absolute paths with `--model-dir` and `--runtime-dir`. An invalid explicit path reports an error.

</details>

## Known Limitations

- **Experimental GPU Real-Time streaming:** Real-Time mode for Whisper Large-v3 Turbo and GigaAM-v3 E2E is opt-in in **Settings** and still experimental. GigaAM-v3 live streaming is less smooth than TinyASR, so Batch mode is recommended for best accuracy.
- **Whisper Large-v3:** Supports Batch mode only in 4.0.0.
- **Experimental Replacement Dictionary:** Functional end-to-end, but marked experimental while being refined in everyday use.
- **VAD pause auto-stop:** Active in Batch mode only; disabled during Real-Time streaming so dictation is not cut short.
- **GNOME Wayland:** Runs with system tray and audio chimes only (no floating HUD).

## Privacy & Data Locations

Speech recognition runs locally on your computer. Network access happens only when you search or download models or the OpenVINO runtime from Hugging Face or Intel's archive. Recorded audio and the 20-item transcript history stay in RAM and are cleared on exit. Keep in mind that pasted text passes through the Wayland clipboard, where third-party clipboard managers may store it.

| Default Location | Contents |
| --- | --- |
| `~/.config/arcvoice/` | Settings (`config_v4.json`) and replacement dictionary rules (`dictionary.json`) |
| `~/.local/share/arcvoice/models/` | Downloaded models (changeable in **Models**) |
| `~/.local/share/arcvoice/runtime/` | OpenVINO GPU runtime (overridable via `ARCVOICE_RUNTIME_DIR`) |
| `~/.cache/arcvoice/` | OpenVINO GPU compilation caches and log (`arcvoice.log`) |
| `$XDG_RUNTIME_DIR/arc_voice.sock` | Local single-user control socket |

Open **Models → GPU shader cache** to see how much space ArcVoice uses under `$XDG_CACHE_HOME/arcvoice/ov_cache/` (by default `~/.cache/arcvoice/ov_cache/`). **Clear Unused Cache** skips engines in use. Removing a downloaded GPU model also clears its inactive cache. The next load can take longer while OpenVINO recompiles. On an Arc B580 the compact caches measured about 139 MiB for Whisper Turbo, 319 MiB for Large-v3 and 154 MiB for GigaAM. Sizes vary with the hardware and driver.

## Technical Documentation

- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) — Architecture, audio/streaming pipeline, GPU worker isolation, and Wayland integration
- [docs/MODEL_SOURCE.md](docs/MODEL_SOURCE.md) — Model provenance, pinned Hugging Face commits, SHA-256 checksums, and OpenVINO runtime sources
- [docs/LICENSE_AUDIT.md](docs/LICENSE_AUDIT.md) — License compatibility audit and icon provenance
- [docs/ROADMAP.md](docs/ROADMAP.md) — Development phases, verification summary, and tracked technical debt
- [docs/v4_features.md](docs/v4_features.md) — v4 feature specification and reference measurements
- [docs/v4.1_features.md](docs/v4.1_features.md) — Ideas for future minor updates (not committed guarantees)
- [AGENTS.md](AGENTS.md) — Engineering conventions and guide for adding new ASR models or languages

## License

- **BRT™ ArcVoice** source code and icons are licensed under **GNU General Public License v3.0 or later (`GPL-3.0-or-later`)** — see [LICENSE](LICENSE), [NOTICE](NOTICE), and [packaging/THIRD-PARTY.txt](packaging/THIRD-PARTY.txt).
- **On-demand downloads** (OpenVINO runtime and ASR model weights) are not bundled in the repository or packages and retain their upstream licenses (`Apache-2.0` / `MIT`; see [docs/MODEL_SOURCE.md](docs/MODEL_SOURCE.md)).
- **Trademarks:** The `BRT™` trademark is not licensed under GPLv3 (Section 7(e)).

**English** · [Читать на русском (README.ru.md)](README.ru.md)
