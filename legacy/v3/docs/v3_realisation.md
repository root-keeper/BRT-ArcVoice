> Historical design notes. For current installation, supported snapshots, licensing, and model management, see [README.md](../README.md) and [MODEL_SOURCE.md](MODEL_SOURCE.md). No local export is required. Linux is the only officially supported platform; references to Windows below are historical notes (**Experimental / Unsupported — provided as is**).

# V3 Realisation: Migrating ArcVoice to Qwen3-ASR-1.7B (Mixed FP16 + INT8) for Intel Arc B580

This document records the original technical design plan for replacing `whisper-large-v3-turbo-fp16-ov` with **Qwen/Qwen3-ASR-1.7B** in ArcVoice (focusing on `arc_voice_linux.py` under Wayland/KDE Plasma 6, with historical notes regarding Windows V2→V3).

---

## 1. Executive Summary & Solution Architecture

### Will `Qwen3-ASR-1.7B` work well in INT8?
**Yes — reliably and with minimal accuracy loss, provided mixed precision is used: audio encoder in FP16 + LLM decoder in INT8 (`INT8_ASYM`, weight-only via NNCF).**

### Why Mixed Precision (Encoder FP16 + Decoder INT8_ASYM) instead of full INT8 or INT4
1. **AuT audio encoder (~300M parameters, 24 layers, `d_model=1024`) — strictly `FP16`:**
   - The encoder processes continuous acoustic features (128-bin log-mel filterbanks) and is sensitive to post-training quantization (PTQ). Compressing the encoder to INT8 or lower can degrade WER on quiet speech, accents, and background noise because errors in continuous embeddings cascade into the LLM input.
   - In `FP16`, the encoder is only **~600 MB**, so further compression is unnecessary.
2. **Qwen3 LLM decoder (~1.4B parameters, 28 layers, `hidden_size=2048`, GQA 16Q / 8KV) — `INT8_ASYM` (weight-only):**
   - The language decoder has substantial parameter redundancy and tolerates 8-bit weight-only compression well: accuracy loss versus `FP16`/`BF16` is minimal (~+0.1–0.2% absolute WER on clean benchmarks).
   - Unlike aggressive 4-bit quantization, `INT8` preserves logit distributions and avoids triggering loops or hallucinations.
   - The **Intel Arc B580 (Xe2 Battlemage)** GPU supports `INT8` and `GPU_HW_MATMUL` natively on XMX matrix cores.
3. **Why `INT4` is not needed:**
   - On a **12 GB VRAM** GPU, saving ~0.8 GB between `INT8` and `INT4` is not critical, and the risk of tokenization artifacts, repetitions, and dequantization overhead is not justified for dictation.

### Configuration comparison

| Parameter | Previous: `whisper-large-v3-turbo` (FP16) | `Qwen3-ASR-1.7B` (full FP16) | **Target V3: `Qwen3-ASR-1.7B` (Mixed: Enc FP16 + Dec INT8_ASYM)** |
| --- | --- | --- | --- |
| Disk size | ~1.6 GB | ~4.1 GB | **~2.3–2.5 GB** |
| Estimated VRAM usage | ~1.6 GB | ~4.8–5.5 GB (with KV cache) | **~2.5–3.0 GB** (~9 GB free on B580) |
| Decoder architecture | 4 layers (classic cross-attention) | 28 layers (Qwen3 LLM, MRoPE, GQA) | 28 layers (Qwen3 LLM, MRoPE, GQA) |
| Expected latency (short phrase) | ~0.4–1.0 s | Slower due to memory bandwidth at 1.7B FP16 | **RTF ≪ 1 (~0.5–1.5 s per dictation phrase)** |
| Quality loss vs FP16 | Baseline | Baseline | **Near-zero** |

