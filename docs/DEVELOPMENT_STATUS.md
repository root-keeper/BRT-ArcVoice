# BRT™ ArcVoice — v4.1 Development Status

**Checkpoint Date:** 2027-01-01
**Branch:** `dev/v4.1` (canonical development line; `main` remains published `v4.0.0` Pre-release, `v3.0.0` remains Latest stable)
**Release Status:** **NO-GO (Stage 4 Paused at Owner Request)**

This document provides the high-level engineering status of **ArcVoice 4.1.0**, clearly separating **confirmed facts**, **engineering hypotheses / known limitations**, and **open decisions**. For the item-by-item defect ledger (`AUD-001`–`AUD-029`), consult [`docs/v4.1_features.md` (Section H)](v4.1_features.md#section-h--410-execution-record); for the eight-stage plan, consult [`docs/ROADMAP.md`](ROADMAP.md).

---

## 1. Confirmed Facts (Verified Evidence)

### 1.1 Codebase & Branch Consolidation
- **Base commit (`main` / `v4.0.0`):** `b3b43d3d3633a31dcb787c4b376957c12210ce368befa8b711b0e4ac336a1599` (unchanged).
- **Pre-consolidation development tip:** `a3390a79cc618f27cb502b66a9e3eae6b10c128adae571d9f8f968cd375c8d64` (59 linear commits ahead of `main`, carried intact from `release/v4.1.0`).
- **Stabilization scope:** All **29 tracked defects** (`AUD-001`–`AUD-021` from the independent audit + `AUD-022`–`AUD-029` discovered during stabilization) reached **development-verified** status across Stages 1–3.
- **Unfinished Stage 4 patches preserved:** The two owner-pause patches (`continuous-tests.patch` and `continuous-draft.patch`) are archived verbatim under [`docs/patches/pause-20270101/`](patches/pause-20270101/) and apply cleanly (`git apply --check`) to commit `a3390a7`.

### 1.2 Build, Test, and Packaging Checks (Verified 2027-01-01 on `dev/v4.1`)
Executed offline against `~/ai/gemini/ArcVoiceGlobal/BRT-ArcVoice` using `rustc 1.99.1` / `cargo 1.99.1`, reusing existing `CARGO_HOME` and `CARGO_TARGET_DIR` without modifying host packages or creating duplicate caches:

| Check | Command / Scope | Confirmed Result |
| --- | --- | --- |
| **Offline Rust build & test suite** | `cargo test --locked --offline` | **PASS** — `125 passed; 0 failed; 26 ignored`; **0 compiler warnings** |
| **Packaging unit tests** | `python3 -m unittest discover -s packaging -v` | **PASS** — `6/6` tests passed (`0.451s`) |
| **Stage 4 patch dry-run** | `git apply --check docs/patches/pause-20270101/*.patch` | **PASS** — both patches apply cleanly |
| **Formatting check** | `cargo fmt -- --check` | **Diff present** (exit 1; formatting differences exist in pre-consolidation commits, intentionally left untouched during consolidation) |
| **Static lint (`clippy`)** | `cargo clippy` | **Not run** — `cargo-clippy` component is not installed on host (host toolchain not modified per constraints) |
| **Arch `PKGBUILD` source pin** | `python3 packaging/source_archive.py` | **Expected drift** — `src/` and `tests/` changed in `30b1220`, `682d2a4`, `3977eed` after pin `93c3826`; refresh via `--pin` at Stage 7 |
| **Hardware / real microphone / host desktop GUI** | 26 `#[ignore]` opt-in tests (`hw_regression`, `regression_inference`, `regression_runtime`, `regression_worker`, etc.) | **Not re-run during consolidation** — require GPU hardware, local model fixtures, or isolated Wayland session; prior Stage 3 private Sway & Arc B580 evidence is recorded in `docs/v4.1_features.md` Section H (`j1*.log`) |

### 1.3 Stage Progress Summary

| Stage | Status | Notes |
| --- | --- | --- |
| **Stage 1: Restore first launch** | Verified (dev build) | Clean XDG CPU & Intel Arc GPU setup, runtime download/discovery, and activation verified on private Sway |
| **Stage 2: Stabilize existing behavior** | Verified (dev build) | `AUD-001`–`AUD-029` fixed with regression coverage |
| **Stage 3: Independent baseline recheck** | Verified (dev build) | Passed on `3977eed` (125 offline tests + isolated Sway profiles) |
| **Stage 4: v4.1.0 features (3 items)** | **PAUSED (0/3 shipped)** | Continuous listening (TDD red tests archived), Full Whisper Large-v3 Live, GigaAM-v3 Live optimization. Parakeet TDT moved to `v4.2.0` |
| **Stage 5–7: Polish, full regression, Podman packages** | **OPEN** | No 4.1 `.deb`/`.rpm`/AppImage/tarball packages built yet |
| **Stage 8: Manual owner acceptance (Section F)** | **MANUAL ACCEPTANCE REQUIRED** | Physical microphone, real KDE Plasma 6 Wayland paste/shortcuts/tray, and release sign-off remain pending |

---

## 2. Engineering Hypotheses & Technical Observations (Not Yet Fully Resolved)

1. **GigaAM-v3 Live encoder statelessness (Feature 3):** Read-only IR inspection shows 16 attention layers and no recurrent encoder state ports (only RNN-T decoder `h`/`c` `[1, 1, 320]` states exist). Achieving faster Live partial latency beyond the AUD-012 masked dynamic-bucket fix (`0.3561` cold / `0.2136` warm RTF on Arc B580) will likely require careful window/chunk reuse benchmarking rather than stateful encoder streaming, unless the model is re-exported.
2. **Intel Arc B580 OpenCL-Clang multithreaded compile SIGSEGV:** A preserved crash report (`arcvoice_openvino_crash_report.md` from `2026-12-30`) recorded a `SIGSEGV` inside `libopencl-clang.so.16!Compile` during parallel OpenVINO TBB kernel compilation on Battlemage (`BMG G21`) in the earlier `arcvoice-v4-spike gigaam` prototype. Whether `ov::compilation_num_threads(1)` or cached blobs fully eliminate this race under cold compilation on newer `libigc2` / `intel-opencl-icd` builds remains a diagnostic hypothesis to verify during Stage 4/6 GPU stress testing.
3. **Full Whisper Large-v3 Live feasibility (Feature 2):** Batch mode on Arc B580 (`1.101s` RU / `0.631s` EN for ~11 s clips, `~3.9 GiB` peak worker resident VRAM) is verified, but 32 decoder layers may impose higher tail latency under sliding-window Live decoding than Turbo; empirical measurement is required before removing the experimental flag.
4. **Desktop/portal portability beyond Debian 14 + KDE Plasma 6:** Automated GUI checks ran on headless Sway + private D-Bus. Actual `xdg-desktop-portal` GlobalShortcuts, clipboard timing under KDE Plasma 6 / GNOME, and physical PipeWire microphone capture remain unverified until Stage 8 owner testing.

---

## 3. Open Decisions & Current Pause State

1. **Phase 2 disk space cleanup — COMPLETED (2027-01-01):** Tier 1, Tier 2, and reproducible v4.1 build caches (`target`, `cargo-home`, `podman-storage`, `podman-rustup`, `gui-cache`), 58 completed QA profiles, legacy shader caches, and all 5 superseded source trees were removed with owner approval (`28.84 GiB` physical space reclaimed on `/dev/nvme0n1p2`; unique pre-cleanup files preserved in `~/ai/gemini/ArcVoiceGlobal/local-archive/pre-cleanup-unique-20270101.tar.gz`). See [`docs/CACHE_INVENTORY.md`](CACHE_INVENTORY.md).
2. **Stage 4 resumption timing (paused indefinitely):** When resuming in `~/ai/gemini/ArcVoiceGlobal/BRT-ArcVoice`, first repopulate `$CARGO_HOME` via online `cargo fetch --locked` before running offline test helpers, then start with `docs/patches/pause-20270101/continuous-tests.patch`.
3. **Code formatting & Clippy gate:** Decide whether to run a dedicated `cargo fmt` commit and install `clippy` before Stage 7 packaging.
4. **Release promotion:** Keep `v3.0.0` as Latest stable and `v4.0.0` as Pre-release until all five Stage 7/8 release gates and Section F manual checks pass for `v4.1.0`.
