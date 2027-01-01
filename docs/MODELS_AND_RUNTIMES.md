# BRT™ ArcVoice — Local & Upstream Models and Runtimes Inventory

**Audit Date:** 2027-01-01
**Authoritative Provenance & Full SHA-256 Tables:** [`docs/MODEL_SOURCE.md`](MODEL_SOURCE.md)

This document maps every ASR model, VAD model, and OpenVINO runtime copy discovered on the development host, distinguishing active v4.0 assets, v4.1 development assets, legacy v3 artifacts, duplicates, and re-downloadability. It complements [`docs/MODEL_SOURCE.md`](MODEL_SOURCE.md) without duplicating its per-file SHA-256 tables.

**Policy reminder:** Model weights and OpenVINO binaries are never committed to Git or bundled into application packages.

---

## 1. Model Inventory Matrix

| Model & Architecture | Actual Format | Runtime Used | Local Path(s) | Disk Size | Download Source (Pinned Rev) | Re-downloadable? | Modified / Custom? | Duplicate Status | Used in v4.0 / v4.1? |
| --- | --- | --- | --- | ---: | --- | --- | --- | --- | --- |
| **Whisper Large-v3 Turbo (FP16)**<br>Whisper enc-dec (4 dec layers) | OpenVINO IR FP16 (`.xml`/`.bin` + HF tokenizer) | `openvino-genai` (`WhisperPipeline`) | `~/AI-Models/speech/whisper-large-v3-turbo-fp16-ov` | `1.6 GiB` | `OpenVINO/whisper-large-v3-turbo-fp16-ov` (`0250c28d...`, MIT) | Yes (HF) | No (read-only upstream IR) | Single weight tree; symlinked from `~/.local/share/arcvoice-v3.bak/models/` and `~/Проекты/ArcVoice/models/`. | **v4.0:** Yes (Batch + exp. Live)<br>**v4.1:** Yes (Batch + exp. Live) |
| **Whisper Large-v3 (FP16, full)**<br>Whisper enc-dec (32 dec layers) | OpenVINO IR FP16 (`.xml`/`.bin` + HF tokenizer) | `openvino-genai` (`WhisperPipeline`) | `~/AI-Models/arcvoice-v4.1-dev/gui/large/data/arcvoice/models/whisper-v3-220761e60602a5ca694c409d5f424563b75d6820` | `2.9 GiB` (`3.10 GB`) | `OpenVINO/whisper-large-v3-fp16-ov` (`220761e6...`, Apache-2.0) | Yes (HF) | No (verified 19-file HF snapshot + receipt) | **Unique local copy** (not in `~/AI-Models/speech/`). Preserve or relocate before pruning `gui/` profiles. | **v4.0:** Supported (Batch)<br>**v4.1:** Yes (Batch verified; Live planned in Stage 4) |
| **GigaAM-v3 E2E (`e2e_rnnt`, FP16)**<br>Conformer encoder + RNN-T pred/joint | OpenVINO IR FP16 (`.xml`/`.bin` + SentencePiece `tokenizer.model`) | Core `openvino` (`ov::Core`) | `~/AI-Models/speech/gigaam-v3-e2e-rnnt-ov` | `428 MiB` | `FqU/GigaAM-v3-E2E-RNNT-OpenVINO-FP16` (`6391ced2...`, MIT; exported from `ai-sage/GigaAM-v3` `7655ad71...`) | Yes (public owner HF repo; local export scripts also in `~/.cache/arcvoice-v4-spike/gigaam-export/`) | **Custom FP16 IR export** (on-disk files read-only; v4.1 applies in-memory attention-mask rewrite for the pinned encoder XML hash). | Single canonical weight tree. Small diagnostic probe IR at `~/AI-Models/arcvoice-v4.1-dev/probe/gigaam-masked/` (`1.8 MiB`). | **v4.0:** Yes (Batch + exp. Live)<br>**v4.1:** Yes (Batch + exp. Live + Stage 4 opt.) |
| **Telegram TinyASR (`en-ru-uk`)**<br>Zapformer acoustic + `tinylid` + `tinypar` | Native quantized binary (`.tzf`, `.bin`, `.tpar` + `.gz`) | Vendored pure-Rust `tinyasr` (CPU SIMD) | 1. `~/AI-Models/speech/tinyasr` (`82 MiB`, `.gz` + raw)<br>2. `~/.local/share/arcvoice/models/tinyasr` (`45 MiB`, active v4.0)<br>3. `~/AI-Models/arcvoice-v4.1-dev/gui/{cpu1,cpu2,cpu3,j1cpu}/data/arcvoice/models/tinyasr` (`44 MiB` x 4) | `82 MiB` ref + `45 MiB` active + `176 MiB` test profiles | `TelegramMessenger/TinyASR` (`0b8ad96c...`, Apache-2.0) | Yes (HF, 38 independent packs) | No (upstream pinned pack) | **Duplicated across 4 dev test profiles** (`cpu1`–`cpu3`, `j1cpu`). Active host v4.0 copy and `~/AI-Models/speech/tinyasr` should be preserved. | **v4.0:** Yes (CPU primary + native Live)<br>**v4.1:** Yes (CPU primary + native Live) |
| **Silero VAD (`silero_vad.onnx`)**<br>Voice Activity Detector | ONNX (`.onnx` + `.gz`) | `tinyasr` / ONNX VAD | 1. `~/AI-Models/speech/tinyasr/silero_vad.onnx` (`2.2 MiB`, SHA-256 `f6f4407b...`)<br>2. `~/.local/share/arcvoice/models/tinyasr/silero_vad.onnx` (`2.2 MiB`, active v4.0)<br>3. `~/AI-Models/speech/silero_vad-telegram.onnx` (`2.3 MiB`, SHA-256 `1a153a22...`) | `2.2 MiB` (+ `2.3 MiB` distinct standalone file) | `TelegramMessenger/TinyASR` (`0b8ad96c...`, MIT) | Yes (for `tinyasr/silero_vad.onnx`); standalone `silero_vad-telegram.onnx` provenance unverified | No | **Warning:** `silero_vad-telegram.onnx` (`1a153a22...`) is **not** byte-identical to `tinyasr/silero_vad.onnx` (`f6f4407b...`). Keep both until verified. | **v4.0:** Yes (trim/auto-stop)<br>**v4.1:** Yes (+ Stage 4 continuous listening) |
| **Qwen3-ASR 1.7B (Legacy v3)**<br>Qwen3-ASR mixed FP16/INT8 | OpenVINO IR | Legacy Python `openvino-genai` (v3 only) | `~/.gemini/antigravity/brain/fc4a1176-7a59-45e3-b0a7-f2a51cc402fc/scratch/qa_isolated/data/arcvoice/models/qwen3-fp16-int8-bb0740b326c4a687` | `2.3 GiB` | `FqU/Qwen3-ASR-1.7B-OpenVINO-FP16-INT8` (`a99850c0...`, Apache-2.0) | Yes (HF) | Custom v3 mixed-precision OpenVINO export | **Only local copy on disk** (inside v3 QA scratch). Do not delete blindly without owner confirmation. | **v4.0:** No (retired)<br>**v4.1:** No (explicitly excluded) |
| **Faster-Whisper Base** *(HF cache)*<br>Whisper Base | CTranslate2 / HF hub cache | Not used by ArcVoice v4 | `~/.cache/huggingface/hub/models--Systran--faster-whisper-base` (`blobs/` `139 MiB`) | `142 MiB` | `Systran/faster-whisper-base` | Yes (HF) | No | None | **v4.0:** No<br>**v4.1:** No (shared HF cache; do not auto-delete) |
| **NVIDIA Parakeet TDT 0.6B v3** | Not downloaded | Planned `v4.2.0` | None | `0 B` | `nvidia/parakeet-tdt-0.6b-v3` (TBD) | N/A | N/A | None | **v4.0:** No<br>**v4.1:** Deferred to `v4.2.0` |

