# BRT™ ArcVoice — v4.1 Development Consolidation Report

**Audit Date:** 2027-01-01
**Target Repository:** `https://github.com/root-keeper/BRT-ArcVoice` (public, `GPL-3.0-or-later`, SHA-256 Git object format)
**Preserved Stable/Pre-Release Branch:** `main` at `b3b43d3d3633a31dcb787c4b376957c12210ce368befa8b711b0e4ac336a1599` (tag `v4.0.0`, untouched)
**Consolidated Development Branch:** `dev/v4.1`

---

## 1. Executive Summary

This document records the complete forensic audit of the GitHub repository and all local BRT™ ArcVoice working trees discovered under `$HOME`, the selection of the canonical v4.1 development lineage, the preservation of unfinished Stage 4 work, and the resulting Git branch structure.

**Key Confirmed Findings:**

1. **GitHub baseline before consolidation:**
   - Default branch `main` (protected) pointed to `b3b43d3` (`v4.0.0` Pre-release). Tag `v3.0.0` (`0b5d77c`) remained the Latest stable release.
   - Remote branches present were `main`, `build/packaging-v3` (`3ce1ea9`), `dev/release-readiness-v3` (`9e2b8cd`), and `docs/translate-remaining-russian` (`53af225`).
   - Branch `dev/v4.1` did **not** exist on GitHub prior to consolidation.
2. **Canonical v4.1 basis:** `~/ai/gemini/ArcVoice v3.1.0` (formerly on local branch `release/v4.1.0`) is the sole active v4.1 development lineage. It has **59 clean linear commits** directly descending from `origin/main` (`b3b43d3` -> `a3390a7`), a clean working tree, SHA-256 object format matching GitHub, and full development verification across all 29 stabilization items (`AUD-001`–`AUD-029`).
3. **No unmerged unique source code in older trees:** Every other local ArcVoice checkout is an earlier v3.0.0 or pre-GitHub snapshot whose relevant code is already preserved in GitHub history (`09cba65`..`0b5d77c` and `legacy/v3/`).
4. **Canonical workspace established:** A clean canonical working copy was created at `~/ai/gemini/ArcVoiceGlobal/BRT-ArcVoice` on branch `dev/v4.1` preserving all 59 original SHA-256 commits without history rewriting or artificial merges.
5. **Unfinished Stage 4 patches preserved in Git:** Two draft patches from `~/.cache/arcvoice-41/pause-20270101/` (outside Snapper protection) were archived verbatim under [`docs/patches/pause-20270101/`](patches/pause-20270101/) so they are durably versioned without breaking the passing build or test suite.

---

## 2. Inventory of Discovered Local Trees

All ArcVoice source trees, release bundles, and historical backups found under `$HOME` (bounded traversal excluding Btrfs `.snapshots` and unrelated projects):

