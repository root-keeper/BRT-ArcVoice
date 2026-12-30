# BRT ArcVoice

> **v4 development in progress:** ArcVoice v4 (single Rust binary with GTK4/Relm4, native TinyASR CPU fallback, OpenVINO on-demand runtime, and GigaAM v3 E2E) is under active planning and development — see [docs/v4_features.md](docs/v4_features.md). The v3.0.0 Linux Python/Qt implementation has been archived under `legacy/v3/`.

ArcVoice turns speech into text on a local Intel GPU. After KDE shortcut setup, press **Ctrl+Alt+S** to start a recording and press it again to transcribe. The result can go to the Wayland clipboard or directly into the focused application. The window and tray both support recording and model switching. Use the window for downloads and settings.

The Linux implementation targets KDE Plasma 6 on Wayland with PipeWire. It was verified on Debian forky (Debian 14 development branch) with an Intel Arc B580. Recognition requires an OpenVINO GPU. There is no automatic CPU fallback.

## Platform support policy

**Linux is the only officially supported platform for BRT™ ArcVoice.**

Windows is **not** on the project roadmap. There are no plans to maintain Windows, fix Windows-specific issues, provide functional parity with Linux, publish regular Windows builds, or release a Windows V3 port. Historical Windows scripts retained in this repository are labeled:

**Experimental / Unsupported — provided as is.**

Other Linux desktops, macOS and other GPU configurations are untested. See [Linux packaging requirements](docs/PACKAGING.md) for runtime dependencies and acceptance tests.

## Install from Linux packages

Pre-built Linux packages (Debian 13 Trixie amd64 DEB, Debian 14 Forky testing amd64 DEB, Fedora 45 x86_64 RPM, and a portable Linux x86_64 `.tar.gz`) are built with BRT-Build. Each package bundles CPython 3.14.10, PySide6 Essentials 6.12.0, OpenVINO 2026.4.1 and the other Linux runtime wheels from `uv.lock`. Model weights, GPU drivers, user settings and tokens are excluded.

- Debian 13/14: `sudo dpkg -i brt-arcvoice_3.0.0_debian-*.deb` (then `apt-get -f install` if runtime dependencies are missing).
- Fedora 45: `sudo dnf install ./brt-arcvoice-3.0.0-1.fedora-45.x86_64.rpm`.
- Portable: extract the archive and run `./arc-voice`.

After package installation, the commands are `arc-voice` and `arc-voice-toggle`. KDE shortcut registration (`Ctrl+Alt+S`) and autostart are opt-in and are not executed by package maintainer scripts:

```sh
/usr/lib/brt-arcvoice/kde-setup.sh
```

See `packaging/HOST-REQUIREMENTS.txt` for host runtime requirements (Intel OpenCL runtime, PipeWire, `/dev/uinput`).

## Install from source on Linux