**Explicitly excluded non-ArcVoice models in `~/AI-Models/`:** `~/AI-Models/openvino/wemm-3b-ov-all` (`6.2 GiB`), `~/AI-Models/gguf/` (`5.9 GiB`), and `~/AI-Models/translation/` (`79 MiB`) belong to other projects and are strictly out of scope.

---

## 2. OpenVINO GenAI Runtime Inventory (`2026.5.1.0`)

| Runtime Artifact / Installation | Format & Variant | Local Path | Disk Size | Source & Digest Status | Duplicate / Role |
| --- | --- | --- | ---: | --- | --- |
| **Active host v4.0.0 runtime** | Official Intel nested layout (`.so` without `RUNPATH`) | `~/.local/share/arcvoice/runtime/openvino-2026.5.1.0` | `~393 MiB` | Official Intel `2026.5.1.0` archive (`Apache-2.0`) | **Active production install** used by installed `brt-arcvoice 4.0.0-1`. **Do not touch.** |
| **Official Intel archive + extracted copy** | `.tar.gz` (`137 MiB`) + extracted dir (`~393 MiB`) | `~/.cache/arcvoice-v4-spike/openvino/` | `530 MiB` | Official Intel URL; SHA-256 `82448ac2...` verified | Used by v4.1 runtime installer tests (`check-install`). Re-downloadable from Intel. |
| **Trimmed v4.0.0 release runtimes** | `patchelf` `RUNPATH=$ORIGIN` trimmed `.tar.zst` (`34 MiB`) + `.tar.gz` (`46 MiB`) | `~/.cache/arcvoice-v4-spike/dist-v4/openvino-genai-2026.5.1.0-linux-x86_64-trimmed.tar.{zst,gz}` | `80 MiB` (inside `122 MiB` `dist-v4`) | Published GitHub `v4.0.0` release assets; SHA-256 `10d23780...` / `b0af27a3...` verified | Reused read-only by local Podman packaging and `check-install`. Keep intact. |
| **Isolated v4.1 GUI test runtimes (x8)** | Extracted compact runtime (`~145 MiB` each) | `~/AI-Models/arcvoice-v4.1-dev/gui/{runtime1,recovery1,j1net,j1gpu,j1diag,gpu2,diag1,diag2}/data/arcvoice/runtime/openvino-2026.5.1.0-managed` | `~1.16 GiB` (`145 MiB` x 8) | Installed from loopback compact asset during Stage 1–3 tests | **7 redundant copies** (`gpu2` is the persisted profile referenced in `docs/HANDOFF.md`; the other 7 are completed test profiles). |

