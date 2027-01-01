# BRT™ ArcVoice 4.1.0 roadmap

**2027-01-01 · Stage 4 PAUSED AT OWNER REQUEST · Release blocked**

The independent baseline passed on the development build at `3977eed`. The offline suite passed 125 tests. Private Sway profiles verified CPU and GPU setup, restart, all four engine variants, migration, cancellation and recovery. See [the baseline evidence](v4.1_features.md#independent-baseline-recheck--2027-01-01). The [pause checkpoint](HANDOFF.md#pause-checkpoint--2027-01-01) records two expected failures for continuous listening and the local test patch. Packaged gates and manual acceptance remain open.

[Resume instructions](HANDOFF.md) · [Current defect and feature register](v4.1_features.md#section-h--410-execution-record) · [Original release gates](v4.1_features.md#section-g-sequential-v410-stabilization-plan--mandatory-release-gates)

Work continues in the existing `release/v4.1.0` checkout. Stage 1 passed its development workflows. Packaged gates remain pending. v4.0.0 is a published pre-release. v3.0.0 remains the stable version. The original v4.0 milestones and measurements are historical context in `git show b3b43d3:docs/ROADMAP.md` and [v4 features](v4_features.md). They do not establish 4.1 acceptance.

## 1. Restore first launch — VERIFIED ON DEVELOPMENT BUILD

- [x] Preserve the audit at `ed85301`, confirm the baseline and isolate builds and fixtures.
- [x] Detect both nested runtime layouts, validate dependencies and load Core and GenAI explicitly. Test extraction and Intel GPU enumeration with both archives. See `15729e4`.
- [x] Correct Intel byte counts, remove the zero-size retry, share proxy and CA policy, test cancellation and reject linked download targets. See `01aba59` and `18a3b77`.
- [x] Finish the AUD-002 installer and AUD-001 GUI verification. Use pinned compact and official sources, validated staging, requested storage, disk checks and safe recovery.
- [x] Resolve first-run activation and onboarding in AUD-003–005 together with the necessary store and state work from AUD-007/009/016. Demonstrate immediate CPU and GPU activation after download or import, accurate badges, cleared banners, automatic catalog and offline retry.
- [x] Pass separate clean-XDG CPU and Intel GPU workflows on private Sway using loopback HTTPS fixtures. Require meaningful text from fixtures, a restart and a second successful inference.

## 2. Stabilize existing behavior — VERIFIED ON DEVELOPMENT BUILD

The transport and archive work above also resolves AUD-006/019 and new AUD-022/024 at their tested boundaries.

- [x] Finish app-owned transfers and transactional TinyASR.
- [x] Finish model repair and safe deletion. Exercise configured CLI transcription for every existing engine.
- [x] Unify CLI/GUI resolution and recover after GPU worker termination.
- [x] Finish privacy-safe diagnostics, address cold GigaAM stalls and silence handling, bound live memory and shader cache usage.
- [x] Complete UI state and locale synchronization, literal replacements, asynchronous KDE integration, smoke isolation, IPC and file hardening, write reduction and documentation alignment.
- [x] Exercise each issue at the relevant integration boundary and retain regressions. Use Section H for item-level evidence.

## 3. Independent recheck — VERIFIED ON DEVELOPMENT BUILD

- [x] Verify first run, upgrades, import/reset, concurrency, restart and interruption safety. Inject network, disk, worker and resource failures only into owned test fixtures.
- [x] Review privacy, accessibility, localization, hotplug behavior, clipboard preservation, UI responsiveness and resource release. Register additional findings with priority, impact, fix and test evidence.
- [x] Before enabling feature development, resolve blockers and pass automated CPU, GPU, migration and resilience baseline workflows with clean XDG roots and no `ARCVOICE_*` overrides. The owner explicitly allows later manual sign-off.

## 4. Deliver the three v4.1.0 features — PAUSED

- [ ] On resumption, start with the missing Silero and initial waiting state tests. Implement optional continuous listening with explicit start/stop, waiting HUD, speech gating, bounded resources, safe clipboard use and no repeated insertions.
- [ ] Full Whisper Large-v3 Live on Arc B580, measured against Batch for quality, punctuation, latency, throughput and memory.
- [ ] GigaAM-v3 Live improvements beyond the cold-start fix, informed by actual IR inputs and state support.

Each feature needs its own regressions and hardware or fixture evidence. Document concrete technical blockers and attempted alternatives. Keep unverified functionality out of stable claims.

## 5. Polish UX and performance — OPEN

- [ ] Check both locales and native GTK/libadwaita behavior across setup, manager, settings, file transcription, engine changes, microphones, shortcuts, HUD, tray, history and dictionary. Include accessible labels, keyboard navigation and recovery actions.
- [ ] Compare cold and warm runs, time to first partial, finalization, quality, CPU, RSS, per-worker VRAM and disk writes. Use the same audio across comparable engines.

## 6. Run comprehensive regression — OPEN

- [ ] Repeat all baseline gates after feature integration. Run offline, opt-in hardware, isolated GUI and CLI tests, extended speech/silence loops, model switches, cancellation and repeated worker failures.
- [ ] Resolve warnings, distinguish device background load from released worker allocations and report untested environments. Keep owner-only checks separate.

## 7. Build and verify final artifacts — OPEN

- [ ] Align versions, provenance, dependency notices, both READMEs and bilingual local release notes. Pin the exact source archive for PKGBUILD.
- [ ] Use local, RAM-limited Podman builds. Produce Debian 13/14 and Ubuntu 24.04 DEBs, Fedora RPM, AppImage, portable tarball, Arch PKGBUILD, compact runtime assets and `SHA256SUMS.txt`. Keep 4.0 artifacts read-only and use separate 4.1 output.
- [ ] Check reproducibility, checksums, dynamic dependencies, commands, desktop integration files, notices, absent development paths and conflicting files. Extend and run `packaging/audit_packages.py`. Test install, upgrade, removal and actual CPU/GPU workflows with final artifacts in isolation. Record target desktops not exercised.

## 8. Owner acceptance — MANUAL ACCEPTANCE REQUIRED

- [ ] Complete Section F and all five gates in [the main register](v4.1_features.md). Supply exact manual steps and artifact hashes for the tested candidate. Record owner decisions explicitly.
- [ ] Leave publication, merging, pushing, host installation and stable promotion to separate explicit authorization. This checkout has no 4.1 release candidate.

## Planned for v4.2.0

On 2026-12-31 the owner moved [NVIDIA Parakeet TDT 0.6B v3](v4.2_features.md) to v4.2.0. Its integration, models, license review and acceptance tests are excluded from the v4.1.0 release gates.

## Engineering authority and constraints

The next agent may independently implement small and medium improvements with measurable value to reliability, security, performance, usability, diagnosis or testability. Simplify architecture where a concrete product issue warrants it. Record the reason, benefit and verification for material changes. Avoid scope expansion, cosmetic rewrites, disproportionate dependencies and speculative architecture. Preserve Rust, GTK4, Relm4, libadwaita, Wayland and OpenVINO.

Use the [handoff storage and safety rules](HANDOFF.md#authority-and-boundaries). No new worktree, Git history rewrite, changes to other projects, host system configuration, physical microphone use or publication. Keep diagnostic downloads and model-bearing profiles in the dedicated AI-Models area. Build packages with local Podman only.
