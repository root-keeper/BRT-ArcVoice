# Model provenance

The Linux manager reads [snapshots.json](snapshots.json). Each file entry records its size in bytes and either the SHA-256 digest of the LFS content or the Git blob SHA-1 for regular files. The latter includes the Git header. Downloads use immutable revisions. The manager verifies every downloaded file before installation. Local imports may omit the upstream README.

## Whisper Large-v3 Turbo FP16

[OpenVINO/whisper-large-v3-turbo-fp16-ov at 0250c28d68c7c10d6b5cb39707e876c0c66ab6f8](https://huggingface.co/OpenVINO/whisper-large-v3-turbo-fp16-ov/tree/0250c28d68c7c10d6b5cb39707e876c0c66ab6f8) derives from [openai/whisper-large-v3-turbo](https://huggingface.co/openai/whisper-large-v3-turbo). The revision came from the original local Hugging Face cache. Both model graphs use FP16 weights. The model card identifies the MIT license. Keep its notices with redistributed weights.

## Qwen3-ASR 1.7B

The [upstream model](https://huggingface.co/Qwen/Qwen3-ASR-1.7B) is identified as Apache-2.0. Two distinct OpenVINO conversions were tested.

- **Download** uses [circulus/Qwen3-ASR-1.7B-int8-ov at 142e38bf26ca521dd361e833ce3d1d670cfdbae1](https://huggingface.co/circulus/Qwen3-ASR-1.7B-int8-ov/tree/142e38bf26ca521dd361e833ce3d1d670cfdbae1). The encoder and decoder IR both record asymmetric INT8 weight compression.
- **Legacy import** uses the ArcVoice V3 snapshot. All 17 files match the migration SHA-256 inventory. The encoder contains FP16 weights (638,027,216-byte binary). The decoder records NNCF INT8_ASYM (1,722,875,636-byte binary). IR metadata records NNCF 3.4.0 and Optimum Intel 2.2.0.dev0+4f1a926. The archive does not establish a public conversion repository, original checkpoint revision or who ran the conversion. The manifest preserves these checksums separately under `qwen3.legacy`.

Each snapshot includes the model IR, tokenizer and detokenizer XML/BIN pairs and its own configuration files. No export, quantization or CPU fallback is performed by ArcVoice.
