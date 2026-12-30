# BRT™ ArcVoice v4 — Session Handoff Document

Use this document to resume ArcVoice v4 work in a new chat/session without losing context.

---

## 1. Current Project Status (2026-12-30)

- **Completed:**
  - All v4 product, model, GUI, and packaging decisions are finalized ([docs/v4_features.md](v4_features.md), [docs/ARCHITECTURE.md](ARCHITECTURE.md)).
  - Superseded v3 Python/Qt/packaging files are archived under `legacy/v3/` (commit `1acec95` on `main`; Windows legacy scripts in `legacy/` untouched).
  - **Phase 0 hardware & Rust verification is complete** (`docs/v4_features.md` §7.1):
    - `Telegram TinyASR` (`en-ru-uk`, native Rust CPU AVX2): batch 28–41× RT, live 2.4× RT, 57–116 MiB RSS.
    - `Whisper Large-v3 Turbo` (`openvino-genai 0.11.2` `dlopen`, Intel Arc B580): cold `9.55s`, warm `0.59s`, RU `0.244s`, EN `0.155s`.
    - `GigaAM-v3 e2e_rnnt` (own FP16 OpenVINO IR export, `openvino 0.11.2` `dlopen`, Intel Arc B580): exact PyTorch match, warm `0.34s`, encoder `9.2 ms`, total **`78.5 ms` (143× RT)**.
    - Trimmed OpenVINO GenAI `2026.5.1.0` runtime measured at **`38 MiB` `.tar.zst` / `47 MiB` `.tar.gz`** (`144 MiB` unpacked).
  - Full documentation suite written before Phase 1 code begins (`AGENTS.md`, `docs/ARCHITECTURE.md`, `docs/MODEL_SOURCE.md`, `docs/ROADMAP.md`, `docs/HANDOFF.md`, `docs/v4_features.md`).
  - **Phase 1 (Rust core engine, backends & regression suite) is complete** (`docs/ROADMAP.md`):
    - Vendored `third_party/tinyasr/` (832 KiB, API v10, Apache-2.0, zero `models/`); reclaimed 3.3 GiB git cache.
    - Root `arc-voice` crate (`Cargo.toml`, `GPL-3.0-or-later`, release binary `6.4 MiB`) implementing `config`, `logging`, `ipc`, `audio/{capture,vad,chimes,file_decode}`, `postprocess/dictionary`, `wayland/{clipboard,uinput}`, `asr/{mod,openvino_rt,tinyasr_backend,whisper_backend,gigaam_backend}`, `store/{mod,downloader,hf_catalog}`, and headless CLI (`src/main.rs`).
    - Self-contained `RTLD_NOW | RTLD_GLOBAL` OpenVINO preloader works with `LD_LIBRARY_PATH` unset.
    - Offline regressions (`cargo test`): **19/19 passed** (0 warnings in `arc-voice`).
    - Hardware regressions (`hw_regression`, `env -u LD_LIBRARY_PATH`): **7/7 passed** (including `max_abs_diff = 0.000750` HTK log-mel, exact GigaAM-v3 match on 11.29s, 1s/5s/20s/35.9s chunked/silence, TinyASR batch/live/`tinylid`, Whisper Turbo without `LD_LIBRARY_PATH`, and **6/6 round-trips / 12 GPU switches `Whisper ↔ GigaAM` + `--precompile` with zero SIGSEGV**).
  - **Phase 2 (GTK4 + Relm4 `libadwaita 1.5+` GUI, HUD, Tray, Shortcuts & combined regressions) is complete** (`docs/ROADMAP.md`):
    - Added `build.rs` (dev-only rpath when `gtk4-layer-shell` lives outside `/usr/lib*`/`/lib*`), `src/history.rs`, `src/controller.rs`, `src/wayland/shortcuts.rs` (`ashpd 0.14` `GlobalShortcuts` + KDE Plasma 6 `Ctrl+Alt+S` + autostart), and `src/ui/{mod,i18n,tray,hud,dict_dialog,models_dialog,app}.rs`.
    - Extended `src/config.rs` (`HudPosition`, `ui_language`, `autostart`, backward-compatible with Phase 1 JSON) and updated `src/main.rs` (fast pre-GTK IPC exit + `--minimized` / `--smoke-gui`).
    - Combined offline regressions (`cargo test`): **36/36 passed** (19 Phase 1 + 8 extended Phase 1 + 9 Phase 2), zero warnings in `arc-voice`.
    - Combined hardware & live KDE Plasma 6 Wayland regressions (`hw_regression`, `env -u LD_LIBRARY_PATH`): **11/11 passed**, confirming `layer_shell=true`, `wl-copy` returning in `0.005s`, real PipeWire microphone names, automatic CPU fallback without OpenVINO (`fallback=true:model=tinyasr:en-ru-uk:state=ready:tinyasr:en-ru-uk:CPU`), GPU GigaAM startup with isolated `--precompile`, IPC `--status`/`--quit`, 6/6 GPU switches (zero SIGSEGV), and 3-engine `Controller` E2E with dictionary.
    - `--no-default-features` check passed (clean GNOME fallback build). Release binary: **`17 MiB` unstripped / `13 MiB` stripped**.
    - **Owner-verified live polish (`2026-12-30`):** fixed critical `wl-copy` piped-stderr daemon hang (`Stdio::null()` + `wait()`), fixed live Wayland auto-paste (**`Ctrl+V` verified working by owner on KDE Plasma 6 Wayland** via eager `/dev/uinput` init with `80 ms` settle + `70 ms` post-`wl-copy` delay + `300 ms` restore delay), resolved real PipeWire mic names from `pactl` `properties`, added 9-position HUD placement, added GUI **Models storage folder** picker (`custom_models_dir`), hid Download buttons on installed runtime/models, added `ComboRow` hover tooltips + installed-only model dropdown + hero spinner + grey literal/regex dictionary placeholders, and immediate tray/HUD/dialog UI language switching with restart toast for the main window.
  - **Phase 3 (live streaming during active speech, Batch-only idle GPU VRAM unload & parallel load-on-record) is complete** (`docs/ROADMAP.md`):
    - Added shared VAD + sliding-window LocalAgreement streaming adapter (`src/asr/live_window.rs`, `SileroVad::chunk_probability`), `TinyASR` live `tinylid` auto-detect + `Event::Replace` deduplication (`src/asr/tinyasr_backend.rs`), and opt-in experimental live streaming for `GigaAM-v3 E2E` (`src/asr/gigaam_backend.rs`) and `Whisper Large-v3 Turbo` (`src/asr/whisper_backend.rs`; `Whisper Large-v3` remains Batch-only).
    - Upgraded `src/controller.rs` with `AudioCaptureHandle` / `CaptureFactory`, dedicated `"arcvoice-live-stream"` worker (live `PartialText` + commit-chunk paste **during active speech**, smart spacing via `format_live_chunk`, single session clipboard save/restore, clean cancel), `EngineState::Standby` Batch-only idle VRAM unload (exempt in Real-Time/CPU/0), auto-reload on Batch→RealTime switch, and parallel warm-load while recording / decoding audio files.
    - Updated `src/ui/hud.rs` (`update_partial`), `src/ui/i18n.rs` (replaced all Phase 2 placeholder strings in EN/RU + `lbl_status_standby`), `src/ui/app.rs` (`Standby` state handling + accurate mode subtitles), and `src/main.rs` (`--transcribe ... --live`).
    - Combined offline regressions (`cargo test`): **52/52 passed** (27 Phase 1 + 9 Phase 2 + 12 Phase 3 `regression_phase3_streaming_and_vram` + 4 whole-app `integration_full_app`), zero warnings in `arc-voice`.
    - Combined hardware & live KDE Plasma 6 Wayland regressions (`hw_regression`, `env -u LD_LIBRARY_PATH`): **17/17 passed** (all 11 Phase 1/2 + 6 Phase 3 tests incl. `hw_phase3_gpu_worker_releases_100_percent_vram`: `Whisper Turbo` `1786.8 MiB → 0.0 MiB`, `GigaAM-v3` `652.8 MiB → 0.0 MiB` after worker exit).
    - **Owner live-test fixes (`2026-12-30`):** added isolated `--gpu-worker` subprocess (`src/asr/gpu_worker.rs`), `1.5 s` UI switch debounce + `12 s` delayed GPU unload on GPU→`TinyASR` switch, optional `keep_tinyasr_preloaded` hot-standby CPU fallback (`~75–130 MiB` peak RSS), monotonic `align_uncommitted_start` fix for `GigaAM-v3` live repetition, 100-language native-script searchable picker (`src/languages.rs`: 99 Whisper + `yue`), Settings redirect/highlight on unenabled GPU Real-Time, `"Don't show again"` dialogs for `GigaAM-v3` live and Real-Time VAD auto-stop, VAD pause in seconds (`1.0–30.0 s`, step `0.5 s`, default `6.0 s`), `docs/v4.1_features.md`, and contributor guide in `AGENTS.md`.
  - **Phase 4 (cross-distro Podman packaging, trimmed OpenVINO runtime & acceptance tests) is complete** (`docs/ROADMAP.md`):
    - Built in Snapper-safe `/home/fqu/.cache/arcvoice-v4-spike/dist-v4/` with strict `--memory=4500m` & `CARGO_BUILD_JOBS=2`:
      - `brt-arcvoice_4.0.0_ubuntu24.04_amd64.deb` (`3.6 MiB`, private MIT `gtk4-layer-shell v1.0.4`)
      - `brt-arcvoice_4.0.0_debian13_amd64.deb` (`3.6 MiB`)
      - `brt-arcvoice-4.0.0-1.fc42.x86_64.rpm` (`3.9 MiB`)
      - `BRT-ArcVoice-4.0.0-x86_64.AppImage` (`27 MiB`, Ubuntu 24.04 `glibc 2.39` base) + `brt-arcvoice-4.0.0-linux-x86_64.tar.gz` (`5.1 MiB`)
      - `packaging/PKGBUILD` (Arch Linux / AUR-ready)
      - `openvino-genai-2026.5.1.0-linux-x86_64-trimmed.tar.zst` (`34 MiB`) & `.tar.gz` (`46 MiB`, `patchelf --set-rpath '$ORIGIN'` + Intel notices) + `SHA256SUMS`
    - Passed `packaging/audit_packages.py`, container install tests (`ubuntu:24.04`, `debian:trixie`, `fedora:42`), live host trimmed-OpenVINO tests (`whisper-turbo` & `gigaam-v3` without `LD_LIBRARY_PATH`), and live cross-distro **AppImage** `--smoke-gui` on Debian 14 KDE Plasma 6 Wayland + Intel Arc B580 (`layer_shell=true:fallback=false:model=gigaam-v3:state=ready:gigaam-v3:Intel GPU`).