### Russian-language quality trade-offs vs `whisper-large-v3-turbo`
- **Strengths of `Qwen3-ASR-1.7B`:**
  - **Native `context` (system prompt):** accepts a vocabulary of technical terms, proper nouns, English loanwords, and commands (e.g., `OpenVINO, Intel Arc B580, PipeWire, Wayland, KDE Plasma, uv, Git`) directly — giving a noticeable accuracy boost for technical dictation.
  - **Silence robustness:** trained to return `language None<asr_text>`, which together with RMS gating reduces false insertions on background noise.
  - **Punctuation and mixed RU+EN speech:** the Qwen3-Omni / Qwen3 backbone handles punctuation and code-switching well when context hints are supplied.
- **Trade-offs and risks (why switching was kept):**
  - 28 decoder layers vs. 4 in Whisper Large-v3 Turbo can increase autoregressive latency on long dictations.
  - On some informal Russian benchmarks, `Qwen3-ASR-1.7B` is comparable to or occasionally trails specialized Russian models (e.g., GigaAM) and fine-tuned Whisper variants on niche slang/vocabulary.
  - **Architectural decision:** because `openvino_genai.ASRPipeline` supports both models through one interface, V3 retains `whisper-large-v3-turbo-fp16-ov` alongside a model switcher so users can compare and switch freely.

---

## 2. Verified Target Environment & Hardware

Measurements captured on the original development system at `/path/to/ArcVoice`:

- **GPU (verified via `ov.Core()` and `lspci`):**
  - Device: `03:00.0 VGA compatible controller: Intel Corporation Battlemage G21 [Arc B580]`
  - OpenVINO name: `Intel(R) Arc(TM) B580 Graphics (dGPU)`
  - VRAM (`GPU_DEVICE_TOTAL_MEM_SIZE`): `12,168,933,376` bytes (~11.33 GiB / 12 GB)
  - Execution units (`GPU_EXECUTION_UNITS_COUNT`): `160`
  - Optimization capabilities (`OPTIMIZATION_CAPABILITIES`): `['FP32', 'BIN', 'FP16', 'INT8', 'GPU_HW_MATMUL', 'GPU_USM_MEMORY', 'EXPORT_IMPORT']`
- **CPU / RAM / Disk:**
  - CPU: `Intel(R) Core(TM) i5-10400F CPU @ 2.90GHz` (6 cores / 12 threads)
  - RAM: `15 GiB` RAM + `8.0 GiB` Swap
  - Disk: `/home` (`/dev/sdb3`), **66 GB** free at time of design
- **Runtime environment (`.venv`):**
  - Manager: `uv` (`~/.local/bin/uv`), Python `3.14.10`
  - Installed packages: `openvino==2026.4.1`, `openvino-genai==2026.4.1.0`, `PySide6==6.12.0`, `numpy`, `scipy`, `sounddevice`
- **Key environment advantage:**
  - `libopenvino_genai.so.2641` (`openvino-genai==2026.4.1.0`) **already includes the native C++ `Qwen3ASR` implementation** (`src/cpp/src/automatic_speech_recognition/models/qwen3-asr/{audio_chunk,config,decoder,encoder,pipeline}.cpp`) exposed via `openvino_genai.ASRPipeline`.
  - No PyTorch, Transformers, or `qwen-asr` packages are required in the runtime `.venv` or `pyproject.toml`.

---

## 3. Critical Compatibility Pitfalls

Analysis of `openvino.genai@releases/2026/4`, `libopenvino_genai.so.2641`, `optimum-intel`, and Hugging Face identified four critical failure points:

### Pitfall 1: Hugging Face repository choice (`Qwen/Qwen3-ASR-1.7B` vs `-hf`)
- Use **`Qwen/Qwen3-ASR-1.7B`**, **NOT** `Qwen/Qwen3-ASR-1.7B-hf`.
- **Reason (verified in `qwen3-asr/config.cpp` and `libopenvino_genai.so.2641`):** the C++ `Qwen3ASRConfig` parser reads `thinker_config.audio_config.n_window` from `config.json`.
  - `Qwen/Qwen3-ASR-1.7B` includes `thinker_config` (with `audio_config.n_window = 50` and `text_config`).
  - `Qwen/Qwen3-ASR-1.7B-hf` uses a flat top-level schema (`audio_config`, `text_config` without `thinker_config`) targeting `transformers>=5.13` and a newer VLM-like `optimum-intel` export.

