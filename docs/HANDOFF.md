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
- **Not started yet:**
  - **Phase 2** (GTK4 + Relm4 `libadwaita 1.5+` GUI, `gtk4-layer-shell` HUD, `ksni` tray, `ashpd` `GlobalShortcuts`, Model Manager UI, Dictionary GUI editor).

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
| `/home/fqu/AI-Models/speech/gigaam-v3-e2e-rnnt-ov/` | Own FP16 OpenVINO IR export (`428 MiB`, `LICENSE`, `config.json`, `tokenizer.model`, `export_metadata.json`, `SHA256SUMS`) | Verified, **ready for owner upload to Hugging Face** |
| `/home/fqu/AI-Models/speech/tinyasr/` | `en-ru-uk.tzf`, `silero_vad.onnx`, `tinylid.bin`, `tinypar.tpar` + `.gz` + `SHA256SUMS` (`82 MiB`) | Verified |
| `/home/fqu/.cache/arcvoice-v4-spike/openvino/openvino_genai_ubuntu24_2026.5.1.0_x86_64/` | Official OpenVINO GenAI 2026.5.1.0 C/C++ runtime | Verified (`LD_LIBRARY_PATH` needed unless patched with `patchelf $ORIGIN`) |
| `/home/fqu/.cache/arcvoice-v4-spike/audio/` | `ru_sample.wav` (`11.29s`), `en_sample.wav` (`11.00s`) | Verified 16 kHz mono WAV |
| `/home/fqu/.cache/arcvoice-v4-spike/cargo-home/git/checkouts/tinyasr-6fa7f24e06d24eb0/c2e03f2/` | Local checkout of `dkaraush/tinyasr` (`src/` is 764 KB, 20 files, API v10) | Ready to copy into `third_party/tinyasr/` in Phase 1 (then clean the 3.3 GB git cache!) |
| `/home/fqu/.cache/arcvoice-v4-spike/rust-spike/` | Working Phase 0 spike code & `2.4 MiB` release binary | Reference for `openvino`/`openvino-genai`/`tinyasr` API usage |

---

## 4. Pending Owner Actions & Exact Next Step

### Pending from Owner (when convenient)
1. Upload `/home/fqu/AI-Models/speech/gigaam-v3-e2e-rnnt-ov/` to the owner's Hugging Face account (a HF Model Card `README.md` can be generated on request before upload), then update the repo URL + pinned commit SHA in [docs/MODEL_SOURCE.md](MODEL_SOURCE.md).
2. *(Later, in Phase 4)* Publish the trimmed `patchelf`-patched OpenVINO GenAI `2026.5.1.0` runtime archive (~38 MiB `.tar.zst` / ~47 MiB `.tar.gz`) as a dedicated GitHub Release asset with `SHA256SUMS` and Intel license files.

### Regression Test Commands (Snapper-safe)
```bash
# Offline regression suite (zero network, zero GPU)
CARGO_HOME=/home/fqu/.cache/arcvoice-v4-spike/cargo-home \
CARGO_TARGET_DIR=/home/fqu/.cache/arcvoice-v4-spike/v4-target \
cargo test

# Hardware & real-model regression suite (proves dlopen without LD_LIBRARY_PATH)
env -u LD_LIBRARY_PATH \
CARGO_HOME=/home/fqu/.cache/arcvoice-v4-spike/cargo-home \
CARGO_TARGET_DIR=/home/fqu/.cache/arcvoice-v4-spike/v4-target \
cargo test --release --test hw_regression -- --ignored --test-threads=1 --nocapture
```

### Exact First Step When Starting Phase 2
1. Add `gtk4`, `relm4`, `libadwaita` (`v1_5`), `ksni`, `gtk4-layer-shell`, and `ashpd` dependencies (checking host `-dev` packages first).
2. Implement `src/ui/` (`app.rs`, `hud.rs`, `tray.rs`, `models_dialog.rs`, `dict_dialog.rs`, `i18n.rs`) wired to the verified Phase 1 core library (`arc_voice`).
3. Re-run both offline and hardware regression suites after Phase 2 integration.
