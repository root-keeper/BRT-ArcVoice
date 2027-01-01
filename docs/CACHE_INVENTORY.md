# BRT™ ArcVoice — Cache & Disk Space Inventory

**Audit Date:** 2027-01-01
**Filesystem Status at Audit:** `/dev/nvme0n1p2` (`462 GiB` total, `237 GiB` used, `224 GiB` available, 52% used)

> [!WARNING]
> **Btrfs Subvolume / Snapper Exclusion Warning:** On the owner host, `~/.cache` is mounted on the separate Btrfs subvolume `@home_cache` and is **excluded from Snapper snapshots of `/home`**. Deleted files under `~/.cache` **cannot** be recovered via Snapper. All unique patches, scripts, logs, fixtures, and export metadata must be preserved before any deletion is authorized.

---

## 1. Classification Scheme

| Class | Meaning | Deletion Policy |
| :---: | --- | --- |
| **A** | Fully reproducible build artifacts (Cargo targets, old packaging build staging/work dirs, redundant `.venv`s) | Safe Phase 2 candidate (after explicit owner approval) |
| **B** | Re-downloadable or auto-rebuilt caches (OpenVINO GPU `.cl_cache` blobs, Podman builder layers, Cargo crate registry, test GUI caches) | Selective Phase 2 candidate (distinguish obsolete v4.0/probe caches from active v4.1 caches needed to avoid multi-GB rebuilds) |
| **C** | Unique patches, test harnesses, verification logs, export scripts, and documentation | **KEEP** (and back up critical items to Git; Stage 4 patches already archived in `docs/patches/pause-20270101/`) |
| **D** | Models, release archives, and special binary artifacts requiring separate verification | **DO NOT DELETE** without separate explicit permission |
| **E** | Unknown, shared across projects, or potentially valuable data | **DO NOT TOUCH** |

---

## 2. Detailed Breakdown of Primary ArcVoice Cache Directories (~42.9 GiB)

### 2.1 `~/.cache/arcvoice-v4-spike` (`25 GiB`)

| Subpath | Size | Class | Contents & Role | Phase 2 Recommendation |
| --- | ---: | :---: | --- | --- |
| `v4-target/` (`debug/` `9.3 GiB`, `release/` `1.1 GiB`) | `11 GiB` | **A** | Obsolete v4.0 Cargo build artifacts (v4.1 uses `~/.cache/arcvoice-41/target`) | **Candidate for removal** (`11 GiB`) |
| `ov_cache/` (`gigaam_py`, `gigaam_rs`, `whisper_rs`, `phase1_hw`) | `4.4 GiB` | **B** | Phase 0/1 spike OpenVINO GPU shader caches | **Candidate for removal** (`4.4 GiB`) |
| `podman-storage/` + `podman-run/` | `2.8 GiB` | **B** | Cached Podman builder images (Debian/Ubuntu/Fedora) reused by `ARCVOICE_REUSE_BUILDERS=1` for Stage 7 offline packaging | **Keep** until Stage 7 packaging finishes (or rebuild online later) |
| `cli_cache/` | `2.0 GiB` | **B** | Historical v4.0 CLI OpenVINO shader cache | **Candidate for removal** (`2.0 GiB`) |
| `gui_smoke_cache/` | `883 MiB` | **B** | Historical v4.0 GUI smoke shader/mesa cache | **Candidate for removal** (`883 MiB`) |
| `target-fedora/`, `target-debian13/`, `target-ubuntu24/` | `2.3 GiB` (`~776 MiB` x 3) | **A** | Historical v4.0 cross-distro Podman Cargo `release` targets | **Candidate for removal** (`2.3 GiB`; Stage 7 rebuilds from v4.1 sources) |
| `podman-rustup/` | `582 MiB` | **B** | Cached Rustup toolchain for offline Podman Stage 7 builds | **Keep** for Stage 7 offline packaging |
| `openvino/` (`tar.gz` `137 MiB` + extracted) | `530 MiB` | **B / D** | Official Intel OpenVINO `2026.5.1.0` archive + extracted runtime used by `check-install` | **Keep** (referenced by v4.1 `env` & `check-install`) |
| `cargo-home/` | `366 MiB` | **B** | Offline Cargo crate registry (`CARGO_HOME` in `~/.cache/arcvoice-41/env`) | **Keep** (required for `--offline` builds/tests) |
| `dist-v4/` | `122 MiB` | **D** | Verified v4.0.0 release packages + trimmed OpenVINO `.tar.zst`/`.tar.gz` + `SHA256SUMS.txt` | **Keep** (read-only v4.0.0 reference & packaging runtime input) |
| `cargo-target/` | `119 MiB` | **A** | Compiled Phase 0 `rust-spike` release binary | **Candidate for removal** (`119 MiB`) |
| `appimage-runtime/` | `924 KiB` | **B** | AppImage `runtime-x86_64` stub reused by Stage 7 packaging | **Keep** |
| `audio/` | `700 KiB` | **C** | Public test audio fixtures (`ru_sample.wav`, `en_sample.wav`) | **Keep** (required by v4.1 tests) |
| `gigaam-export/` | `428 KiB` | **C / D** | `export_gigaam.py`, `modeling_gigaam.py`, `ru_feats.npy`, `ru_feat_len.npy`, `rust_tokens.txt` (unique export scripts & reference tensors, not in Git) | **Keep** |
| `layer-shell-sysroot/` | `212 KiB` | **B / C** | Local `gtk4-layer-shell` pkg-config sysroot (`PKG_CONFIG_PATH` in v4.1 `env`) | **Keep** (required to compile `dev/v4.1` without changing host packages) |
| `rust-spike/` | `36 KiB` | **C** | Original Phase 0 Rust prototype (`Cargo.toml`, `Cargo.lock`, `src/main.rs`) | **Keep** |

