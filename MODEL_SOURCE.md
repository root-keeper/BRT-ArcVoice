# Model provenance

The Linux manager reads [snapshots.json](snapshots.json). Each file entry records its size in bytes and either a 64-character SHA-256 digest of the raw file or a 40-character Git blob SHA-1. The latter includes the Git header. Whisper uses an immutable revision. The FqU revision is provisional. The manager verifies every downloaded file before installation. Local imports may omit the upstream README.

## Whisper Large-v3 Turbo FP16

[OpenVINO/whisper-large-v3-turbo-fp16-ov at 0250c28d68c7c10d6b5cb39707e876c0c66ab6f8](https://huggingface.co/OpenVINO/whisper-large-v3-turbo-fp16-ov/tree/0250c28d68c7c10d6b5cb39707e876c0c66ab6f8) derives from [openai/whisper-large-v3-turbo](https://huggingface.co/openai/whisper-large-v3-turbo). The revision came from the original local Hugging Face cache. Both model graphs use FP16 weights. The model card identifies the MIT license. Keep its notices with redistributed weights.

## Qwen3-ASR 1.7B

The [upstream model](https://huggingface.co/Qwen/Qwen3-ASR-1.7B) is identified as Apache-2.0. Two distinct OpenVINO conversions were tested.

### Primary download and local import

[FqU/Qwen3-ASR-1.7B-OpenVINO-FP16-INT8](https://huggingface.co/FqU/Qwen3-ASR-1.7B-OpenVINO-FP16-INT8) hosts the ArcVoice V3 conversion. All 17 files match the migration SHA-256 inventory. The encoder contains FP16 weights (638,027,216-byte binary). The decoder records NNCF INT8_ASYM (1,722,875,636-byte binary). IR metadata records NNCF 3.4.0 and Optimum Intel 2.2.0.dev0+4f1a926.

The manager requests `main` temporarily. The 17 entries in `qwen3.files` use SHA-256 for all file types, including JSON and XML. The export directory also contains repository metadata, documentation, license and checksums outside the runtime manifest. The local snapshot identifier keeps verified installations and partial files discoverable when the revision is pinned.

After upload, verify the remote file list, pin `qwen3.revision` to the full Hugging Face commit SHA and test a clean download, cancellation, resume and GPU inference. Keep the snapshot identifier for identical content. Use a new identifier if any runtime file changes. The upstream checkpoint revision used for conversion remains unknown.

### Earlier INT8 build

[circulus/Qwen3-ASR-1.7B-int8-ov](https://huggingface.co/circulus/Qwen3-ASR-1.7B-int8-ov/tree/142e38bf26ca521dd361e833ce3d1d670cfdbae1) has INT8 weights in both graphs. Its original manifest and revision remain under `qwen3.legacy` and `qwen3.legacy_revision` for read-only discovery and import. New downloads always use FqU.

Each snapshot includes the model IR, tokenizer and detokenizer XML/BIN pairs and its own configuration files. No export, quantization or CPU fallback is performed by ArcVoice.
