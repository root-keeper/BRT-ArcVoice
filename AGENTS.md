# AGENTS.md — Engineering Rules & Context for AI Agents

This file defines mandatory rules, architectural invariants, and navigation pointers for any AI coding agent working on **BRT™ ArcVoice**.

---

## 1. Documentation Map (Read First)

| Document | Purpose |
| --- | --- |
| [docs/HANDOFF.md](docs/HANDOFF.md) | Start here for the 4.1.0 checkpoint, local setup, evidence and next action |
| [docs/v4_features.md](docs/v4_features.md) | Canonical v4 feature requirements, confirmed scope, explicit exclusions, and Phase 0 benchmark results |
| [docs/v4.1_features.md](docs/v4.1_features.md) | Original backlog and independent audit, current status in Section H, mandatory gates in Sections F–G |
| [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) | v4 Rust + GTK4/Relm4 system design, traits, dataflows, Wayland/HUD/runtime loading, and XDG layout |
| [docs/ROADMAP.md](docs/ROADMAP.md) | Eight-stage 4.1 stabilization, development and acceptance plan |
| [docs/MODEL_SOURCE.md](docs/MODEL_SOURCE.md) | Model provenance, Hugging Face links, pinned revisions, licenses, SHA-256 digests, and OpenVINO runtime URLs |
| [docs/LICENSE_AUDIT.md](docs/LICENSE_AUDIT.md) | Historical v3 license review, icon provenance and outstanding 4.1 notice checks |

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
- Continue locally on the existing `release/v4.1.0` branch in this checkout. Do not create another branch or worktree. Keep small local commits and record progress in Section H, HANDOFF and ROADMAP. No pushes, merges into main, protection changes, history rewrites or release publication.
- Follow the owner mandate and safety boundaries in `docs/HANDOFF.md`. Do not capture the physical microphone, change the host or replace its installed package. Use local Podman for release builds. Owner acceptance remains mandatory.
- The owner permits proportionate improvements with demonstrable product value. Resolve first-launch blockers and pass automated baseline workflows before implementing the three v4.1.0 features. [Parakeet TDT 0.6B v3](docs/v4.2_features.md) is planned for v4.2.0. Preserve the historical audit.
- Do **not** delete or modify archived code in `legacy/` or `legacy/v3/`. Write all new v4 Rust code outside `legacy/`.
- Keep `GEMINI.md` untracked (it is in `.gitignore`).

### 2.4 Snapper / Btrfs Host Storage Rules (Owner Machine)
On the owner's Debian 14 host, `/home` is snapshotted by Btrfs/Snapper, while `/home/fqu/AI-Models` and `/home/fqu/.cache` are excluded subvolumes:
- **NEVER** store downloaded models, OpenVINO C++ runtimes, Hugging Face caches, Python export venvs, or heavy Cargo build caches under `~/.local/` or inside the Git checkout during development/testing.
- Existing `~/AI-Models/speech/` files are read-only. Keep all new weights, language packs, ASR assets, downloads and partials, diagnostic OpenVINO downloads and model-bearing test profiles under `~/AI-Models/arcvoice-v4.1-dev/` on the owner host.
- Keep Cargo targets, shader caches, temporary virtual environments, build artifacts and local tooling under `~/.cache/`. See the handoff for the isolated session environment. Never hardcode these host paths in shipped code or general tests.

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
  - No manual "Release VRAM now" button (`Quit`, Batch-mode idle auto-unload, and isolated `--gpu-worker` termination cover this).
  - No Qwen context presets, no chime volume slider, no per-recording GNOME notification spam.

---

## 4. Adding a New ASR Model or Language (Contributor / Fork Guide)

ArcVoice v4 is structured so new engines or languages can be added without refactoring the UI or pipeline orchestration:

1. **Register the model ID & capabilities** in `src/asr/mod.rs`:
   - Add a variant to `ModelKind` (e.g., `ParakeetTdt06bV3`), update `from_id()` / `id()`, and fill `capabilities_for()` (`device`, `supports_live_native`, `supports_live_experimental`, `supports_context_biasing`, `max_chunk_sec`).
2. **Implement `AsrBackend`** in a new module `src/asr/<model>_backend.rs`:
   - Implement `kind()`, `capabilities()`, `supported_languages()`, `transcribe_batch()`, and optionally `start_stream()` (reusing `src/asr/live_window.rs` for batch-oriented engines).
3. **Wire GPU isolation (if OpenVINO/GPU-based)** in `src/asr/gpu_worker.rs` and `src/controller.rs`:
   - Handle the new `ModelKind` inside `run_gpu_worker_main()` and verify resource release on exit with per-worker measurements and a device baseline.
4. **Add languages to the searchable catalog** in `src/languages.rs`:
   - Add missing `LanguageEntry` items (native script `native`, `en`, `ru`, ISO `code`, `aliases`) and extend `languages_for_model()` so the search popover automatically filters to the new model's languages.
5. **Add download manifest & UI metadata**:
   - Add pinned HF snapshot manifest in `src/store/mod.rs` (with `SHA-256` / Git blob digests — never bundle weights in Git).
   - Register display label and availability in `src/controller.rs` (`manifest_for_model`, `is_valid_model_dir`, `list_model_availability`) and `src/ui/app.rs` (`friendly_model_label`).
6. **Add tests**:
   - Offline mock tests in `tests/` (`cargo test`) + opt-in `#[ignore]` hardware verification in `tests/hw_regression.rs`.