### 2.2 `~/.cache/arcvoice-41` (`12 GiB`)

| Subpath | Size | Class | Contents & Role | Phase 2 Recommendation |
| --- | ---: | :---: | --- | --- |
| `probe/legacy-ov/` | `4.9 GiB` | **B** | Pre-AUD-014 unbounded shader cache comparison snapshot (`whisper-v3`, `whisper-turbo`, `gigaam-v3`) | **Candidate for removal** (`4.9 GiB`) |
| `probe/{cache-bounded,cache-reusekernels,cache-maskdyn,cache-reuse,large-size,whisper-size,incr,trial*,size,*.o,*.rmeta}` | `1.2 GiB` | **A / B** | Completed AUD-012 / AUD-014 benchmark shader caches and temporary rustc `.o` objects (keep `probe/*.py`, `probe/*.rs`, `probe/*.log`, `probe/packaging/` `~900 KiB`!) | **Candidate for targeted removal** (`~1.15 GiB`, preserving `probe/packaging/` and scripts/logs) |
| `target/` | `4.1 GiB` | **A** | Active v4.1 `CARGO_TARGET_DIR` (`debug/` artifacts reused by `cargo test --offline`) | **Keep** during active v4.1 development (rebuilding takes time; removable only if pausing long-term) |
| `gui-cache/` | `1.3 GiB` | **B** | Isolated Sway GUI shader/font/mesa caches for v4.1 tests | Optional Phase 2 candidate (`1.3 GiB`, auto-regenerates on next GUI test) |
| `tools/` (`36 MiB`), `cache/` (`26 MiB`), `compare-*` (`44 MiB`) | `106 MiB` | **B / C** | Local extracted helper tools (`bsdtar`, etc.), active XDG cache, and comparison binaries (`b3b43d3` vs `18a3b77`) | **Keep** |
| `logs/` (`1.4 MiB`, 234 files), `gui/` (`248 KiB`), `pause-20270101/` (`16 KiB`), root helper scripts (`~150 KiB`) | `~1.8 MiB` | **C** | Complete Stage 1–3 verification evidence, private Sway harness, and Stage 4 pause patches (patches also archived in Git under `docs/patches/pause-20270101/`) | **Keep** |

### 2.3 `~/.cache/arcvoice-v3.bak` (`5.9 GiB`) & `~/.cache/arcvoice` (`4 KiB`)