You need Python 3.14, [uv](https://docs.astral.sh/uv/), Git, an active PipeWire session with the PulseAudio compatibility service, and an Intel GPU compute runtime compatible with your GPU and OpenVINO. On Debian, typical package names include the following.

```sh
sudo apt install git pipewire-bin pipewire-pulse pulseaudio-utils wl-clipboard \
  intel-opencl-icd libgl1 libegl1 libxkbcommon0 libxcb-cursor0 \
  libglib2.0-bin desktop-file-utils
```

Check driver availability for your distribution and card. KDE shortcut setup also uses `kwriteconfig6`, `kbuildsycoca6` and KGlobalAccel. Desktop notifications use `notify-send` when available.

```sh
git clone https://github.com/root-keeper/BRT-ArcVoice.git
cd BRT-ArcVoice
uv sync --locked
uv run --locked python -c 'import openvino as ov; print(ov.Core().available_devices)'
./scripts/launch_linux.sh
```

Look for `GPU` or a numbered GPU in the device list. If it is missing, check the Intel compute runtime and your access to the render node under `/dev/dri`. The app shows the device name reported by OpenVINO. VRAM reporting is best effort and depends on Linux DRM fdinfo.

### Optional KDE integration

Once the application runs, review and run `bash scripts/install_linux.sh` as your desktop user. The installer writes menu and autostart entries, creates a helper symlink under `~/.local/bin`, replaces the previous ArcVoice shortcut registration and assigns Ctrl+Alt+S. It may restart the user shortcut service. Check for shortcut conflicts first. Keep the checkout in place or rerun the installer after moving it.

Closing the window hides it. Use **Quit** to release the pipeline and exit. Toggle login startup in the window. To diagnose a shortcut, run `python3 src/arc_voice_toggle.py` while the app is ready. If the app is stopped the helper starts it first. Wait until it is ready before recording.

Auto-paste requires write access to `/dev/uinput`, which allows virtual keyboard input. Prefer a narrowly scoped device access policy. Without this access, use **Copy only** and paste manually. Normal paste sends Ctrl+V. Terminal mode sends Ctrl+Shift+V. Keep the intended destination focused until recognition finishes.

## Models

Open **Models…** to see sizes, installation state and the Hugging Face source. Choose **Download / resume** to start a transfer. Cancel keeps partial data for the next attempt. **Open folder** verifies a local snapshot in place. Select the directory containing `config.json` and the OpenVINO graphs. No local export is required.

| Model | Audio / decoder weights | Approximate size | Availability |
| --- | --- | ---: | --- |
| [Whisper Large-v3 Turbo](https://huggingface.co/OpenVINO/whisper-large-v3-turbo-fp16-ov) | FP16 / FP16 | 1.52 GiB | Download or local |
| [FqU Qwen3-ASR 1.7B](https://huggingface.co/FqU/Qwen3-ASR-1.7B-OpenVINO-FP16-INT8) | FP16 / INT8 asymmetric | 2.22 GiB | Default Qwen source or local import |
| Earlier circulus Qwen3-ASR 1.7B | INT8 / INT8 | 1.92 GiB | Existing installation or local import |

**Qwen download status.** `snapshots.json` pins `FqU/Qwen3-ASR-1.7B-OpenVINO-FP16-INT8` to commit `a99850c0b1778aa3bc8172d389f17ad4a22a9fef` (snapshot ID `fp16-int8-bb0740b326c4a687`). All 17 runtime files match the remote tree and published `SHA256SUMS`. End-to-end HTTPS download, cancellation, resume, SHA-256 verification and Intel Arc B580 GPU inference have been verified.

If a download is interrupted, drops out, or encounters an HTTP 416 / oversized / corrupted partial file, click **Download / resume** again to recover automatically. If an already-installed managed model is missing files or fails checksum verification, **Download / resume** repairs it in place while preserving unrelated user files. **Delete partial download** removes incomplete `.partial` files without manual directory cleanup. Deleting an active managed model releases the OpenVINO pipeline before unlinking files.

The two Qwen builds have different weights. Select one Qwen folder at a time. The manager accepts the snapshots listed in [MODEL_SOURCE.md](docs/MODEL_SOURCE.md). Generic Transformers, ONNX, GGUF and other OpenVINO exports are unsupported. Weights and compiled caches are excluded from the application.

Allow several extra GiB for OpenVINO caches. Loading verifies files and the first run compiles GPU kernels. Switch models from the window or tray after processing finishes. The previous pipeline is released first. GPU driver allocations can remain resident.

Choose Russian, English or automatic language detection. Qwen accepts a short context such as `OpenVINO, PipeWire, KDE Plasma` to guide spelling. Context is a hint and does not guarantee exact replacements. The interface follows the system locale, using Russian for Russian locales and English otherwise.

## Recording and privacy

The default microphone follows PipeWire. Select a specific source in the window to override it. Restart after connecting a new device to refresh the list. Use `pactl list short sources` to check availability. Clips shorter than 300 ms and very quiet audio are discarded.

Inference runs locally after model installation. Audio is buffered in memory. Transcripts are displayed in the window and copied to the clipboard, where clipboard managers may retain them. The context and local paths are stored in plain text. Downloading a model contacts Hugging Face.

## Files and architecture

| Default path | Purpose |
| --- | --- |
| `~/.config/arcvoice/config_v3.json` | Selected paths, model, language, context, microphone and paste mode |
| `~/.local/share/arcvoice/models/` | Snapshot-specific managed snapshots and partial downloads |
| `~/.cache/arcvoice/{whisper,qwen3}/` | Separate OpenVINO compilation caches |
| `~/.cache/arcvoice/arc_voice_linux.log` | Diagnostics and timing |
| `$XDG_RUNTIME_DIR/arc_voice.sock` | Local single-user control socket |

The app honors `XDG_CONFIG_HOME`, `XDG_DATA_HOME`, `XDG_CACHE_HOME` and `XDG_RUNTIME_DIR`. Existing project-local `config_v3.json` is read on first use. The legacy directories `models/whisper-large-v3-turbo-fp16-ov` and `models/qwen3-asr-1.7b-int8-ov` remain discoverable in the checkout or under `$XDG_DATA_HOME/arcvoice/`. **Delete download** requires confirmation and only removes manager-owned snapshot files. Imported folders and compilation caches are preserved.

- `src/arc_voice_linux.py` owns the Qt event loop, tray, Unix socket, worker threads and GPU pipeline. PipeWire supplies mono 16 kHz float32 samples through `pw-record`. The output path uses `wl-copy` and optionally uinput.
- `src/arc_voice_toggle.py` sends the toggle command without importing Qt or OpenVINO.
- `src/model_dialog.py` coordinates asynchronous import and download. `src/model_store.py` checks the pinned manifest in `src/snapshots.json`, resumes transfers with HTTP ranges and publishes verified directories by rename.

Run `QT_QPA_PLATFORM=offscreen uv run --locked python -m unittest discover -v -s tests -p "test_*.py"` for offline model-store and lifecycle tests (25 tests). Hardware checks require a real desktop, GPU and microphone. Verify both models, both switching controls and paste into an empty editor before relying on dictation.

## Licensing

BRT™ ArcVoice is free software licensed under the **GNU General Public License v3.0 or later (`GPL-3.0-or-later`)** — see [LICENSE](LICENSE), [NOTICE](NOTICE), and [CORRESPONDING-SOURCE.txt](CORRESPONDING-SOURCE.txt).

Pre-built Linux binary packages (Debian DEB, Fedora RPM, and portable `.tar.gz`) bundle PySide6 Essentials / shiboken6 / Qt 6.12.0 (`LGPL-3.0-only OR GPL-2.0-only OR GPL-3.0-only`, with certain Qt submodules under `GPL-3.0-only`). Combined Linux binary distributions are conveyed under **GNU GPL version 3 (`GPL-3.0`)**. Unused CPython `_dbm.so` (Oracle Berkeley DB 6.0.19, `AGPL-3.0`) is stripped from Linux packages. See [LICENSE_AUDIT.md](docs/LICENSE_AUDIT.md) for the full compatibility audit and bundled third-party notices.

Third-party ASR models are **not** bundled and are **not** relicensed under GPL: Whisper Large-v3 Turbo FP16 is under MIT, and Qwen3-ASR 1.7B is under Apache-2.0. Consult [MODEL_SOURCE.md](docs/MODEL_SOURCE.md) and the linked model cards before redistribution. The `BRT™` trademark is not granted by GPLv3 (Section 7(e)).