### Pitfall 2: Do not use `dseditor/Qwen3-ASR-1.7B-INT8_OpenVINO`
- That community repository manually splits the model into non-standard files (`audio_encoder_model.xml`, `decoder_kv_model.xml`, `decoder_prefill_kv_model.xml`, `thinker_embeddings_model.xml`).
- `openvino_genai.ASRPipeline` (2026.4.1.0) **cannot load** those filenames.

### Pitfall 3: `optimum-intel` version and IR export format
- Stable `openvino-genai==2026.4.1.0` (verified in `encoder.cpp`, `decoder.cpp`, and `libopenvino_genai.so.2641`) expects the **2-file encoder/decoder format**:
  - `openvino_encoder_model.xml` + `.bin`
  - `openvino_decoder_model.xml` + `.bin`
  - `openvino_tokenizer.xml` + `.bin`
  - `openvino_detokenizer.xml` + `.bin`
- **Incompatible with `2026.4.1.0`:**
  - PyPI `optimum-intel==2.2.0` **does not include** `qwen3_asr` support.
  - `optimum-intel@main` after PR `#1985` (commit `d304fb5660`, `2026-10-15`) switched to a **3-file split format** (`openvino_audio_encoder_model.xml`, `openvino_text_embeddings_model.xml`, `openvino_language_model.xml`). That format is only supported in `openvino-genai` `master` / `2026.5+` and **fails to load** in `2026.4.1.0`.
- **Required pin for exporting to `openvino-genai==2026.4.1.0`:**
  Use the exact commit SHA from official `openvino.genai@releases/2026/4/samples/export-requirements.txt`:
  ```text
  optimum-intel @ git+https://github.com/huggingface/optimum-intel.git@4f1a926025ac7e5236c8661ab868640ce8076998
  ```
  This commit (`2026-08-07`) includes `Qwen3-ASR` support (PR `#1677`) and the long-audio fix (PR `#1782`), before the breaking PR `#1985` format change.
- *Future note:* if the runtime is upgraded to `openvino-genai>=2026.5`, the model can be re-exported with `optimum-intel@main` in the 3-file split format (with PagedAttention/continuous batching support).

### Pitfall 4: `qwen-asr` dependencies and Python 3.14
- `qwen-asr==0.0.6` pins `transformers==4.57.6` and `nagisa==0.2.11`.
- The runtime `.venv` uses **Python 3.14.10**, where building older export dependencies and CPU PyTorch wheels can fail.
- **Solution:** perform the one-time export in a temporary **Python 3.12** environment (`/tmp/qwen3-asr-export`), save the resulting model directory to `/path/to/ArcVoice/models/qwen3-asr-1.7b-int8-ov`, then remove the temporary environment and Hugging Face cache.
- **RAM constraint (15 GiB + 8 GiB swap):** CPU tracing of the 1.7B model peaks around ~8–10 GB RAM. Close heavy browser tabs and avoid running inference concurrently during export.

---

## 4. Historical Export & Selective INT8 Quantization Procedure

### Step 1. Prepare a temporary export environment (Python 3.12)
```bash
# Create an isolated export venv (does not touch the runtime .venv)
~/.local/bin/uv venv --python 3.12 /tmp/qwen3-asr-export

# Install CPU PyTorch + OpenVINO + pinned optimum-intel + qwen-asr
~/.local/bin/uv pip install --python /tmp/qwen3-asr-export/bin/python \
  --extra-index-url https://download.pytorch.org/whl/cpu \
  torch torchvision torchaudio \
  "openvino==2026.4.1" \
  "openvino-tokenizers==2026.4.1.0" \
  "nncf" \
  "einops==0.8.2" \
  "qwen-asr==0.0.6" \
  "optimum-intel @ git+https://github.com/huggingface/optimum-intel.git@4f1a926025ac7e5236c8661ab868640ce8076998"
```
> **Note:** if `qwen-asr==0.0.6` conflicts with `transformers` dependencies, verify package compatibility inside `/tmp/qwen3-asr-export` before exporting (for `4f1a9260`, `export-requirements.txt` listed matching versions; keep this environment separate from the runtime `.venv`).

