> **Experimental / Unsupported — provided as is.** Linux is the only officially supported platform for BRT™ ArcVoice. Windows is not on the project roadmap.

# Experimental Voice Typing: Whisper + Qwen 2.5 1.5B (Intel Arc B580)

A two-model pipeline running fully on an **Intel Arc B580** GPU:
1. **Whisper Large-v3 Turbo (OpenVINO FP16)** — transcribes Russian speech in ~0.3–0.5 s.
2. **Acoustic module** — extracts audio properties (loudness in dB, micro-pauses, speaking rate).
3. **Qwen 2.5 1.5B Instruct (OpenVINO INT4)** — a compact language model (~900 MB) that compares the transcript and acoustic features in ~0.3 s to detect expressive intonation:
   * Returns a single tag in square brackets such as `[skeptically]`, `[thoughtfully]`, `[sarcastically]`, `[whispering]`, `[cheerfully]`, `[annoyed]`, etc. (Note: the experimental script prompt currently outputs Russian tags.)
   * If the speech is neutral or calm, outputs plain text without tags.

---

### Key notes:
* **The main script in `C:\Intel\whisper\` is NOT modified.**
* All files and models are stored **strictly inside `C:\Intel\whisper\`** (drive `E:` is untouched).
* Both models stay resident in Intel Arc B580 VRAM:
  * Whisper Turbo (~1.6 GB) + Qwen 1.5B (~0.9 GB) = **~2.5 GB total out of 12 GB VRAM**.
* **Hotkey:** **`Shift + Alt + D`** (avoids conflicting with the legacy script on `Shift + Alt + S`).

---

### Launch:
Run [start_experiment.bat](start_experiment.bat) on Windows (historical local path: `C:\Intel\whisper\experiments\start_experiment.bat`).