---

## 3. Compiled GPU Shader Caches (OpenVINO / Intel Arc B580)

Compiled `.cl_cache` / `.onednn.cl_cache` / `.blob` files are hardware- and driver-specific (`Intel Arc B580`, `intel-opencl-icd 26.27.39122.14-1`, `OpenVINO 2026.5.1.0`). They are **fully reproducible** by reloading the corresponding model on the GPU (cold compile takes seconds per model), and are not model weights:

| Cache Directory | Disk Size | Contents / Associated Version | Reproducible? |
| --- | ---: | --- | --- |
| `~/.cache/arcvoice-41/probe/legacy-ov` | `4.9 GiB` | Pre-AUD-014 unbounded `whisper-v3` (`2.9 GiB`), `whisper-turbo` (`1.6 GiB`), `gigaam-v3` (`456 MiB`) shader blobs | Yes (diagnostic comparison snapshot; superseded by AUD-014 compact caches) |
| `~/.cache/arcvoice-41/probe/cache-*`, `large-size`, `whisper-size` | `1.1 GiB` | AUD-012 / AUD-014 benchmark shader caches | Yes |
| `~/.cache/arcvoice-41/gui-cache` | `1.3 GiB` | Isolated Sway GUI shader/font/mesa caches for v4.1 tests | Yes (auto-rebuilt on next GUI test) |
| `~/.cache/arcvoice-v4-spike/ov_cache` | `4.4 GiB` | Phase 0/1 v4 spike OpenVINO shader caches (`gigaam_py`, `gigaam_rs`, `whisper_rs`, `phase1_hw`) | Yes |
| `~/.cache/arcvoice-v4-spike/cli_cache` + `gui_smoke_cache` | `2.9 GiB` | v4.0 CLI (`2.0 GiB`) and GUI smoke (`883 MiB`) shader caches | Yes |
| `~/.cache/arcvoice-v3.bak/{ov_cache,whisper,cache_linux}` | `5.9 GiB` | Legacy v3 (`whisper`, `cache_linux`, `1.6 GiB` each) + v4.0 pre-backup `ov_cache` (`2.8 GiB`, 1,136 files) | Yes (retained as v3/v4.0 backup; requires explicit approval before deletion) |
| `~/.gemini/antigravity/brain/fc4a1176-.../scratch/qa_isolated/{cache,nogpu_ru,nogpu_en}` | `7.3 GiB` | Legacy v3 QA shader caches (`qwen3` `2.3 GiB`, `whisper` `1.9 GiB`, `nogpu_ru`/`nogpu_en` `1.6 GiB` each) | Yes (legacy v3 QA artifacts; requires explicit approval before deletion) |