### Step 2. Deterministic 2-step export (Encoder FP16 + Decoder INT8_ASYM)

> **Why NOT pass `--weight-format int8` directly to `optimum-cli`:**
> Passing `--weight-format int8` to `optimum-cli` (`_apply_model_size_based_quantization` in `optimum/exporters/openvino/__main__.py`) applies `ov_config.quantization_config` to **all** submodels, including `openvino_encoder_model.xml`. To guarantee the audio encoder remains `FP16`, export both components in `FP16` first, then compress **only the decoder** with NNCF.

#### Step 2A. Export base OpenVINO IR in FP16
```bash
HF_HOME=/tmp/hf_cache \
/tmp/qwen3-asr-export/bin/optimum-cli export openvino \
  --trust-remote-code \
  --model Qwen/Qwen3-ASR-1.7B \
  --task automatic-speech-recognition-with-past \
  --weight-format fp16 \
  /path/to/ArcVoice/models/qwen3-asr-1.7b-int8-ov
```

#### Step 2B. Selective weight-only `INT8_ASYM` quantization of the decoder
Save and run a one-shot script (e.g., `/tmp/quantize_decoder_int8.py`):

```python
from pathlib import Path
import nncf
import openvino as ov

model_dir = Path("/path/to/ArcVoice/models/qwen3-asr-1.7b-int8-ov")
decoder_xml = model_dir / "openvino_decoder_model.xml"
decoder_tmp = model_dir / "openvino_decoder_model_int8.xml"

core = ov.Core()
print(f"Reading {decoder_xml}...")
decoder_model = core.read_model(decoder_xml)

print("Compressing decoder weights to INT8_ASYM (encoder stays FP16)...")
compressed_decoder = nncf.compress_weights(
    decoder_model,
    mode=nncf.CompressWeightsMode.INT8_ASYM,
)

ov.save_model(compressed_decoder, decoder_tmp, compress_to_fp16=True)

# Replace the original FP16 decoder with the INT8_ASYM decoder
decoder_xml.unlink()
(model_dir / "openvino_decoder_model.bin").unlink()
decoder_tmp.rename(decoder_xml)
(model_dir / "openvino_decoder_model_int8.bin").rename(
    model_dir / "openvino_decoder_model.bin"
)
print("Done! Decoder quantized to INT8_ASYM.")
```

Run and clean up temporary files:
```bash
/tmp/qwen3-asr-export/bin/python /tmp/quantize_decoder_int8.py
rm -rf /tmp/qwen3-asr-export /tmp/hf_cache /tmp/quantize_decoder_int8.py
```

### Step 3. Model directory checklist
After export, `/path/to/ArcVoice/models/qwen3-asr-1.7b-int8-ov/` must contain:
- `openvino_encoder_model.xml` + `.bin` (~600 MB, FP16)
- `openvino_decoder_model.xml` + `.bin` (~1.7–1.8 GB, INT8_ASYM)
- `openvino_tokenizer.xml` + `.bin`
- `openvino_detokenizer.xml` + `.bin`
- `config.json` containing:
  - `"model_type": "qwen3_asr"` (used by `ASRPipeline` to select the C++ `Qwen3ASR` class)
  - `"thinker_config": { "audio_config": { "n_window": 50, ... } }`
- `preprocessor_config.json` (`WhisperFeatureExtractor` mel parameters)
- Missing `generation_config.json` is not an error — `qwen3-asr/pipeline.cpp` sets EOS tokens `151643` (`<|endoftext|>`) and `151645` (`<|im_end|>`) by default.

---

## 5. Planned Code Changes (`arc_voice_linux.py` + Historical Windows Notes)

Below are the targeted changes originally designed for `/path/to/ArcVoice/arc_voice_linux.py`:

### 5.1. Model configuration and separate `CACHE_DIR` (lines 42–60)
Previously in `arc_voice_linux.py`:
```python
BASE_DIR = Path(__file__).resolve().parent
MODEL_PATH = BASE_DIR / "models" / "whisper-large-v3-turbo-fp16-ov"
CACHE_DIR = BASE_DIR / "cache_linux"
...
LANGUAGE = "<|ru|>"
TASK = "transcribe"
```

**V3 changes:**
1. Introduce a `MODELS` dictionary for one-click switching between Qwen3 and Whisper:
   ```python
   MODELS = {
       "qwen3": {
           "label": "Qwen3-ASR 1.7B (INT8 Dec / FP16 Enc)",
           "path": BASE_DIR / "models" / "qwen3-asr-1.7b-int8-ov",
           "cache_dir": BASE_DIR / "cache_linux_qwen3_asr",
           "type": "qwen3_asr",
       },
       "whisper": {
           "label": "Whisper Large-v3 Turbo (FP16)",
           "path": BASE_DIR / "models" / "whisper-large-v3-turbo-fp16-ov",
           "cache_dir": BASE_DIR / "cache_linux",
           "type": "whisper",
       },
   }
   DEFAULT_MODEL_KEY = "qwen3"
   ```
2. **Separate `CACHE_DIR` per model (`cache_linux_qwen3_asr`):**
   Avoids mixing compiled `.blob`/`.cl_cache` artifacts between Whisper and Qwen3-ASR and ensures clean switching without invalidating the Whisper cache.
3. **New generation settings for Qwen3-ASR:**
   - `QWEN_LANGUAGE = "Russian"` (full English language name — **not** `"<|ru|>"` and **not** `"ru"`. Use `None` for multilingual auto-detection).
   - `QWEN_CONTEXT = ""` (optional vocabulary/context hint, e.g., `"OpenVINO, Intel Arc B580, Wayland, KDE Plasma, Python, Git"`).
   - `QWEN_MAX_NEW_TOKENS = 512` (**critical:** default `ASRGenerationConfig.max_new_tokens` is `18446744073709551615` (`UINT64_MAX`), so an explicit cap prevents runaway generation on noisy audio).

### 5.2. Loading models via `ASRPipeline` (`_load_model_worker`, lines 529–555)
Previously in `arc_voice_linux.py` (lines 542–546):
```python
self.pipe = openvino_genai.WhisperPipeline(
    str(MODEL_PATH),
    device=dev,
    config={"CACHE_DIR": str(CACHE_DIR)},
)
```

**V3 changes:**
1. Switch to the unified `openvino_genai.ASRPipeline` class:
   ```python
   cache_dir.mkdir(parents=True, exist_ok=True)
   self.pipe = openvino_genai.ASRPipeline(
       str(model_path),
       dev,
       CACHE_DIR=str(cache_dir),
   )
   ```
   *(Verified on the target hardware: `ASRPipeline(..., 'GPU', CACHE_DIR=...)` matches `__init__(models_path, device, **kwargs)` and loads warm Whisper in 1.45 s.)*
2. Read `self.model_type` from `config.json` (`"qwen3_asr"` or `"whisper"`) rather than inferring from folder names.
3. Account for cold kernel compilation: on first load of `Qwen3-ASR-1.7B` on Arc B580, OpenVINO compiles OpenCL/Level-Zero kernels into `cache_linux_qwen3_asr` (~30–90 s expected; warm loads take a few seconds). Show a clear status message when the cache directory is empty.

### 5.3. Inference call (`stop_recording`, lines 711–723)
Previously in `arc_voice_linux.py` (line 713):
```python
res = self.pipe.generate(audio, language=LANGUAGE, task=TASK)
text = "".join(getattr(res, "texts", [str(res)])).strip()
```