| Local Path | Disk Size | Git Format / Remote | Branch & HEAD | Merge-Base vs `main` (`b3b43d3`) | Working Tree State | Unique Code / Disposition |
| --- | ---: | --- | --- | --- | --- | --- |
| `~/ai/gemini/ArcVoice v3.1.0` | `510 MiB` (`500 MiB` `.venv`) | SHA-256 / `origin` -> GitHub | `release/v4.1.0` @ `a3390a7` (`main` @ `b3b43d3`) | `b3b43d3` (+59 commits ahead) | Clean (ignored `.venv`, `GEMINI.md`, `__pycache__`) | **Canonical v4.1 lineage.** Cloned intact into `~/ai/gemini/ArcVoiceGlobal/BRT-ArcVoice` as `dev/v4.1`. Keep untouched until Phase 2 approval. |
| `~/ai/gemini/ArcVoice` | `3.1 GiB` (`1.9 GiB` `packaging/`, `801 MiB` `dist/`, `504 MiB` `.venv`) | SHA-256 / `origin` -> GitHub | `docs/translate-remaining-russian` @ `53af225`; local `dev/release-readiness-v3` @ `14a0e31` | `0b5d77c` (v3.0.0) | Clean (ignored `.venv`, `dist/`, `packaging/{stage,work}`, `GEMINI.md`) | **No unique code.** `14a0e31` has zero tree diff against `0b5d77c` (`v3.0.0`) and `53af225` is already on `origin`. Superseded by `main`. |
| `~/Проекты/ArcVoice` | `506 MiB` (`.venv` + v3/Windows files) | SHA-1 / **No remote** | `master` @ `c6069f8` (2 commits: `7cb78a4`, `c6069f8`) | Unrelated pre-GitHub SHA-1 root | 7 modified tracked files + 3 untracked (`README-MIGRATION.md`, `SHA256SUMS`, `cache_linux` symlink) | **No unique functionality for v4.1.** See Section 3 forensic analysis below. |
| `~/ai/deepseek/BRT-Portfolio/BRT-ArcVoice` | `505 MiB` (mostly `.venv`) | SHA-256 / `origin` -> GitHub | `main` @ `8748fdd`; `codex/arcvoice-v3` @ `2a98d48` | Both `8748fdd` and `2a98d48` are ancestors of `main` | Clean (ignored `.venv`, `README-MIGRATION.md`, `SHA256SUMS`) | **No unique code.** Fully ancestor of `main`. Sibling `.BRT-ArcVoice-git-backup.fgd9oA` (`268 KiB`) holds only 1-commit initial backup (`26f6d8a`). |
| `~/ai/grok and other/BRT-Build/BRT-ArcVoice` | `1.5 GiB` (`804 MiB` `dist/`, `656 MiB` `packaging/`) | SHA-256 / `origin` -> GitHub | `build/packaging-v3` @ `3ce1ea9` | `8748fdd` (`3ce1ea9` is already on `origin/build/packaging-v3`) | Clean | **No unique code.** Early v3 packaging branch (PR #1, closed/superseded by PR #2 / `v3.0.0`). |
| `~/Archive-Staging/ResearchMultiLinux/sources/BRT-ArcVoice` | `820 KiB` | SHA-256 / `origin` -> GitHub | `main` @ `0b5d77c` (`v3.0.0`) | `0b5d77c` (ancestor of `main`) | Clean | **No unique code.** Clean v3.0.0 archive clone. |
| `~/ai/gemini/release-ready` | `801 MiB` | Non-Git release directory | — | — | Published v3.0.0 `.deb`, `.rpm`, `.tar.gz`, `RELEASE_NOTES.md`, `SHA256SUMS.txt` | **Release archive.** Preserve; do not delete without explicit approval. |
| `~/Downloads/ArcVoice-v4` | `3.6 MiB` | Non-Git download directory | — | — | `brt-arcvoice_4.0.0_debian13_amd64.deb` + `SHA256SUMS.txt` | **Duplicate of `dist-v4` artifact** (verified identical SHA-256 `c14be37c...`). Used for host package install. |
| `~/ai/archive/ArcVoice-legacy` | `16 KiB` | Non-Git archive directory | — | — | `arc_voice_linux.log`, `config_v3.json` | Historical v3 log/config backup. |

---

## 3. Forensic Analysis of `~/Проекты/ArcVoice`

Previous audits flagged `~/Проекты/ArcVoice` because it has no Git remote and showed seven modified tracked files (`GEMINI.md`, `README.md`, `arc_voice_linux.py`, `arc_voice_toggle.py`, `install_linux.sh`, `pyproject.toml`, `uv.lock`). Direct file-by-file comparison against GitHub history established their exact origin and purpose:

1. **Historical lineage:** `~/Проекты/ArcVoice` is the original local SHA-1 repository migrated from an earlier Fedora workstation (`README-MIGRATION.md`) before `root-keeper/BRT-ArcVoice` was created on GitHub.
   - Commit `7cb78a4` (`2026-11-19`) recorded the pre-Qwen Whisper-only baseline (Windows `.pyw`/`.exe` + initial Linux Python port).
   - Commit `c6069f8` (`2026-11-19`) added an early Fedora `Qwen3-ASR-1.7B` INT8 prototype to `arc_voice_linux.py`.
2. **Exact identity of the 7 modified working-tree files:**
   - Byte-for-byte comparison (`diff -u` / `cmp -s`) confirmed that **`arc_voice_linux.py`, `arc_voice_toggle.py`, `install_linux.sh`, `pyproject.toml`, `README.md`, and `uv.lock`** in the working tree of `~/Проекты/ArcVoice` have **0 diff lines** against GitHub's initial commit `09cba65` (`feat: introduce BRT ArcVoice`).
   - The 7th modified file (`GEMINI.md`) is local agent context (intentionally untracked in GitHub).
   - Among the remaining tracked files, `experiments/voice_typing_intonation.py` and `voice_typing.py` differ from `09cba65` only by trailing whitespace on blank lines; `.gitignore` lacks the later migration ignores; and `ArcVoice.exe`/`ArcVoiceV2.exe` are historical 11.8 KiB Windows wrappers dropped when migrating to Linux-only.
3. **Disposition of commit `c6069f8`:** The Qwen3-ASR v3 feature from `c6069f8` was subsequently restored and hardened on GitHub in commits `64ebb14`..`0b5d77c` (now archived under `legacy/v3/`), and `Qwen3-ASR` is explicitly excluded from ArcVoice v4/v4.1 per [`AGENTS.md`](../AGENTS.md) and [`docs/v4_features.md`](v4_features.md).
4. **Conclusion:** `~/Проекты/ArcVoice` contains **no unique code or functionality** missing from `dev/v4.1`. Its symlinks (`models/whisper-large-v3-turbo-fp16-ov` -> `~/AI-Models/speech/...` and `cache_linux` -> `~/.cache/arcvoice/cache_linux`) are legacy pointers. No files were deleted during Phase 1.

---

## 4. Consolidation Actions & Preserved Artifacts

1. **Canonical repository creation:**
   - Created `~/ai/gemini/ArcVoiceGlobal/BRT-ArcVoice` as a clean SHA-256 clone from `~/ai/gemini/ArcVoice v3.1.0` (`release/v4.1.0`) with `origin` configured to `https://github.com/root-keeper/BRT-ArcVoice.git`.
   - Verified `main` equals `origin/main` and tag `v4.0.0` at `b3b43d3d3633a31dcb787c4b376957c12210ce368befa8b711b0e4ac336a1599`.
   - Created branch `dev/v4.1` directly at `a3390a79cc618f27cb502b66a9e3eae6b10c128adae571d9f8f968cd375c8d64`, retaining all 59 v4.1 stabilization commits intact.
2. **Archived unfinished Stage 4 patches:**
   - Copied `~/.cache/arcvoice-41/pause-20270101/continuous-tests.patch` (8,280 bytes) and `~/.cache/arcvoice-41/pause-20270101/continuous-draft.patch` (2,956 bytes) into `docs/patches/pause-20270101/`.
   - Both patches apply cleanly via `git apply --check` against commit `a3390a7`.
   - They remain **unapplied** so `dev/v4.1` stays green (passing build and offline test suite) while safeguarding the owner's Stage 4 TDD starting point outside the un-snapshotted `@home_cache` subvolume.
3. **Unmodified historical trees and `main`:**
   - `main`, `v3.0.0`, `v4.0.0`, and existing remote branches were not modified.
   - No force-push, history rewrite, release creation, or deletion of old source trees occurred.

---

## 5. Phase 2 Retirement & Unique Local Archive (Completed 2027-01-01)

With explicit owner authorization, Phase 2 cleanup was executed after a second per-tree verification for unique commits, untracked/ignored files, local notes, and research artifacts:

1. **Compact local archive preserved outside Git:**
   - Path: `~/ai/gemini/ArcVoiceGlobal/local-archive/pre-cleanup-unique-20270101.tar.gz` (`1.1 MiB`, `SHA-256: fd11ef31903f004a34accebf69b3da247f87d8b02e575b75967462d935b48476`).
   - Contents: historical untracked `GEMINI.md` files from `ArcVoice v3.1.0`, `ArcVoice` (v3), and `Проекты/ArcVoice`; complete SHA-1 Git bundle (`proekty-arcvoice-sha1.bundle`) + working-tree diff (`working-tree-vs-c6069f8.diff`), `README-MIGRATION.md`, `SHA256SUMS`, logs, `config_v3.json`, `ArcVoice.exe`, `ArcVoiceV2.exe`, and `test_16k.wav` from `Проекты/ArcVoice`; v3 `.buildinfo.txt` / `SHA256SUMS.txt` metadata from `gemini/ArcVoice` and `BRT-Build/BRT-ArcVoice`; and a copy of `arcvoice_openvino_crash_report.md`.
2. **Superseded working trees removed:**
   - `~/ai/gemini/ArcVoice v3.1.0`, `~/ai/gemini/ArcVoice`, `~/Проекты/ArcVoice`, `~/ai/deepseek/BRT-Portfolio/BRT-ArcVoice` (plus `.BRT-ArcVoice-git-backup.fgd9oA`), and `~/ai/grok and other/BRT-Build/BRT-ArcVoice`.
   - Preserved untouched: `~/ai/gemini/release-ready` (`801 MiB`, v3.0.0 release packages), `~/Downloads/ArcVoice-v4` (`3.6 MiB`), `~/Archive-Staging/ResearchMultiLinux/sources/BRT-ArcVoice` (part of `ResearchMultiLinux`), and `~/ai/archive/ArcVoice-legacy` (`16 KiB`).
3. **Sole canonical working copy:** `~/ai/gemini/ArcVoiceGlobal/BRT-ArcVoice` (`dev/v4.1`, `git fsck --full` verified clean, synced with `origin/dev/v4.1`).
4. **Stage 4 feature work:** Paused indefinitely at owner request. Resume from `~/ai/gemini/ArcVoiceGlobal/BRT-ArcVoice` on branch `dev/v4.1`; see [`docs/HANDOFF.md`](HANDOFF.md) and [`docs/DEVELOPMENT_STATUS.md`](DEVELOPMENT_STATUS.md).
