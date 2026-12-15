# Whisper model source information

This file records the model metadata needed for a future built-in downloader. The model itself (weights, OpenVINO IR and compiled caches) is intentionally not included in this repository copy.

## Identity

- **Model ID:** `OpenVINO/whisper-large-v3-turbo-fp16-ov`
- **Source:** <https://huggingface.co/OpenVINO/whisper-large-v3-turbo-fp16-ov>
- **Base model:** <https://huggingface.co/openai/whisper-large-v3-turbo> (`openai/whisper-large-v3-turbo`)
- **Revision pin:** `0250c28d68c7c10d6b5cb39707e876c0c66ab6f8`
- **Revision provenance:** `refs/main` of the local Hugging Face cache for this model at inventory time
- **Format:** OpenVINO Intermediate Representation (IR), encoder and decoder weights stored as FP16 (`openvino_encoder_model.*`, `openvino_decoder_model.*`), with OpenVINO tokenizer/detokenizer files and the usual Whisper configuration/tokenizer JSON files
- **Model license:** MIT (model card metadata)

## Expected local location

The current Linux application expects the model at:

```text
models/whisper-large-v3-turbo-fp16-ov/
```

`arc_voice_linux.py` loads that directory with `openvino_genai.ASRPipeline` and uses `DEVICE = "GPU"` (CPU fallback is disabled).

## Files making up the local model snapshot

The following files were present in the local snapshot. They are documented here for the future downloader/integrity check and are **not** included in the working copy:

- `openvino_encoder_model.xml`, `openvino_encoder_model.bin`
- `openvino_decoder_model.xml`, `openvino_decoder_model.bin`
- `openvino_tokenizer.xml`, `openvino_tokenizer.bin`
- `openvino_detokenizer.xml`, `openvino_detokenizer.bin`
- `config.json`, `generation_config.json`, `preprocessor_config.json`
- `tokenizer_config.json`, `special_tokens_map.json`, `added_tokens.json`
- `normalizer.json`, `tokenizer.json`, `merges.txt`, `vocab.json`
- `README.md`, `.gitattributes`

The local `.cache/huggingface` directory was service metadata, not part of the model; it is not documented as a required model file.

## Downloader status

No automatic model downloader is implemented in this copy. The current code only checks for the local model directory and fails if it is absent. A future downloader should use the pinned revision above, expose progress, verify downloaded files, and keep the downloaded snapshot in a local cache. The model license and upstream model card must be preserved with any redistributed model.