**V3 changes:**
1. Configure `ASRGenerationConfig` separately for `qwen3_asr` and `whisper`:
   ```python
   gen_cfg = self.pipe.get_generation_config()
   if self.model_type == "qwen3_asr":
       # Language: "Russian" or None (auto-detect). NOT "<|ru|>" and NOT task="transcribe"!
       gen_cfg.language = self.qwen_language
       if self.qwen_context:
           gen_cfg.context = self.qwen_context
       gen_cfg.max_new_tokens = 512
       gen_cfg.num_beams = 1  # Mandatory: beam search is rejected by Qwen3ASR::validate_generation_config
       gen_cfg.return_timestamps = False
   else:
       gen_cfg.language = "<|ru|>"
       gen_cfg.task = "transcribe"

   res = self.pipe.generate(audio, gen_cfg)
   text = "".join(getattr(res, "texts", [str(res)])).strip()
   ```
2. **Key `Qwen3ASR` behaviors in `openvino_genai` (verified in `qwen3-asr/pipeline.cpp`):**
   - **Do not pass `task="transcribe"`** to Qwen3-ASR (Whisper-only parameter).
   - **Do not enable `num_beams > 1`:** C++ validation throws `"Qwen3-ASR does not support beam search decoding"`.
   - **Built-in output parsing:** `Qwen3ASR::parse_asr_output()` strips the `language Russian<asr_text>` prefix automatically, and returns an empty language on `language None<asr_text>`. `res.languages` can be logged during auto-detection.
   - **Long audio (>30 s):** `Qwen3ASR::generate` internally calls `split_audio_into_chunks` and `merge_chunk_results`; no manual Python chunking is needed.
   - **Audio type:** `arc_voice_linux.py` passes 1D `np.ndarray` (`dtype=np.float32`, 16 kHz, range `[-1, 1]`). `ASRPipeline.generate` expects `Sequence[SupportsFloat]`; verify pybind11 acceptance or fall back to `audio.tolist()`.
   - **Performance metrics:** `res.perf_metrics` provides `get_encode_inference_duration().mean`, `get_decode_inference_duration().mean`, `get_ttft().mean`, `get_tpot().mean`, and `get_num_generated_tokens()`.

### 5.4. UI changes (`_init_ui`, lines 283–442)
Additions to the `ArcVoice Linux` window (increasing height from `500x440` to ~`540` px):
1. **Model selector (`QComboBox`):** `Qwen3-ASR 1.7B (INT8)` / `Whisper Large-v3 Turbo (FP16)` with background pipeline reload (disabling recording while switching).
2. **Language selector (`QComboBox`):**
   - `Russian ("Russian")` — faster and more deterministic for Russian dictation;
   - `Auto (RU / EN)` (`None`) — for mixed Russian/English dictation.
3. **Context / terms field (`QLineEdit`):** short keyword/name hint for `cfg.context`, persisted to `config_v3.json`.
4. **Status card:** show active model, device, and optionally timing in `lbl_transcript` (`[0.68s | enc 90ms / dec 540ms] Text...`).

### 5.5. Historical Windows notes (`arc_voice_v2.pyw` → unimplemented `arc_voice_v3.pyw`)
- *Note: Windows is not on the project roadmap. Existing Windows scripts remain **Experimental / Unsupported — provided as is**.*
- Original safety rule: do not touch the Windows NTFS partition from Linux and do not overwrite `arc_voice.pyw` / `ArcVoice.exe` / `arc_voice_v2.pyw`.
- Historical porting notes recorded at design time:
  1. Ensure `E:\Python` has `openvino-genai >= 2026.4.1.0` and `openvino >= 2026.4.1`.
  2. Copy `qwen3-asr-1.7b-int8-ov` into `C:\Intel\whisper\models\qwen3-asr-1.7b-int8-ov` (OpenVINO IR is cross-platform).
  3. Use a separate shader cache `C:\Intel\whisper\cache_qwen3_asr`.
  4. Replace `WhisperPipeline` with `ASRPipeline(..., DEVICE, CACHE_DIR=...)` and pass `ASRGenerationConfig` (`language="Russian"`, `max_new_tokens=512`, `num_beams=1`).

---

