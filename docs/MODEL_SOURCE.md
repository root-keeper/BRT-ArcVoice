# Model provenance

The Linux manager reads [snapshots.json](../src/snapshots.json). Each file entry records its size in bytes and either a 64-character SHA-256 digest of the raw file or a 40-character Git blob SHA-1. The latter includes the Git header. Both Whisper and the primary Qwen3-ASR build use immutable commit SHA revisions. The manager verifies every downloaded file before installation. Local imports may omit the upstream README.

## Whisper Large-v3 Turbo FP16

[OpenVINO/whisper-large-v3-turbo-fp16-ov at 0250c28d68c7c10d6b5cb39707e876c0c66ab6f8](https://huggingface.co/OpenVINO/whisper-large-v3-turbo-fp16-ov/tree/0250c28d68c7c10d6b5cb39707e876c0c66ab6f8) derives from [openai/whisper-large-v3-turbo](https://huggingface.co/openai/whisper-large-v3-turbo). The revision came from the original local Hugging Face cache. Both model graphs use FP16 weights. The model card identifies the MIT license. Keep its notices with redistributed weights.

## Qwen3-ASR 1.7B

The [upstream model](https://huggingface.co/Qwen/Qwen3-ASR-1.7B) is identified as Apache-2.0. Two distinct OpenVINO conversions were tested.

### Primary download and local import

[FqU/Qwen3-ASR-1.7B-OpenVINO-FP16-INT8 at a99850c0b1778aa3bc8172d389f17ad4a22a9fef](https://huggingface.co/FqU/Qwen3-ASR-1.7B-OpenVINO-FP16-INT8/tree/a99850c0b1778aa3bc8172d389f17ad4a22a9fef) hosts the ArcVoice V3 conversion. All 17 runtime files match the remote Hugging Face tree, LFS OIDs, published `SHA256SUMS` and local SHA-256 manifest. The encoder contains FP16 weights (638,027,216-byte binary). The decoder records NNCF INT8_ASYM (1,722,875,636-byte binary). IR metadata records NNCF 3.4.0 and Optimum Intel 2.2.0.dev0+4f1a926.

`qwen3.revision` is pinned to `a99850c0b1778aa3bc8172d389f17ad4a22a9fef`. The snapshot identifier remains `fp16-int8-bb0740b326c4a687` for compatibility with previously installed models and partial downloads. The 17 entries in `qwen3.files` use SHA-256 for all file types, including JSON and XML. The export repository also contains `.gitattributes`, `LICENSE`, `README.md` and `SHA256SUMS` outside the runtime manifest.

End-to-end remote download, cancellation, HTTP range resume, SHA-256 verification and Intel Arc B580 GPU inference (Russian, English, auto-detect and context hints) have been verified against this pinned revision. The upstream `Qwen/Qwen3-ASR-1.7B` checkpoint revision used during the original conversion remains unknown.

### Earlier INT8 build

[circulus/Qwen3-ASR-1.7B-int8-ov](https://huggingface.co/circulus/Qwen3-ASR-1.7B-int8-ov/tree/142e38bf26ca521dd361e833ce3d1d670cfdbae1) has INT8 weights in both graphs. Its original manifest and revision remain under `qwen3.legacy` and `qwen3.legacy_revision` for read-only discovery and import. New downloads always use FqU.

Each snapshot includes the model IR, tokenizer and detokenizer XML/BIN pairs and its own configuration files. No export, quantization or CPU fallback is performed by ArcVoice.

Model weights are excluded from ArcVoice packages and are **not** relicensed under ArcVoice's `GPL-3.0-or-later` license. Upstream model licenses (Whisper: MIT; Qwen3-ASR: Apache-2.0) continue to apply separately.