---

## 4. Preservation & Post-Phase-2 Status (2027-01-01)

- **Zero unique model weights deleted in Phase 2.** All canonical and unique weight trees remain verified on disk:
  - `~/AI-Models/speech/` (`2.1 GiB`: `whisper-large-v3-turbo-fp16-ov`, `gigaam-v3-e2e-rnnt-ov`, `tinyasr`, and both distinct Silero VAD files `silero_vad-telegram.onnx` `1a153a22...` and `tinyasr/silero_vad.onnx` `f6f4407b...`).
  - `~/AI-Models/arcvoice-v4.1-dev/gui/large/data/arcvoice/models/whisper-v3-220761e60602a5ca694c409d5f424563b75d6820` (`2.9 GiB`, sole local copy of full Whisper Large-v3 FP16).
  - `~/.gemini/antigravity/brain/fc4a1176-7a59-45e3-b0a7-f2a51cc402fc/scratch/qa_isolated/data/arcvoice/models/qwen3-fp16-int8-bb0740b326c4a687` (`2.3 GiB`, sole local copy of legacy v3 Qwen3-ASR 1.7B).
- **Redundant copies removed in Phase 2:** The 58 completed QA profiles under `~/AI-Models/arcvoice-v4.1-dev/gui/` (holding duplicated TinyASR packs and compact OpenVINO copies), the extracted duplicate `~/.cache/arcvoice-v4-spike/openvino/openvino_genai_ubuntu24_2026.5.1.0_x86_64`, and all obsolete OpenVINO `.cl_cache` GPU shader directories listed in Section 3 were removed. The official `.tar.gz` (`137 MiB`) and trimmed `dist-v4/` runtime archives (`80 MiB`) remain intact.
- **Unique export scripts preserved:** `~/.cache/arcvoice-v4-spike/gigaam-export/{export_gigaam.py,modeling_gigaam.py,ru_feats.npy,ru_feat_len.npy,rust_tokens.txt}` (`428 KiB`) remains intact.
- **Active v4.0.0 user profile preserved:** `~/.config/arcvoice/config_v4.json`, `~/.local/share/arcvoice/models/tinyasr`, and `~/.local/share/arcvoice/runtime/openvino-2026.5.1.0` are untouched so the installed `brt-arcvoice 4.0.0-1` application continues operating normally.