## 6. Test, A/B Benchmark & Rollback Plan

### 6.1. Standalone CLI smoke test and A/B comparison on `test_16k.wav`
Before modifying the GUI, run a comparative check with `.venv/bin/python` on `/path/to/ArcVoice/test_16k.wav` and several IT-term phrases:

```python
import time, wave, numpy as np, openvino_genai as ovg
from pathlib import Path

with wave.open("/path/to/ArcVoice/test_16k.wav", "rb") as wf:
    assert wf.getframerate() == 16000 and wf.getnchannels() == 1
    audio = np.frombuffer(wf.readframes(wf.getnframes()), dtype=np.int16).astype(np.float32) / 32768.0

def read_vram_mb():
    for p in Path("/sys/class/drm").glob("card*/device/mem_info_vram_used"):
        return int(p.read_text().strip()) / (1024 ** 2)
    return -1.0

for name, mdir, cdir, is_qwen in [
    ("whisper-turbo-fp16", "/path/to/ArcVoice/models/whisper-large-v3-turbo-fp16-ov", "/path/to/ArcVoice/cache_linux", False),
    ("qwen3-asr-1.7b-int8", "/path/to/ArcVoice/models/qwen3-asr-1.7b-int8-ov", "/path/to/ArcVoice/cache_linux_qwen3_asr", True),
]:
    vram_before = read_vram_mb()
    t0 = time.time()
    pipe = ovg.ASRPipeline(mdir, "GPU", CACHE_DIR=cdir)
    load_s = time.time() - t0
    vram_after = read_vram_mb()

    cfg = pipe.get_generation_config()
    if is_qwen:
        cfg.language = "Russian"
        cfg.max_new_tokens = 512
        cfg.num_beams = 1
    else:
        cfg.language = "<|ru|>"
        cfg.task = "transcribe"

    # Warmup + measurement (2 runs)
    for run in range(2):
        t1 = time.time()
        res = pipe.generate(audio, cfg)
        dt = time.time() - t1
        pm = res.perf_metrics
        txt = "".join(res.texts).strip()
        print(
            f"[{name} run={run}] load={load_s:.2f}s wall={dt:.3f}s "
            f"enc={pm.get_encode_inference_duration().mean:.1f}ms "
            f"dec={pm.get_decode_inference_duration().mean:.1f}ms "
            f"ttft={pm.get_ttft().mean:.1f}ms tpot={pm.get_tpot().mean:.2f}ms "
            f"toks={pm.get_num_generated_tokens()} vram_delta={vram_after - vram_before:.0f}MB"
        )
        print("  TEXT:", txt)
    del pipe
```

### 6.2. Acceptance criteria
1. **Cold and warm load:** first run compiles the cache without OpenCL/Level-Zero errors; warm start completes in ~2–5 s.
2. **VRAM:** additional VRAM usage on B580 stays below ~3.0–3.5 GB.
3. **Short-phrase latency and quality (2–8 s):** RTF < 0.3 with Russian punctuation and IT-term accuracy (using `context`) matching or beating Whisper Large-v3 Turbo.
4. **Edge cases:**
   - Silence / mic click (RMS < 0.002 and brief noise): no hallucinations or runaway generation.
   - Long dictation (>35 s): clean chunk merging with no dropped mid-phrase words.
   - Auto language detection (`language=None`) on mixed RU+EN speech.
5. **KDE Plasma 6 Wayland E2E:** `Ctrl+Alt+S` (`arc_voice_toggle.py`) → `pw-record` → `ASRPipeline` → `wl-copy` + `/dev/uinput` (`Ctrl+V` in browser/Telegram and `Ctrl+Shift+V` in terminal).

### 6.3. Rollback plan
- Keep `models/whisper-large-v3-turbo-fp16-ov` and `cache_linux/` intact until A/B tests complete.
- Roll back anytime by switching the model in the UI (or restoring `DEFAULT_MODEL_KEY = "whisper"` in `arc_voice_linux.py`).
- Revert source changes via `git` or a backup of `arc_voice_linux.py`.
