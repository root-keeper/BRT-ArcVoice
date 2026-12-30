# AGENTS.md — Engineering Rules & Context for AI Agents

This file defines mandatory rules, architectural invariants, and navigation pointers for any AI coding agent working on **BRT™ ArcVoice**.

---

## 1. Documentation Map (Read First)

| Document | Purpose |
| --- | --- |
| [docs/HANDOFF.md](docs/HANDOFF.md) | Current state, exact local paths, pending owner actions, and next step to resume work |
| [docs/v4_features.md](docs/v4_features.md) | Canonical v4 feature requirements, confirmed scope, explicit exclusions, and Phase 0 benchmark results |
| [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) | v4 Rust + GTK4/Relm4 system design, traits, dataflows, Wayland/HUD/runtime loading, and XDG layout |
| [docs/ROADMAP.md](docs/ROADMAP.md) | Phased execution plan (Phase 0–4 + Post-v4 backlog) with acceptance criteria and tracked tech debt |
| [docs/MODEL_SOURCE.md](docs/MODEL_SOURCE.md) | Model provenance, Hugging Face links, pinned revisions, licenses, SHA-256 digests, and OpenVINO runtime URLs |
| [docs/LICENSE_AUDIT.md](docs/LICENSE_AUDIT.md) | GPL-3.0-or-later license audit, third-party compatibility rules, and icon provenance |

---

## 2. Mandatory Project Policies

### 2.1 Language Policy
- **English is mandatory** for all source code comments, docstrings, documentation, commit messages, changelogs, build scripts, and technical artifacts.
- **Communicate with the project owner in Russian** unless explicitly requested otherwise.
- User-facing UI strings must follow the application localization system (Russian and English preserved and extensible).

### 2.2 Platform & Hardware Policy
- **Linux Wayland only.** Windows support is permanently dropped; existing historical Windows scripts remain untouched in `legacy/`.
- **Target distros:** Ubuntu 24.04 LTS+ (`glibc 2.39`, `GTK 4.14`, `libadwaita 1.5`), Debian 13 (Trixie)+, Debian 14 (Forky), Fedora, and Arch Linux.
- **Target hardware:** Intel Arc GPU (OpenVINO) + x86-64 CPU fallback (Telegram TinyASR). Do **not** propose or implement NVIDIA CUDA or AMD ROCm backends (untestable by the owner).

### 2.3 Git & Migration Policy
- Work **locally on the current branch (`main`)** — **NEVER run `git push`** unless explicitly instructed by the project owner.
- Do **not** delete or modify archived code in `legacy/` or `legacy/v3/`. Write all new v4 Rust code outside `legacy/`.
- Keep `GEMINI.md` untracked (it is in `.gitignore`).

### 2.4 Snapper / Btrfs Host Storage Rules (Owner Machine)
On the owner's Debian 14 host, `/home` is snapshotted by Btrfs/Snapper, while `/home/fqu/AI-Models` and `/home/fqu/.cache` are excluded subvolumes:
- **NEVER** store downloaded models, OpenVINO C++ runtimes, Hugging Face caches, Python export venvs, or heavy Cargo build caches under `~/.local/` or inside the Git checkout during development/testing.
- Store models strictly under `/home/fqu/AI-Models/speech/`.
- Store OpenVINO test runtimes, shader caches, temp venvs, and spike build artifacts strictly under `/home/fqu/.cache/`.

### 2.5 Licensing & Packaging Compliance
- First-party code and icons (`assets/icon_*.png`) are licensed under **`GPL-3.0-or-later`**.
- **NEVER bundle ASR model weights** into the Git repository or binary packages. Upstream model licenses remain separate (`Whisper Turbo`: MIT, `Whisper Large-v3`: Apache-2.0, `GigaAM-v3`: MIT, `TinyASR`: Apache-2.0).
- **NEVER bundle OpenVINO `.so` binaries** into application packages in v4 (delivered on-demand via SHA-256-verified download from inside the app, preserving Intel's `LICENSE` and `*-third-party-programs.txt`).
- When vendoring `tinyasr` source code into `third_party/tinyasr/` (~764 KB pure Rust, excluding `models/`), preserve its upstream `LICENSE` (`Apache-2.0`) and attribution.

---

## 3. Architectural & Scope Guardrails

- **GUI stack:** Rust + **GTK4 + Relm4 + `libadwaita 1.5+`**, following **GNOME Human Interface Guidelines (HIG)**. Never apply web-only frontend design skills (e.g., `gemini-frontend-design`) to native GTK4 desktop UI.
- **Crate dependency pitfall:** Always use crates.io `openvino = "0.11.2"` and `openvino-genai = "0.11.2"` with `features = ["runtime-linking"]` — **NEVER** point Cargo to the `intel/openvino-rs` git repository (it recursively clones multi-GB submodules like `oneDNN`/`level-zero`). Similarly, never depend on `dkaraush/tinyasr` via git URL (it clones 3.3 GB of committed model weights); use vendored `third_party/tinyasr/` until `0.2.0` publishes to crates.io.
- **OpenVINO `dlopen` pitfall:** Intel's official `.so` files ship without `RPATH`/`RUNPATH`. Runtime archives built for ArcVoice must patch `RUNPATH=$ORIGIN` via `patchelf` (and/or preload dependent `.so` libraries in order) so `runtime-linking` works without system-wide installation.
- **GigaAM-v3 IR pitfall:** `v3_e2e_rnnt_encoder` outputs `encoded_len` as **`i32`** (not `i64`), and features must be C-contiguous `[1, 64, T]` `f32`.
- **Do NOT re-introduce explicitly rejected scope:**
  - No `Qwen3-ASR` (`1.7B` or `0.6B`), no C++ shim, no Python worker.
  - No automatic terminal window detection for `Ctrl+Shift+V`.
  - No manual "Release VRAM now" button (`Quit` and Batch-mode idle auto-unload cover this).
  - No Qwen context presets, no chime volume slider, no per-recording GNOME notification spam.
