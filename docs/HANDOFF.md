# BRT™ ArcVoice 4.1.0 development handoff

**2027-01-01 · Consolidated on `dev/v4.1` · Stage 4 PAUSED AT OWNER REQUEST · Release NO-GO**

The independent baseline passed on the development build at `3977eed` and was re-verified after repository consolidation on `dev/v4.1` (`125 passed; 0 failed; 26 ignored` offline Rust tests, `6/6` packaging unit tests, `0` compiler warnings). Private Sway profiles verified CPU and GPU setup, restart, all four engine variants, migration, cancellation and recovery. See [the baseline evidence](v4.1_features.md#independent-baseline-recheck--2027-01-01). The owner paused development after the first two continuous listening tests reproduced missing behavior. Packaged gates and manual acceptance remain open.

## Consolidation & cleanup update · 2027-01-01 (Phase 2 completed)

- **Canonical GitHub branch:** `dev/v4.1` on `https://github.com/root-keeper/BRT-ArcVoice` (`main` at `b3b43d3` / `v4.0.0` remains untouched).
- **Sole canonical local working copy:** `~/ai/gemini/ArcVoiceGlobal/BRT-ArcVoice` (clean SHA-256 clone preserving all 59 linear commits from `b3b43d3` -> `a3390a7`, plus consolidation documentation and archived Stage 4 patches). All five superseded local working trees (`~/ai/gemini/ArcVoice v3.1.0`, `~/ai/gemini/ArcVoice`, `~/Проекты/ArcVoice`, `~/ai/deepseek/BRT-Portfolio/BRT-ArcVoice`, `~/ai/grok and other/BRT-Build/BRT-ArcVoice`) were retired in Phase 2 after archiving unique local artifacts into `~/ai/gemini/ArcVoiceGlobal/local-archive/pre-cleanup-unique-20270101.tar.gz` (`1.1 MiB`, SHA-256 verified).
- **Build caches cleared (development paused indefinitely):** Reproducible Cargo (`target`, `cargo-home`), Podman (`podman-storage`, `podman-rustup`), shader (`ov_cache`, `gui-cache`, `probe/legacy-ov`, `arcvoice-v3.bak`), and 58 completed QA profiles (including `gpu2`) were cleared in Phase 2 (`~28.8 GiB` physical Btrfs space freed; `~/.cache/arcvoice*` reduced from `~42.9 GiB` to `~299 MiB`). **When resuming**, run online `cargo fetch --locked` once to repopulate `$CARGO_HOME` before using `--offline` helpers, and re-seed any needed isolated Sway GPU profile from the preserved local runtime archives (`$V4/dist-v4/` and `$V4/openvino/*.tar.gz`).
- **Preserved local dependencies & models:** `~/AI-Models/speech/` (Whisper Turbo, GigaAM-v3, TinyASR, both Silero VAD variants), `~/AI-Models/arcvoice-v4.1-dev/gui/large/` (sole local Whisper Large-v3 FP16 copy), `$V4/{dist-v4,openvino/*.tar.gz,audio,gigaam-export,layer-shell-sysroot,appimage-runtime,rust-spike}`, `$AV/{env,check*,gui,logs,tools,pause-20270101,probe/packaging}`, and the active host v4.0.0 installation (`/usr/bin/arc-voice`, `~/.local/share/arcvoice`, `~/.config/arcvoice`) are all intact.
- **Archived Stage 4 patches in Git:** Both draft patches (`continuous-tests.patch` and `continuous-draft.patch`) are versioned under [`docs/patches/pause-20270101/`](patches/pause-20270101/). Both apply cleanly (`git apply --check`) and remain unapplied.
- **Companion consolidation docs:**
  - [`docs/DEVELOPMENT_STATUS.md`](DEVELOPMENT_STATUS.md) — verified facts, test results, hypotheses, and pause state
  - [`docs/CONSOLIDATION.md`](CONSOLIDATION.md) — GitHub/local tree audit, forensic verdict on `~/Проекты/ArcVoice`, and Phase 2 retirement record
  - [`docs/MODELS_AND_RUNTIMES.md`](MODELS_AND_RUNTIMES.md) — local and upstream model/runtime inventory
  - [`docs/CACHE_INVENTORY.md`](CACHE_INVENTORY.md) — A–E cache classification, Phase 2 cleanup record, and rebuild-from-scratch notes

## Pause checkpoint · 2027-01-01

The last tested source commit is `3977eed`. The baseline evidence is committed in `8e53127`, followed by pause checkpoint `a3390a7` and the `dev/v4.1` consolidation documentation commits. All 29 defect entries have development verification. No 4.1 feature has shipped. No jobs remain active. The source and test trees match the tested commit.

Two draft tests ran against the baseline. In `watch-missing-red.log`, the controller invoked the simulated capture factory once with an invalid Silero file. In `listen-cpu-red.log`, TinyASR entered `recording:` immediately instead of waiting for speech. The second test stopped at that assertion. Its later clipboard, repeated speech, stop and cancellation assertions have yet to run. Neither test used the physical microphone.

After the owner resumes work, begin with the two tests below. Their archived patch (`docs/patches/pause-20270101/continuous-tests.patch`, matching `$AV/pause-20270101/continuous-tests.patch`) applies cleanly to this checkout and is excluded from the passing suite. The separate `continuous-draft.patch` contains incomplete configuration and session sketches with unresolved references. Leave it out of builds.

## Resume in this checkout

**Current feature scope, updated by the owner on 2026-12-31.** Finish continuous listening, full Whisper Large-v3 Live and GigaAM-v3 Live optimization in v4.1.0. [Parakeet TDT 0.6B v3 is planned for v4.2.0](v4.2_features.md). Leave its downloads, implementation and verification for that release. The original four-item scope below describes the earlier transfer only.

Use a fresh Bash shell on the same host. These commands inspect the canonical `dev/v4.1` checkpoint without changing Git state.

```bash
cd ~/ai/gemini/ArcVoiceGlobal/BRT-ArcVoice
git status --short --branch
git log -9 --oneline
git log -1 --format='%H %s'
git remote get-url origin
source ~/.cache/arcvoice-41/env
```

To reproduce the two expected failures after resuming, use the isolated environment above. Apply the test patch only once.

```bash
git apply --check docs/patches/pause-20270101/continuous-tests.patch
git apply docs/patches/pause-20270101/continuous-tests.patch
bash "$AV/check" resume-vad --test integration_full_app continuous_listening
TEST_TINY_MODEL="$SPEECH/tinyasr" TEST_ASR_RU="$V4/audio/ru_sample.wav" \
  bash "$AV/check" resume-listen --test regression_continuous -- --ignored --test-threads=1 --nocapture
```

### Earlier transfer history

- Remote `https://github.com/root-keeper/BRT-ArcVoice.git` matched the local base at intake. Remote HEAD, `main` and `v4.0.0` resolved to `b3b43d3`. This checkout uses SHA-256 Git object IDs. At the original pause the last code commit was `18a3b77`. The register and roadmap commit is `5fe726e`. The handoff commit is its immediate child, `docs: checkpoint the local 4.1 development handoff`. Recover the exact checkpoint ID even after later commits with `git log -1 --format='%H %s' --fixed-strings --grep='docs: checkpoint the local 4.1 development handoff'`.
- The original transfer included all pending source and test changes. No patch, stash, rebase or other checkout is needed. Leave any later changes intact. All build, download and test jobs for this checkpoint finished. No automatic task was scheduled.
- Read [AGENTS.md](../AGENTS.md), then [Section H of the register](v4.1_features.md#section-h--410-execution-record) for status by item, evidence and acceptance, and [the roadmap](ROADMAP.md) for the eight stages. The original backlog and complete audit through Section G are preserved byte for byte as a prefix from `ed85301`, including the owner's previously uncommitted changes. Consult Section B for the existing reproductions. Historical 4.0 measurements and build notes remain in `git show b3b43d3:docs/HANDOFF.md` and [v4 features](v4_features.md).

### Repeating the independent baseline

Use the same private GUI helper with new short profiles for `clip-recover.py`, `migration-stage.py`, `cpu.py install`, `gpu.py install import`, `recovery.py`, `whisper.py whisper-turbo init import` and `whisper.py whisper-v3 init import`. The j1 profiles and logs are retained. The worker test and `kill-idle.py` require a profile that already completed the GigaAM setup. Keep the diagnostic profile cache separate when measuring log content. Run `bash "$AV/check-install"` for both real runtime archives. The historical `check-ledger.py` counts apply only to the initial 24-item checkpoint.

## Historical scope and evidence at the first pause

| Work | VERIFIED | IMPLEMENTED | IN PROGRESS | OPEN |
| --- | --- | --- | --- | --- |
| Original 21 defects | 006, 019 | 001 | 002, 011, 021 | 003–005, 007–010, 012–018, 020 |
| Three new P1 findings | 022, 024 | — | — | 023 |
| Four features | — | — | — | All four |
| Total of 28 items | 4 | 1 | 3 | 20 |

No P0 has passed its full user workflow. **Zero of five release gates passed.** Gate 4 has partial transport and extraction evidence. Gates 1–3 and 5 are open. Section F requires owner acceptance. Current Live behavior still lacks dedicated always-on listening. Full Whisper Large-v3 Live, GigaAM-v3 Live optimization and Parakeet TDT 0.6B v3 integration have no implementation commits. Existing experimental Turbo and GigaAM Live support predates 4.1.

### Changes and design decisions

- `ed85301` and `b02b487` preserve the original audit and set up local stabilization. `f018c8e` records early runtime evidence. `5fe726e` aligns the register, roadmap, agent rules, [architecture](ARCHITECTURE.md), [asset provenance](MODEL_SOURCE.md) and [license review scope](LICENSE_AUDIT.md). The previous license report is for v3. Audit the final Rust dependency graph and notices before packaging.
- `15729e4` limits `src/asr/openvino_rt.rs` discovery to known library layouts and two wrappers. It checks ELF64 x86-64 headers, Core and GenAI libraries and C APIs, GPU plugin, IR and GGUF frontends, tokenizers and TBB. An explicitly chosen root may be a symlink. Search skips linked child directories and staging. Structural checks alone cannot prove loadability. Preloading in dependency order handles Intel binaries without RUNPATH. Explicit C API binding removes unsafe process-wide loader environment changes (AUD-022). `OnceLock` caches success or failure for one process. Use a fresh worker to change runtimes.
- `15729e4` also adds `src/store/archive.rs`. Private sibling staging, member and payload bounds, delayed links, archive-root hard links and a final rename protect existing data (AUD-019). Re-extraction checks existing content and refuses conflicting files. Synthetic ELF fixtures in `tests/support/runtime.rs` support discovery tests only. Never load these fixtures as code.
- `01aba59` corrects the Intel length in `src/store/mod.rs` and the caller in `src/ui/models_dialog.rs`. Removing its unconditional zero-size retry preserves cancellation and the original error. This commit is a partial AUD-002 fix.
- `18a3b77` completes the transport change across `Cargo.toml`, `Cargo.lock` and `src/store/{http,downloader,hf_catalog}.rs`. Reqwest 0.12.28 with native rustls roots handles upper/lower-case HTTP, HTTPS, ALL and NO proxy variables. The shared policy rejects HTTPS downgrades and hides request URLs in transport errors. Run its synchronous adapter on a background thread outside a running Tokio runtime. It polls cancellation during pending network I/O. The catalog caller still has no cancellation interface.
- `18a3b77` checks exact 206 ranges and lengths, restarts on 200, retries a rejected range once on 416 and refuses unknown sizes. The caller must check the digest. The baseline wrote through a dangling symlink or hard link into a neighboring test file (AUD-024). The revised downloader refuses both before mutation. This protects the final path component. The installer still needs to check managed parents.

## Original transfer sequence (historical)

1. **Write a failing AUD-023 regression in `tests/regression_runtime.rs`.** Use `runtime::write_runtime` or the existing nested archive fixture under a temporary `XdgPaths.runtime_dir_managed`. Start with a saved `custom_runtime_dir` pointing to a missing folder. Demonstrate that a newly verified managed install must be selectable and survive restart without changing external files. Add the separate invalid explicit CLI `--runtime-dir` case, which must report an actionable error. Run `bash "$AV/check" stale-runtime-red --test regression_runtime` before changing production code.
2. `discover_runtime` now uses `custom_dir.unwrap_or(&xdg.runtime_dir_managed)`. With no override the managed runtime resolves. With a stale saved override it disappears, a regression from `15729e4` confirmed by the before/after probe. `btn_rt_clear` currently provides a manual reset. Distinguish a stale preference, a deliberate override and the selected managed root. Make recovery visible and support explicit reset or use of the verified install. Check `btn_rt_download` and `btn_rt_clear` in `src/ui/models_dialog.rs`, `resolve_startup_plan` and `RefreshModels` in `src/controller.rs`, and `src/main.rs` for CLI parity. Avoid silent substitution.
3. **Complete AUD-002 in the store.** The GUI still uses only Intel and `xdg.runtime_dir_managed`. It calls `extract_archive_safe` with a dummy cancellation flag and no layout validation. Use a per-install lock, the chosen storage root, pinned compact Zstandard metadata and a documented Intel fallback for availability failures only. Never retry cancellation, insufficient space, digest or layout failure as another source. Reserve compressed and staged space. Keep resumable partials separate. A corrupt file of the right size is currently reused on every attempt. Recover only owned transfer data after a failed digest check.
4. Pass the real cancellation flag and a layout validator to `extract_staged`. Its format selection needs a recognized archive suffix. Validate a single extracted root before publication, preserve previous installations, report progress through verified completion, then refresh the registry. Test interruption, cancel during extraction, incorrect hash, low space, malformed HTTP, offline recovery, manager close/reopen and restart. Repeat both real archives and the clean GUI path for AUD-001.
5. Next address AUD-003–005 and the dependent AUD-007/009/016 work. Move transfer lifetime outside the dialog, make TinyASR installs transactional and reconcile inventory, engine state and UI on install, import or reset. Prove `NoModel → LoadingModel → Ready` with accurate Active indicators and cleared banners. Keep the recommended pack visible before catalog completion. Then follow the roadmap for the remaining defects and independent recheck.

## Local environment

The host runs Debian Forky/sid on x86-64 with KDE Plasma 6 Wayland, an Intel Arc B580 visible to OpenCL, 12 logical CPUs and 15 GiB RAM. Rust and Cargo are 1.99.1. The installed `/usr/bin/arc-voice` belongs to `brt-arcvoice 4.0.0-1` and was left in place. The checkout has a separate debug binary at `$CARGO_TARGET_DIR/debug/arc-voice`.

The Bash environment file above and diagnostic helpers are local to this host, outside Git. Keep them and the logs for the next session.

- `AV=/home/fqu/.cache/arcvoice-41` holds helpers, logs, locally extracted tools and `target`. `V4=/home/fqu/.cache/arcvoice-v4-spike` holds prior fixtures and build caches. The environment reuses `CARGO_HOME=$V4/cargo-home`, sets `CARGO_TARGET_DIR=$AV/target`, three jobs and zero dev/test debug info. Keep `PKG_CONFIG_PATH=$V4/layer-shell-sysroot/usr/lib/x86_64-linux-gnu/pkgconfig` for the local layer-shell development files.
- `M=/home/fqu/AI-Models/arcvoice-v4.1-dev` holds the pinned catalog, `xdg/{config,data}`, `run` and `tmp`. The helper directs XDG config, data, runtime, TMPDIR and HF_HOME there, uses `$AV/cache` for XDG cache and unsets `ARCVOICE_*`, `LD_LIBRARY_PATH`, the display variables and the session bus address. Create a fresh empty profile for each clean-start test. These variables alone do not isolate desktop input or portals. Use a private compositor and bus, simulated input and fixture audio. Avoid running the full ignored hardware suite on the host. `tests/hw_regression.rs` includes host paths and desktop interaction. The 4.1 smoke launcher disables portals, discovery and the real output sink. Keep GUI tests isolated regardless.
- Existing models under `/home/fqu/AI-Models/speech` (`$SPEECH`) include `tinyasr`, `whisper-large-v3-turbo-fp16-ov` and `gigaam-v3-e2e-rnnt-ov`. Full Large-v3 and Parakeet were absent at intake. At this checkpoint the resumed GUI has installed Large-v3 under `$M/gui/large/data/arcvoice/models/whisper-v3-220761e60602a5ca694c409d5f424563b75d6820`. Reuse this exact model. `$M/catalog-pinned.json` records TinyASR revision `0b8ad96c026b90e3d47e20fa2b3d7b0c87a68239`. The resumed application pins that revision.
- Reuse `$V4/audio/{ru_sample.wav,en_sample.wav}` and `$V4/gigaam-export/{ru_feats.npy,rust_tokens.txt}` read-only. The Intel runtime is `$V4/openvino/openvino_genai_ubuntu24_2026.5.1.0_x86_64` with a sibling `.tar.gz`. The compact archives are under `$V4/dist-v4/`. Local SHA-256 values and payload sizes are in [MODEL_SOURCE.md](MODEL_SOURCE.md). HTTP lengths matched the Intel archive (142,799,953 bytes) and compact Zstandard archive (35,013,106 bytes).

## Historical checks before the first pause

These commands refer to the first transfer. The ledger script checks historical counts only. Use fresh log names to preserve the original evidence.

```bash
source /home/fqu/.cache/arcvoice-41/env
bash "$AV/check" resume-offline
bash "$AV/check-runtime"
python3 "$AV/check-proxy.py"
python3 "$AV/compare.py"
"$CARGO_TARGET_DIR/debug/arc-voice" --search-tinyasr fr
```

- `$AV/check` runs `cargo test --locked --offline`. Results progressed from 52 to 57 to 62 passes. `$AV/logs/{checkpoint-suite,handoff-final}.log` both show 62 passed, 0 failed and 18 ignored. One vendored warning remains for `LangInfo.code0` in `third_party/tinyasr/src/model.rs`. The 17 historical hardware tests were not run on this branch. Earlier failing reproductions are in `rt-red.log`, `rt-env-red.log` and `net-red.log`.
- `check-runtime` runs the new opt-in test separately for each archive with `TEST_OV_ARCHIVE` and the latest compiled runtime test binary. Both archives passed extraction, nested discovery, loading and GPU enumeration without changing loader variables. `checkpoint-runtime.log` records 1.35 s and 7.02 s for entire tests. No ASR latency or quality was measured.
- `cli-proxy.log` records 38 live catalog packs, failure with unreachable upper/lower-case HTTPS and ALL proxies and success with bypass. `loopback-policy.log` and `handoff-proxy.log` record HTTP proxy, rejected untrusted TLS and successful CONNECT with a child-only test CA. No system CA changes. `upstream.log` contains asset measurements.
- `compare.py` replays the fixed `compare-b3b43d3` and `compare-18a3b77` binaries built from `compare.rs`. `checkpoint-comparison.log` and `handoff-comparison.log` reproduce AUD-023 and demonstrate AUD-024 protection using disposable fixtures. These binaries do not follow later source changes. `check-ledger.py` verified the original audit prefix, item counts and evidence at this checkpoint.
- The eight entries in the old `$V4/dist-v4/SHA256SUMS.txt` passed checksum verification. They belong to 4.0.0. **No 4.1 packages were built or accepted.** The 4.1 build now requires a separate empty output directory. Preserve the existing assets. Run `packaging/audit_packages.py` and installation, upgrade, removal and functional tests against actual new packages in isolation.

## Remaining acceptance

Stages 1–3 passed on the development build. After resumption, follow [the roadmap](ROADMAP.md) and Sections F–H of the register. Complete the three Stage 4 features, then repeat setup, migration, interruption, long-session, performance, localization and GUI checks with the integrated code and the actual local packages. Refresh the Arch source pin at the packaging checkpoint. Manual owner acceptance and separate publication authorization remain outstanding.

## Authority and boundaries

- The next agent may make proportionate small and medium improvements beyond the audit for reliability, usability, performance, safety, diagnostics and testability. Record the practical reason, benefit and evidence. Avoid speculative rewrites, excessive dependencies and unrelated scope. Preserve Rust, GTK4, Relm4, libadwaita, OpenVINO and Wayland. Keep project artifacts in English, localize the UI in English and Russian and communicate with the owner in Russian.
- Stay in the same branch and checkout. Keep small local commits and update the register, roadmap and handoff. No new worktree, push, main merge, protection change, history rewrite, publication or modification of old releases. Leave `legacy/` and other projects untouched.
- Keep all new models, weights, packs, ASR files, partial transfers, diagnostic OpenVINO downloads and model-bearing profiles under `$M`. Preserve owner data and reuse existing models read-only. Limit writes, duplicated downloads and shader caches. Keep heavy build output outside the checkout. Never put host paths in shipped code or general tests. Build final packages locally with Podman, never GitHub Actions. Keep weights and runtime libraries out of application packages.
- No physical microphone capture, host package replacement, user data changes or system, desktop, network, VPN, DNS, firewall, udev or group changes without separate permission. Restrict fault injection to owned test processes and disposable data. No stable designation before owner approval. Publication requires separate explicit authorization.

### Isolated GUI verification, resumed session

Run `bash "$AV/gui/run" PROFILE python3 -u "$AV/gui/drive.py" install` with a **new short** profile name under `$M/gui`. The helper starts a separate Bubblewrap mount and PID namespace, private D-Bus with only accessibility activation, headless Sway and a temporary XDG hierarchy. It exposes the render node only, checks that input injection and sound devices are absent, and uses an HTTPS loopback fixture server with child-local trust. Owned logs are in `$AV/logs`; the isolated shader cache is `$AV/gui-cache`. No host input is allowed. Only run AT-SPI and wtype through this helper. The runtime1 profile downloaded the compact asset via the actual Models button, selected the outer folder, then imported the read-only GigaAM directory. It remained in NoModel for 20 seconds, recorded in gpu-activation-red.log. The earlier stale lock and stale listener tests failed during concurrent subprocess creation in smoke-suite.log and smoke-ipc-final.log. See smoke-ipc-separated.log and ipc-repeat.log for the correction.

### First-run results

The current GUI driver scripts in `$AV/gui` use the isolated launcher above. Run `cpu.py install`, `recovery.py` and `migration.py` in different new short profiles. The successful logs are cpu3.log, recovery1.log and migration2.log. The first debug CPU runs exceeded a 20 second test budget while still transcribing. Optimizing only the TinyASR crate in dev reduced CLI inference to 1.114 seconds for 11.29 seconds of Russian. CPU recognition included errors near the end. Acceptance checked reference words rather than exact match. The GPU profile gpu2 persists for the test-child-only kill.py reproduction. Do not run these scripts against a host desktop.

Use `bash "$AV/gui/run" gpu2 bash "$AV/gui/worker-test"` for the ignored GigaAM recovery test, then `kill-idle.py` via the same isolated launcher. Do not relink test binaries during another cargo test run. The overlapping worker-suite run hit a transient executable permission error, then worker-suite2 completed in isolation.

### Full Whisper and Turbo, resumed session

The full Large-v3 model is installed **only** under `$M/gui/large/data/arcvoice/models/whisper-v3-220761e60602a5ca694c409d5f424563b75d6820`. Use the existing files, including in later model imports. The GUI resumed a staged transfer using ten digest-matched small assets shared with the read-only Turbo tree, downloaded the remaining files directly from the pinned HF revision and verified all 19 files. large-direct.log records 3,099,049,743 bytes including the receipt. The GPU shader caches are in the excluded cache subvolume. Large-v3 and Turbo GUI profiles `large` and `turbo` select the runtime from `gpu2`. No ARCVOICE overrides. Use `bash "$AV/gui/run" large bash "$AV/gui/cli-batch" whisper-v3` or run `whisper.py whisper-v3` through the same launcher. The English and Russian Batch audio fixtures passed on both variants. large-activation.log records 19.837 s including the runtime chooser and cold compile, then 1.007 s on restart. The sampled inference worker peaked at 3,926,368 KiB resident VRAM in fdinfo and exited on quit. This does not measure total device usage or idle unloading. See cli-large-gui.log, cli-turbo-gui.log and cli-cpu-gui.log for machine transcripts of the public samples. Treat fixture transcripts separately from application diagnostics.

Use `bash "$AV/check-cold" NEW_LOG_NAME` for the isolated fresh-driver GigaAM regression, or `bash "$AV/check-infer" NEW_LOG_NAME whisper` for Turbo silence tests. Keep the existing caches. Temporary graph experiments in `$M/probe` and comparison scripts/logs in `$AV/probe` are diagnostic only. Fully static encoder dimensions produced an OpenCL resource error in an experiment and must not be used. The pinned graph uses a bounded dynamic dimension. See cold-mask3.log. The first call from a completely empty driver cache is slower than the second pass. GPU cache file counts distinguish transient active files and retained files after releasing the last lease.

Use the private Sway launcher for `langcheck.py empty` or `tray-test.py` on new empty profiles, and `tray-test.py idle` on the existing gpu2 profile. `watcher.py` serves only the private D-Bus. The virtual pointer test helper `$AV/gui/click` is restricted to that nested session and uses the [wlroots virtual pointer protocol](https://github.com/swaywm/wlr-protocols/blob/master/unstable/wlr-virtual-pointer-unstable-v1.xml). The fixture uses 1400 × 960. The `xe-usage` helper reads the kernel's device-wide memory estimate through the render node. Keep device usage distinct from per-process resident bytes.

Use the isolated GUI launcher with `dictionary.py` or `dict-fail.py` on new empty profiles. For the natural GigaAM idle test use `natural.py` on a new profile. It reads the private gpu2 config and sets one minute only in the new profile. In idle1.log the parent held 0 KiB resident GPU memory, the original and new child each held 726452 KiB, and device-wide estimates before, during first use, after idle and after exit were 2134188, 2926112, 2195724 and 2153996 KiB respectively.


## Current packaging inputs

Local Podman preflight passed in `podman-check1.log` using the previous builder images and toolchains. The host lacks rpm. Add `$AV/probe/packaging/local/usr/bin` to PATH for the locally unpacked bsdtar. Use the existing cargo registry, targets, AppImage stub and the read-only, SHA-256 checked compact runtime pair. The source pin covers tracked build inputs, tests and packaging files except PKGBUILD itself. Refresh after source changes at the packaging checkpoint. No host package installation is needed.

```bash
source /home/fqu/.cache/arcvoice-41/env
export PATH="$AV/probe/packaging/local/usr/bin:$PATH"
export ARCVOICE_CACHE_BASE="$V4" ARCVOICE_RUNTIME_ASSETS="$V4/dist-v4"
export ARCVOICE_REUSE_BUILDERS=1 ARCVOICE_OFFLINE=true
export ARCVOICE_DIST_DIR="$M/releases/4.1.0-$(git rev-parse --short HEAD)"
python3 -m unittest discover -s packaging
python3 packaging/source_archive.py --pin
python3 packaging/source_archive.py
bash packaging/build_all.sh
```

Record the updated PKGBUILD in a local commit. The installer continues to use the verified published v4.0.0 runtime asset and its upstream Intel fallback. Every 4.1 application package is built in Podman. Release files include a separate source archive alongside PKGBUILD. Keep builds local.
