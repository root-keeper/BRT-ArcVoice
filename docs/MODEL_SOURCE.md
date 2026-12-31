# BRT™ ArcVoice v4 — Model & Runtime Provenance

This document tracks all upstream repositories, pinned revisions, licenses, download URLs, and verified SHA-256 checksums for ArcVoice v4 models and the on-demand OpenVINO runtime.

**Licensing rule:** ASR model weights and OpenVINO runtime binaries are **never** bundled into the Git repository or application packages, and are **not** relicensed under `GPL-3.0-or-later`. Upstream licenses apply independently to every downloaded asset.

---

## 1. Quick Reference Table (v4)

| Model / Asset | Target Device | Live Mode | Approx. Size | License | Source Repository |
| --- | --- | --- | ---: | --- | --- |
| **Whisper Large-v3 Turbo (FP16)** *(Recommended)* | Intel Arc GPU | Experimental (opt-in) | `1.52 GiB` | `MIT` | [OpenVINO/whisper-large-v3-turbo-fp16-ov](https://huggingface.co/OpenVINO/whisper-large-v3-turbo-fp16-ov) |
| **Whisper Large-v3 (FP16)** *(Max accuracy)* | Intel Arc GPU | No (Batch only) | `~3.0 GiB` | `Apache-2.0` | [OpenVINO/whisper-large-v3-fp16-ov](https://huggingface.co/OpenVINO/whisper-large-v3-fp16-ov) |
| **GigaAM-v3 E2E (`e2e_rnnt`, FP16 IR)** | Intel Arc GPU / CPU | Experimental (opt-in) | `428 MiB` | `MIT` | [FqU/GigaAM-v3-E2E-RNNT-OpenVINO-FP16](https://huggingface.co/FqU/GigaAM-v3-E2E-RNNT-OpenVINO-FP16) (from [ai-sage/GigaAM-v3](https://huggingface.co/ai-sage/GigaAM-v3/tree/e2e_rnnt)) |
| **Telegram TinyASR** (38 independent packs, 75 langs) | CPU (Rust SIMD) | **Native (first-class)** | `~30–38 MiB` / pack | `Apache-2.0` (VAD: `MIT`) | [TelegramMessenger/TinyASR](https://huggingface.co/TelegramMessenger/TinyASR) |
| **OpenVINO GenAI C/C++ Runtime** (`2026.5.1.0`) | Intel Arc GPU / CPU | — | `33.4–45.7 MiB` compact (`136.2 MiB` official) | `Apache-2.0` | [Intel Archive](https://storage.openvinotoolkit.org/repositories/openvino_genai/packages/2026.5.1/linux/openvino_genai_ubuntu24_2026.5.1.0_x86_64.tar.gz) / [v4.0.0 runtime assets](https://github.com/root-keeper/BRT-ArcVoice/releases/tag/v4.0.0) |

---

## 2. Whisper Large-v3 Turbo FP16 (Recommended GPU Model)

- **Repository:** [OpenVINO/whisper-large-v3-turbo-fp16-ov](https://huggingface.co/OpenVINO/whisper-large-v3-turbo-fp16-ov)
- **Pinned revision:** `0250c28d68c7c10d6b5cb39707e876c0c66ab6f8`
- **Upstream base:** [openai/whisper-large-v3-turbo](https://huggingface.co/openai/whisper-large-v3-turbo)
- **License:** `MIT`
- **Engine:** `openvino-genai` Rust crate (`WhisperPipeline::with_properties`)
- **Local verified copy (owner host):** `/home/fqu/AI-Models/speech/whisper-large-v3-turbo-fp16-ov`
- **Manifest:** All 19 pinned file sizes & digests are preserved from v3 in `legacy/v3/src/snapshots.json` under `whisper`.

---

## 3. Whisper Large-v3 FP16 (Optional Non-Turbo GPU Model)

- **Repository:** [OpenVINO/whisper-large-v3-fp16-ov](https://huggingface.co/OpenVINO/whisper-large-v3-fp16-ov)
- **Checked revision (2026-12-30):** `220761e60602a5ca694c409d5f424563b75d6820`
- **Upstream base:** [openai/whisper-large-v3](https://huggingface.co/openai/whisper-large-v3)
- **License:** `Apache-2.0` (per Hugging Face model card)
- **Engine:** `openvino-genai` Rust crate (`WhisperPipeline::with_properties`, identical code path to Turbo)
- **Notes:** 32 decoder layers vs. 4 in Turbo — slower and larger, intended as an optional higher-accuracy batch model. The snapshot in `src/store/mod.rs` uses SHA-256 and Git blob IDs. The 4.1 development build verified all 19 files and transcribed Russian and English on Arc B580. Live and packaged acceptance remain separate checks.

---

## 4. GigaAM-v3 E2E (`e2e_rnnt`, OpenVINO IR FP16)

- **Upstream source:** [ai-sage/GigaAM-v3 (branch `e2e_rnnt`)](https://huggingface.co/ai-sage/GigaAM-v3/tree/e2e_rnnt)
  - **Pinned upstream commit:** `7655ad717f8122257385bb4b2f373db3697e8680`
  - **Upstream license:** `MIT`
- **Owner Hugging Face repository:** [FqU/GigaAM-v3-E2E-RNNT-OpenVINO-FP16](https://huggingface.co/FqU/GigaAM-v3-E2E-RNNT-OpenVINO-FP16)
  - **Pinned revision:** `6391ced2edf81573ea7c79c30769865632e35f37` (public, includes Model Card `README.md` and `SHA256SUMS`)
  - **Local verified copy (owner host):** `/home/fqu/AI-Models/speech/gigaam-v3-e2e-rnnt-ov/`
- **Export provenance:** Exported with `torch==2.6.0+cpu` (`model.to_onnx`) → `openvino==2026.5.1` (`ov.convert_model` + `ov.save_model(..., compress_to_fp16=True)`). Verified exact character-for-character match against PyTorch reference on Intel Arc B580 (both Python OpenVINO and pure-Rust `openvino 0.11.2`).
- **Engine:** Core `openvino` Rust crate (`ov::Core`, no `openvino-genai` required).
- **Verified files & SHA-256 (`428 MiB` total):**

| File | Role | SHA-256 |
| --- | --- | --- |
| `v3_e2e_rnnt_encoder.bin` | Conformer FP16 encoder weights (`~422 MiB`) | `461578cdcd74caacd743a53976fa38e275f0c3f76c77c0c998b042645222a12f` |
| `v3_e2e_rnnt_encoder.xml` | Conformer encoder IR (`encoded_len` output is `i32`) | `21906355b4cac67c42ed15e48639ef1bd99db7e3bf5046f1e3aae21b5b1f9a9f` |
| `v3_e2e_rnnt_decoder.bin` | RNN-T prediction network weights (`~2.2 MiB`) | `2c2ba6cc1e7e1263ed220a98151ea3f1c9423be776d8b3a63e59284112746a07` |
| `v3_e2e_rnnt_decoder.xml` | RNN-T prediction network IR | `6de81f5fc214a17ceae9d39dc6aabe73f2970de5501b5c2ac3f91f00ea6803c5` |
| `v3_e2e_rnnt_joint.bin` | RNN-T joint network weights (`~1.3 MiB`) | `e1e8ed5408c4f9f0de5d61de3dce423119a414b6c326d4d635590a5e8c762776` |
| `v3_e2e_rnnt_joint.xml` | RNN-T joint network IR | `9b9e4846d6a721f3eb98ffbca89f4f6d6ba8c15aa1373078ee850bb3ee9fdd59` |
| `tokenizer.model` | SentencePiece vocabulary (1024 subwords, `blank_id=1024`) | `828c12c991019eef952a960661f25a92d6ad279591e2ea466b4aeddf1d20a18a` |
| `config.json` | Upstream model & feature extractor config | `02361ba9cafd6c3ec66fcdd73494c3b562a60eb2a2d1b13f3cb04ae440d93e52` |
| `export_metadata.json` | Export tool versions & reference verification record | `79d362237b868a9b4b6bc4c5037a2facc68f579a2591f20987efd96f310ba6ba` |
| `LICENSE` | Upstream MIT license notice | `a3b7fb7fd2170320b9e989963108bbe3ea759bded4dbf61a32ff6ff64068aa74` |

---

### Runtime adaptation of the GigaAM encoder

The original single-item export uses a scalar additive zero in the fourth input of every attention layer. The provided length input masks the convolution blocks. Padding speech features alone would still allow attention to use padded keys. For the exact encoder XML hash above, ArcVoice connects the existing boolean valid-position tensor (node 203) to the fourth input of all sixteen attention layers. The resulting in-memory IR uses a batch of one, a bounded dynamic time axis and actual unpadded frame lengths. The original XML, weights and tokenizer remain read-only. Unrecognized or differently exported graphs keep the exact unpadded path. This adapter does not provide persistent encoder state across chunks.

## 5. Telegram TinyASR (CPU Primary & Automatic CPU Fallback)

- **Model repository:** [TelegramMessenger/TinyASR](https://huggingface.co/TelegramMessenger/TinyASR)
  - **Checked revision (2026-12-30):** `0b8ad96c026b90e3d47e20fa2b3d7b0c87a68239`
  - **License:** `Apache-2.0` (`silero_vad.onnx`: `MIT`)
- **Library source:** [dkaraush/tinyasr](https://github.com/dkaraush/tinyasr) (vendored pure-Rust `src/` at commit `c2e03f2`, API v10, `Apache-2.0`, ~764 KB without `models/`).
- **Independent per-pack downloads:** All 38 language packs (`models/*.tzf.gz`) are **fully independent** — users download only the language pack(s) they want plus the small shared support files (`silero_vad.onnx.gz`, optional `tinylid.bin.gz`, optional `tinypar.tpar.gz`).
- **Hugging Face API catalog endpoint** (used for in-app language search):
  - `https://huggingface.co/api/models/TelegramMessenger/TinyASR/tree/0b8ad96c026b90e3d47e20fa2b3d7b0c87a68239/models`
- **Direct file download URL pattern:**
  - `https://huggingface.co/TelegramMessenger/TinyASR/resolve/<rev>/models/<filename>`
- **Verified baseline pack (`en-ru-uk` + shared components, local copy at `/home/fqu/AI-Models/speech/tinyasr/`):**

| File | Size | SHA-256 (`.gz` download) | SHA-256 (decompressed) |
| --- | ---: | --- | --- |
| `models/en-ru-uk.tzf.gz` | `31.9 MiB` (`37 MiB` raw) | `5215d4e6c90b9c119f1267862d83833ba5b6ea9c28c5df4ebefe4265e26f2f53` | `78ab8bfdf294829dcc804ec9403283bb9ce4e69483ea59812c49ea5934b7ee69` |
| `models/silero_vad.onnx.gz` | `1.85 MiB` (`2.2 MiB` raw) | `4f4fd094f7d05a852d037c5c190c91fd2c0b87047f4f788da63ad7322e7fbc13` | `f6f4407b41e05e277e7f5cfd9b9ae957b1dfe763c6076a934734c0b448e09b31` |
| `models/tinylid.bin.gz` | `3.7 MiB` (`4.3 MiB` raw) | `40237963d6012b31ac8a62a3efe887f0a1a1a07ed6dd99bf0b3e48b739029876` | `fd4535843d26625a3267b5ca269e145007c62188da718672930bb409653e64bc` |
| `models/tinypar.tpar.gz` | `699 KiB` (`791 KiB` raw) | `cc84c450dd4e4fd84932e09f1e4154cced22ce2026a2e949d26ceeca072a4d50` | `0a1d94dd4580a67ba3a38946ff66681e2640bf02e411604410a12b6103896ac9` |

---

**4.1 checkpoint.** The pinned tree contained 38 packs plus three support files. The application pins the catalog, file URLs and default pack to the checked revision. It requires SHA-256 digests and verifies the shared components before exposing a new pack.

## 6. On-Demand OpenVINO GenAI C/C++ Runtime

ArcVoice 4.1 first requests the compact Zstandard asset from the v4.0.0 release. Only HTTP 404, 410, 429, 500, 502, 503 or 504 on that request permit switching to the official Intel gzip archive. Authentication, certificate, range, integrity, local I/O, cancellation and layout failures stop the transaction. Retry resumes the matching partial file. The installer reserves the remaining transfer size, expanded payload and 16 MiB for overhead. It publishes a single verified folder under the selected model storage's `runtime/` subdirectory or the XDG runtime store. A valid imported runtime has priority. On 2026-12-31 both Intel and compact Zstandard HTTP lengths matched the local files. Local SHA-256 values were independently recomputed for all three archives. Both the Intel and compact Zstandard files passed extraction, API loading and GPU enumeration. The compact archive listed 54 members with 151,102,119 payload bytes. The development GUI installed and activated the compact runtime on Arc B580. Repeat with the packaged application for acceptance. The performance figures below are historical v4.0 results.

- **Official Intel archive (verified 2026-12-30):**
  - URL: `https://storage.openvinotoolkit.org/repositories/openvino_genai/packages/2026.5.1/linux/openvino_genai_ubuntu24_2026.5.1.0_x86_64.tar.gz`
  - Exact compressed size `142,799,953` bytes. The local archive listed 1,538 members with 409,256,297 bytes of payload before filesystem overhead.
  - SHA-256: `82448ac2dd1f89af7e69eb53885ef176ca3aae59e2c23d875fa23271116577b3`
  - License: `Apache-2.0` (must keep `docs/licensing/LICENSE*` and `*-third-party-programs.txt`)
- **Verified trimmed GitHub Release asset (Phase 4, built 2026-12-30):**
  - Strips the 149 MiB NPU compiler and unused PyTorch/TF/Paddle/ONNX frontends; patches `RUNPATH=$ORIGIN` on every `.so` via `patchelf` so `dlopen` works cleanly without `LD_LIBRARY_PATH`; preserves all 14 Intel licensing & third-party notices under `licenses/`.
  - `openvino-genai-2026.5.1.0-linux-x86_64-trimmed.tar.zst`: **`35,013,106 bytes`** (`SHA-256`: `10d23780063520276a7e3a68c99d1b53a0482743f7f7ad1c3c09ed05e60b3c6b`)
  - `openvino-genai-2026.5.1.0-linux-x86_64-trimmed.tar.gz`: **`47,909,724 bytes`** (`SHA-256`: `b0af27a3e0164d9eac8da527d4eedc9e70bbd21772a3b278633ee89c9cf7533c`)
  - Verified live on Intel Arc B580 with `LD_LIBRARY_PATH` unset (`whisper-turbo` RTF `0.0427`, `gigaam-v3` RTF `0.0212`).

---

## 7. Future Backlog & Legacy Models

- **[v4.2.0 backlog](v4.2_features.md) — NVIDIA Parakeet TDT 0.6B v3**. The [upstream model](https://huggingface.co/nvidia/parakeet-tdt-0.6b-v3), export format and license require verification before integration. No v4.1.0 manifest or download is planned.
- **Archived v3 legacy — Qwen3-ASR 1.7B:** removed from v4; v3 provenance (`FqU/Qwen3-ASR-1.7B-OpenVINO-FP16-INT8` at `a99850c0b1778aa3bc8172d389f17ad4a22a9fef` and `circulus/Qwen3-ASR-1.7B-int8-ov` at `142e38bf26ca521dd361e833ce3d1d670cfdbae1`, Apache-2.0) is archived in `legacy/v3/src/snapshots.json`.
