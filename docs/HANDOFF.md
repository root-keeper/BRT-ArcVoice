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
- **Not started yet:**
  - **Phase 1** (Rust project scaffold, `third_party/tinyasr/` vendoring, `AsrBackend` implementations, audio/VAD/Wayland/downloader). Do **not** begin coding until owner says to start Phase 1.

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

### Exact First Step When Starting Phase 1
1. Copy `src/`, `Cargo.toml`, and `LICENSE` (~764 KB total, **no `models/`**) from the verified `tinyasr` commit `c2e03f2` into `third_party/tinyasr/`, then remove the 3.3 GB `tinyasr` git cache in `/home/fqu/.cache/arcvoice-v4-spike/cargo-home/git/`.
2. Scaffold root `Cargo.toml` (`openvino = "0.11.2"`, `openvino-genai = "0.11.2"` with `runtime-linking`, `tinyasr = { path = "third_party/tinyasr" }`) and `src/asr/` (`AsrBackend` trait + `TinyAsrBackend`, `WhisperOpenVinoBackend`, `GigaAmOpenVinoBackend` with pure-Rust HTK log-mel + SentencePiece decoder).
3. Run the Phase 1 GigaAM multi-length test (1 s / 5 s / 11 s / 20 s / >30 s VAD chunking) and GPU switching stress test (`Whisper ↔ GigaAM`, including cold-compile isolation).