| Path | Size | Class | Contents & Role | Phase 2 Recommendation |
| --- | ---: | :---: | --- | --- |
| `~/.cache/arcvoice-v3.bak/ov_cache` | `2.8 GiB` | **B / D** | Pre-migration OpenVINO GPU shader cache (`gigaam-v3`, `whisper-turbo`, 1,136 files) | **Hold** — explicit owner permission required before touching `arcvoice-v3.bak` |
| `~/.cache/arcvoice-v3.bak/whisper` | `1.6 GiB` | **B / D** | Legacy v3 Whisper GPU shader cache (49 `.cl_cache` files) | **Hold** — explicit owner permission required |
| `~/.cache/arcvoice-v3.bak/cache_linux` | `1.6 GiB` | **B / D** | Legacy v3 `cache_linux` GPU shader cache (47 `.cl_cache` files) | **Hold** — explicit owner permission required |
| `~/.cache/arcvoice-v3.bak/*.log` | `24 KiB` | **C** | Legacy v3/v4 logs | **Keep** |
| `~/.cache/arcvoice/arcvoice.log` | `4 KiB` | **C** | Active host v4.0.0 runtime log | **Keep** (active installation) |

---

## 3. Related QA Directories, Dev Profiles & Shared Caches

### 3.1 Antigravity Brain QA Directories (`~/.gemini/antigravity/brain/`)

| Brain Conversation Directory | Size | Belongs to ArcVoice? | Class | Contents & Disposition |
| --- | ---: | :---: | :---: | --- |
| `fc4a1176-7a59-45e3-b0a7-f2a51cc402fc/scratch/qa_isolated/` | `9.4 GiB` | **Yes (v3 QA)** | **B** (`7.3 GiB` shader caches) + **D** (`2.3 GiB` `qwen3-fp16-int8` weights) | Isolated v3 QA environment (`cache/arcvoice/{qwen3,whisper}` `4.1 GiB`, `nogpu_ru/cache` `1.6 GiB`, `nogpu_en/cache` `1.6 GiB`, `data/arcvoice/models/qwen3-fp16-int8-bb0740b326c4a687` `2.3 GiB`). **Hold** — QA evidence and unique local Qwen3 weight copy; do not delete without explicit approval. |
| `bb03f8f7-bff3-4616-bb8d-ba4570953f75/` | `4.1 MiB` | **Yes** | **C** | Contains `arcvoice_openvino_crash_report.md` (Arc B580 `libopencl-clang.so.16` SIGSEGV analysis during GigaAM compilation). **Keep.** |
| `bbcc50db-8813-4613-b64e-6ad66add31fd/` (`1.7 MiB`), `d875e2af-d748-47f8-905e-ae41793f4266/` (`7.8 MiB`) | `9.5 MiB` | **Yes** | **C** | Historical v4.0.0 release notes drafts. **Keep.** |
| `bb87f368-b16f-4a08-bfea-9d158f171e60/` (`4.9 GiB`), `ec3644c4-2cff-4e55-a97b-aa4788c84ca6/` (`1.5 GiB`) | `6.4 GiB` | **NO** (`brt-packages` / BRT-AptManager) | **E** | Unrelated project. **Strictly excluded — never touch.** |

### 3.2 Redundant Test Profiles in `~/AI-Models/arcvoice-v4.1-dev/gui/` (`4.2 GiB`)

| Path Group | Size | Class | Notes |
| --- | ---: | :---: | --- |
| `gui/large/` | `2.9 GiB` | **D** | **Unique local copy** of full `Whisper Large-v3 FP16`. **Do NOT delete.** |
| `gui/gpu2/` | `145 MiB` | **D** | Persisted GPU profile referenced by `docs/HANDOFF.md` (`worker-test`, `kill-idle.py`, `tray-test.py`, `natural.py`). **Keep.** |
| `gui/{runtime1,recovery1,j1net,j1gpu,j1diag,diag1,diag2}/` (7 dirs x `145 MiB`) | `1.0 GiB` | **B / D** | Completed Stage 1–3 GUI test profiles containing duplicated copies of extracted compact OpenVINO runtime. Hold for explicit approval. |
| `gui/{cpu1,cpu2,cpu3,j1cpu}/` (4 dirs x `44 MiB`) | `176 MiB` | **B / D** | Completed CPU test profiles containing duplicated copies of TinyASR `en-ru-uk`. Hold for explicit approval. |

### 3.3 Superseded v3 Source Tree Build Outputs (Inside Old Working Copies)