- **Pending owner review:**
  - Owner approval for local `git commit`, `git push`, GitHub Release upload (packages + trimmed OpenVINO runtime asset), and `v4.0.0` tag.
  - Future minor release backlog tracked in [docs/v4.1_features.md](v4.1_features.md).

---

## 2. Git State & Guardrails

- **Current branch:** `main` (local commits ahead of `origin/main`, tag `v3.0.0` is on `0b5d77c`).
- **Strict rule:** **Do NOT run `git push`** until the project owner explicitly approves.
- **Gitignored local files:** `GEMINI.md` (local agent auto-context), `.venv/` (old v3 venv), `/target/`.
- **Do not touch:** anything inside `legacy/` (historical Windows files) or `legacy/v3/` (archived v3 Linux app).

---

## 3. Owner Host Environment & Snapper-Safe Paths

- **Host:** Debian 14 (forky) x86-64, KDE Plasma 6 Wayland, Intel Arc B580 (12 GB VRAM), Intel Core i5-10400F (AVX2), 15 GiB RAM, `rustc 1.99.1`, `cargo 1.99.1`, `uv 0.13.10`, `ffmpeg 9.1`, `pw-record`.
- **Snapper safety rule (CRITICAL):** `/home` is snapshotted by Btrfs/Snapper, while `/home/fqu/AI-Models` and `/home/fqu/.cache` are excluded subvolumes. Never write models, OpenVINO runtimes, Hugging Face caches, or large Cargo caches into `~/.local/` or inside the repo during dev/tests.