| Path | Size | Class | Notes |
| --- | ---: | :---: | --- |
| `~/ai/gemini/ArcVoice/{packaging,dist,.venv}` | `3.1 GiB` | **A / D** | v3.0.0 build staging (`1.9 GiB`), `dist/` (`801 MiB`, duplicates `release-ready`), `.venv` (`504 MiB`). Hold until owner approves retiring old v3 trees. |
| `~/ai/grok and other/BRT-Build/BRT-ArcVoice/{dist,packaging}` | `1.5 GiB` | **A / D** | Early v3 packaging `dist/` (`804 MiB`) and `packaging/` (`656 MiB`). Hold for explicit approval. |
| `~/ai/gemini/ArcVoice v3.1.0/.venv` | `500 MiB` | **A** | Unused legacy Python `.venv` inside the pre-consolidation v4.1 checkout. Hold for explicit approval. |
| `~/ai/deepseek/BRT-Portfolio/BRT-ArcVoice/.venv` | `504 MiB` | **A** | Legacy v3 `.venv` inside superseded checkout. Hold for explicit approval. |

### 3.4 Shared System / Cross-Project Caches (Out of Scope)

- `~/.cache/uv` (`2.7 GiB`), `~/.cache/huggingface` (`142 MiB`), `~/.cache/neo_compiler_cache` (`185 MiB`), `~/.cache/mesa_shader_cache` (`52 MiB`), `~/.cache/pip` (`31 MiB`) — shared across multiple projects/apps (**Class E**, do not touch).
- `~/.cache/brt-aptmanager-target` (`7.8 GiB`), `~/.cache/BRT-Inference` (`7.2 GiB`), `~/.cache/brt-disktrace-ui-target` (`3.0 GiB`) — belong to other BRT projects (**strictly forbidden to touch**).

---

## 4. Phase 2 Cleanup Execution Record (Completed 2027-01-01)

With explicit owner authorization, Phase 2 cleanup was executed after verifying zero active ArcVoice/Podman/Sway processes (`ps`, `lsof`), Btrfs subvolume boundaries (`@home`, `@home_cache`), and creating the compact local archive `~/ai/gemini/ArcVoiceGlobal/local-archive/pre-cleanup-unique-20270101.tar.gz` (`1.1 MiB`, `SHA-256: fd11ef31...`). Because ArcVoice development is paused indefinitely, reproducible v4.1 build caches were also removed to maximize free space while preserving everything needed to rebuild cleanly from scratch.

### 4.1 Removed Targeted Paths

- **Tier 1 & v4.1 build/packaging caches (`~/.cache/arcvoice-v4-spike`):** `v4-target` (`11 GiB`), `ov_cache` (`4.4 GiB`), `podman-storage` (`2.8 GiB`, reset via `podman system reset --force`) + `podman-run`, `cli_cache` (`2.0 GiB`), `gui_smoke_cache` (`883 MiB`), `target-fedora` (`776 MiB`), `target-debian13` (`776 MiB`), `target-ubuntu24` (`775 MiB`), `podman-rustup` (`582 MiB`), `openvino/openvino_genai_ubuntu24_2026.5.1.0_x86_64` (`~393 MiB` extracted duplicate; `.tar.gz` preserved), `cargo-home` (`366 MiB`), `cargo-target` (`119 MiB`).
- **Tier 1 & active v4.1 build/GUI caches (`~/.cache/arcvoice-41`):** `probe/legacy-ov` (`4.9 GiB`), `target` (`4.1 GiB`), `gui-cache` (`1.3 GiB`), `probe/{large-size,cache-bounded,cache-reusekernels,cache-maskdyn,cache-reuse,whisper-size,incr,trial,trial2,size,tiny-ffi.rmeta,trial.*.rcgu.o}` (`~1.15 GiB`), `cache` (`26 MiB`), `compare-18a3b77` (`24 MiB`), `compare-b3b43d3` (`20 MiB`).
- **Tier 2 legacy shader caches:** `~/.cache/arcvoice-v3.bak/{ov_cache,whisper,cache_linux}` (`5.9 GiB`, logs preserved) and `~/.gemini/antigravity/brain/fc4a1176-7a59-45e3-b0a7-f2a51cc402fc/scratch/qa_isolated/{cache,nogpu_ru/cache,nogpu_en/cache}` (`7.3 GiB`; unique `qwen3-fp16-int8` model weights `2.3 GiB` preserved).
- **Tier 2 completed QA profiles:** 58 completed test profiles under `~/AI-Models/arcvoice-v4.1-dev/gui/` (`~1.3 GiB`; `gui/large/` holding the sole local copy of Whisper Large-v3 FP16 was strictly preserved).
- **Tier 2 superseded source trees (`~6.1 GiB`):** `~/ai/gemini/ArcVoice v3.1.0`, `~/ai/gemini/ArcVoice`, `~/Проекты/ArcVoice`, `~/ai/deepseek/BRT-Portfolio/BRT-ArcVoice` (+ `.BRT-ArcVoice-git-backup.fgd9oA`), and `~/ai/grok and other/BRT-Build/BRT-ArcVoice`.