### Existing Local Artifacts Ready for Reuse
| Path | Contents | Status |
| --- | --- | --- |
| `/home/fqu/AI-Models/speech/whisper-large-v3-turbo-fp16-ov/` | Official Whisper Large-v3 Turbo FP16 (`1.6 GiB`) | Read-only, verified |
| `/home/fqu/AI-Models/speech/gigaam-v3-e2e-rnnt-ov/` | Own FP16 OpenVINO IR export (`428 MiB`, `README.md`, `LICENSE`, `config.json`, `tokenizer.model`, `export_metadata.json`, `SHA256SUMS`) | Verified & published at [FqU/GigaAM-v3-E2E-RNNT-OpenVINO-FP16](https://huggingface.co/FqU/GigaAM-v3-E2E-RNNT-OpenVINO-FP16) (`6391ced2edf81573ea7c79c30769865632e35f37`) |
| `/home/fqu/AI-Models/speech/tinyasr/` | `en-ru-uk.tzf`, `silero_vad.onnx`, `tinylid.bin`, `tinypar.tpar` + `.gz` + `SHA256SUMS` (`82 MiB`) | Verified |
| `/home/fqu/.cache/arcvoice-v4-spike/openvino/openvino_genai_ubuntu24_2026.5.1.0_x86_64/` | Official OpenVINO GenAI 2026.5.1.0 C/C++ runtime | Verified (`LD_LIBRARY_PATH` needed unless patched with `patchelf $ORIGIN`) |
| `/home/fqu/.cache/arcvoice-v4-spike/audio/` | `ru_sample.wav` (`11.29s`), `en_sample.wav` (`11.00s`) | Verified 16 kHz mono WAV |
| `/home/fqu/.cache/arcvoice-v4-spike/cargo-home/git/checkouts/tinyasr-6fa7f24e06d24eb0/c2e03f2/` | Local checkout of `dkaraush/tinyasr` (`src/` is 764 KB, 20 files, API v10) | Ready to copy into `third_party/tinyasr/` in Phase 1 (then clean the 3.3 GB git cache!) |
| `/home/fqu/.cache/arcvoice-v4-spike/rust-spike/` | Working Phase 0 spike code & `2.4 MiB` release binary | Reference for `openvino`/`openvino-genai`/`tinyasr` API usage |
| `/home/fqu/.cache/arcvoice-v4-spike/layer-shell-sysroot/` | Extracted `libgtk4-layer-shell0` + `libgtk4-layer-shell-dev` (`1.3.0-1+b1`) | Snapper-safe dev sysroot (no root); optional `sudo apt install libgtk4-layer-shell-dev` for system-wide builds |

---

## 4. Pending Owner Actions & Exact Next Step

### Pending from Owner (when convenient)
1. *(Later, in Phase 4)* Publish the trimmed `patchelf`-patched OpenVINO GenAI `2026.5.1.0` runtime archive (~38 MiB `.tar.zst` / ~47 MiB `.tar.gz`) as a dedicated GitHub Release asset with `SHA256SUMS` and Intel license files.

### Regression Test Commands (Snapper-safe)
```bash
# Combined Phase 1 + Phase 2 + Phase 3 + Full-App offline regression suite (48 tests; zero network, zero GPU)
PKG_CONFIG_PATH=/home/fqu/.cache/arcvoice-v4-spike/layer-shell-sysroot/usr/lib/x86_64-linux-gnu/pkgconfig \
CARGO_HOME=/home/fqu/.cache/arcvoice-v4-spike/cargo-home \
CARGO_TARGET_DIR=/home/fqu/.cache/arcvoice-v4-spike/v4-target \
cargo test

# Combined Phase 1 + Phase 2 + Phase 3 hardware & live Wayland suite (16 tests; proves dlopen without LD_LIBRARY_PATH)
env -u LD_LIBRARY_PATH \
PKG_CONFIG_PATH=/home/fqu/.cache/arcvoice-v4-spike/layer-shell-sysroot/usr/lib/x86_64-linux-gnu/pkgconfig \
CARGO_HOME=/home/fqu/.cache/arcvoice-v4-spike/cargo-home \
CARGO_TARGET_DIR=/home/fqu/.cache/arcvoice-v4-spike/v4-target \
cargo test --release --test hw_regression -- --ignored --test-threads=1 --nocapture

# GNOME / no layer-shell fallback compile check
CARGO_HOME=/home/fqu/.cache/arcvoice-v4-spike/cargo-home \
CARGO_TARGET_DIR=/home/fqu/.cache/arcvoice-v4-spike/v4-target \
cargo check --no-default-features
```

### Exact Next Steps (Release Sign-Off)
1. Review built artifacts in `/home/fqu/.cache/arcvoice-v4-spike/dist-v4/` (all SHA-256 verified in `SHA256SUMS`).
2. Once owner approves: commit Phase 2–4 changes locally on `main`, optionally tag `v4.0.0`, push to GitHub, and publish the release assets (packages + trimmed OpenVINO GenAI `2026.5.1.0` archive).