### 4.2 Verified Disk Space Results (`df` and remaining `du`)

| Metric / Path | Before Phase 2 | After Phase 2 | Notes |
| --- | ---: | ---: | --- |
| `/dev/nvme0n1p2` used (`df`) | `221 GiB` (`236,873,678,848 B`, 48%) | `192 GiB` (`205,911,261,184 B`, 42%) | **`28.84 GiB` (`30.96 GB`) physical space reclaimed** (`compress=zstd:3`; `/home/.snapshots` retains prior `@home` snapshot extents until Snapper expiry) |
| `/dev/nvme0n1p2` available (`df`) | `240 GiB` (`257,266,647,040 B`) | `269 GiB` (`287,884,214,272 B`) | **`+28.51 GiB` (`+30.62 GB`) net free space** |
| `~/.cache/arcvoice-v4-spike` | `25 GiB` | `260 MiB` | Retained: `openvino/*.tar.gz` (`137 MiB`), `dist-v4/` (`122 MiB`), `appimage-runtime/`, `audio/`, `gigaam-export/`, `layer-shell-sysroot/`, `rust-spike/` |
| `~/.cache/arcvoice-41` | `12 GiB` | `39 MiB` | Retained: `tools/` (`36 MiB`), `logs/` (`1.4 MiB`), `probe/` (`952 KiB` incl. `packaging/` + scripts/logs), `gui/` (`248 KiB`), `pause-20270101/`, `env`, helper scripts |
| `~/.cache/arcvoice-v3.bak` | `5.9 GiB` | `24 KiB` | Retained: `arcvoice.log`, `arc_voice_linux.log` |
| `~/.cache/arcvoice` | `4.0 KiB` | `4.0 KiB` | Untouched active host v4.0.0 log |
| `~/AI-Models/arcvoice-v4.1-dev` | `4.2 GiB` | `2.9 GiB` | Retained: sole Whisper Large-v3 FP16 in `gui/large/`, `catalog-pinned.json`, `probe/gigaam-masked/` |
| `~/AI-Models/speech` | `2.1 GiB` | `2.1 GiB` | Untouched: Whisper Turbo, GigaAM-v3, TinyASR, both Silero VAD files (SHA-256 verified) |
| `~/.gemini/antigravity/brain/fc4a1176-...` | `9.4 GiB` | `2.3 GiB` | Retained: sole local `qwen3-fp16-int8` weights + QA scripts/audio/config |
| `~/ai/gemini/ArcVoiceGlobal` | `~9.5 MiB` | `11 MiB` | Sole canonical repo `BRT-ArcVoice` + `local-archive/pre-cleanup-unique-20270101.tar.gz` (`1.1 MiB`) + `GEMINI.md` |
| Host v4.0.0 (`~/.local/share/arcvoice`, `~/.config/arcvoice`, `/usr/bin/arc-voice`) | `438 MiB` + `4 KiB` | `438 MiB` + `4 KiB` | Untouched and intact |

### 4.3 Rebuilding From Scratch When Resuming

Because `cargo-home`, `target`, `podman-storage`, and `podman-rustup` were cleared:
1. Source `~/.cache/arcvoice-41/env` as before (`layer-shell-sysroot`, `audio/`, `gigaam-export/`, `tools/`, `dist-v4/`, and `openvino/*.tar.gz` remain in place).
2. Run an online `cargo fetch --locked` once to repopulate `$CARGO_HOME` from `Cargo.lock` before using `--offline` test helpers.
3. For Stage 7 packaging, `packaging/build_all.sh` will automatically rebuild Podman builder images from `packaging/Containerfile.*` into `$V4/podman-storage`. No rebuild was triggered after cleanup so the reclaimed space remains free.
