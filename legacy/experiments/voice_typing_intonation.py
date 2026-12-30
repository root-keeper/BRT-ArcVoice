# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 ByReT (FqU)
# Experimental / Unsupported — provided as is.
import os
import sys
import time
import queue
import ctypes
import winsound
import threading
import numpy as np
import sounddevice as sf_sd
import pyperclip
import keyboard
import openvino_genai
from scipy.signal import resample_poly
from math import gcd

# Prevent HuggingFace from touching other drives or printing symlink warnings
os.environ["HF_HUB_DISABLE_SYMLINKS_WARNING"] = "1"
os.environ["HF_HOME"] = r"C:\Intel\whisper\cache\hf"
sys.stdout.reconfigure(encoding="utf-8")

# --- Paths & Configuration ---
BASE_DIR = r"C:\Intel\whisper"
WHISPER_MODEL = os.path.join(BASE_DIR, r"models\whisper-large-v3-turbo-fp16-ov")
QWEN_MODEL = os.path.join(BASE_DIR, r"experiments\models\qwen2.5-1.5b-int4-ov")
CACHE_DIR = os.path.join(BASE_DIR, "cache")

# Hotkey: Shift + Alt + D (to avoid clash with main Shift + Alt + S script)
HOTKEY = "shift+alt+d"
DEVICE = "GPU"
MIN_RMS_THRESHOLD = 0.002

SYSTEM_PROMPT = """<|im_start|>system
Ты эксперт по определению эмоционального тона и интонации речи.
Тебе даны распознанный ТЕКСТ и АКУСТИЧЕСКИЕ ПАРАМЕТРЫ (громкость, темп, паузы).
Твоя задача — определить, была ли у фразы выраженная интонация.

Правила:
1. Если фраза сказана с явной интонацией, выведи ТОЛЬКО ОДИН тег в квадратных скобках.
   Примеры тегов: [задумчиво], [скептически], [с сарказмом], [радостно], [шепотом], [раздраженно], [с удивлением], [воодушевленно].
2. Если интонация обычная, спокойная, деловая или нейтральная — выведи строго: [нет]
3. НЕ пиши никаких пояснений, только тег или [нет].<|im_end|>
"""

class SmartIntonationVoiceTyping:
    def __init__(self):
        self.is_recording = False
        self.audio_queue = queue.Queue()
        self.last_toggle_time = 0
        self.lock = threading.Lock()
        self.stream = None

        print("=" * 65)
        print("  Whisper Large-v3 Turbo + Qwen 2.5 1.5B (Intel Arc B580 XMX)")
        print("  Умный голосовой ввод с контекстным распознаванием интонаций")
        print("=" * 65)

        # 1. Load Whisper Large-v3 Turbo
        print(f"[*] [1/2] Загрузка Whisper Large-v3 Turbo на {DEVICE}...")
        t0 = time.time()
        self.whisper = openvino_genai.WhisperPipeline(
            WHISPER_MODEL,
            device=DEVICE,
            config={"CACHE_DIR": CACHE_DIR}
        )
        print(f"[+] Whisper готов за {time.time() - t0:.2f} сек!")

        # 2. Load Qwen2.5-1.5B-Instruct (INT4)
        print(f"[*] [2/2] Загрузка Qwen 2.5 1.5B (INT4) на {DEVICE}...")
        t0 = time.time()
        self.llm = openvino_genai.LLMPipeline(
            QWEN_MODEL,
            device=DEVICE
        )
        print(f"[+] Qwen 2.5 1.5B готов за {time.time() - t0:.2f} сек!")

        # 3. Audio input device
        try:
            default_idx = sf_sd.default.device[0]
            dev_info = sf_sd.query_devices(default_idx)
            self.input_device = default_idx
            self.samplerate = int(dev_info["default_samplerate"])
            print(f"[+] Микрофон: [{default_idx}] {dev_info['name']} ({self.samplerate} Гц)")
        except Exception as e:
            print(f"[!] Ошибка микрофона: {e}")
            self.input_device = None
            self.samplerate = 44100

        # Ready chime
        try:
            winsound.Beep(900, 80)
            winsound.Beep(1400, 120)
        except Exception:
            pass

        print(f"\n>>> Готово! Управление:")
        print(f">>> Нажмите [{HOTKEY.upper()}] чтобы НАЧАТЬ говорить.")
        print(f">>> Нажмите [{HOTKEY.upper()}] снова чтобы ВСТАВИТЬ текст с интонацией.")
        print(f">>> (Основной скрипт работает на Shift+Alt+S, этот — на Shift+Alt+D)\n")

    def _audio_callback(self, indata, frames, time_info, status):
        if self.is_recording:
            self.audio_queue.put(indata.copy())

    def start_recording(self):
        with self.lock:
            self.is_recording = True
            while not self.audio_queue.empty():
                try:
                    self.audio_queue.get_nowait()
                except queue.Empty:
                    break

            try:
                winsound.Beep(1200, 80)
            except Exception:
                pass

            self.stream = sf_sd.InputStream(
                samplerate=self.samplerate,
                channels=1,
                dtype="float32",
                device=self.input_device,
                callback=self._audio_callback
            )
            self.stream.start()
            print("[🔴 ЗАПИСЬ НАЧАТА...] Слушаю...")

    def stop_recording(self):
        with self.lock:
            if not self.is_recording:
                return
            self.is_recording = False
            try:
                winsound.Beep(800, 80)
            except Exception:
                pass

            if self.stream is not None:
                try:
                    self.stream.stop()
                    self.stream.close()
                except Exception:
                    pass
                self.stream = None

            print("[⏳ АНАЛИЗ РЕЧИ И ИНТОНАЦИИ (INTEL ARC B580)...]")

        chunks = []
        while not self.audio_queue.empty():
            try:
                chunks.append(self.audio_queue.get_nowait())
            except queue.Empty:
                break

        if not chunks:
            return

        audio = np.concatenate(chunks, axis=0).flatten()
        duration = len(audio) / self.samplerate
        if duration < 0.3:
            print("[!] Слишком короткая запись.")
            return

        rms = np.sqrt(np.mean(audio ** 2))
        if rms < MIN_RMS_THRESHOLD:
            print("[!] Тишина, отмена.")
            return

        # Resample to 16kHz
        if self.samplerate != 16000:
            g = gcd(self.samplerate, 16000)
            up = 16000 // g
            down = self.samplerate // g
            audio_16k = resample_poly(audio, up, down).astype(np.float32)
        else:
            audio_16k = audio

        # 1. Transcribe with Whisper
        t0 = time.time()
        res = self.whisper.generate(audio_16k, language="<|ru|>", task="transcribe")
        text = "".join(getattr(res, "texts", [str(res)])).strip()
        whisper_time = time.time() - t0

        if not text:
            print("[!] Речь не распознана.")
            return

        # 2. Extract Acoustic Metrics
        db = 20 * np.log10(rms + 1e-9)
        win = int(16000 * 0.05)
        n_wins = len(audio_16k) // win
        if n_wins > 0:
            reshaped = audio_16k[:n_wins * win].reshape(n_wins, win)
            win_rms = np.sqrt(np.mean(reshaped ** 2, axis=1))
            silence_ratio = float(np.mean(win_rms < (rms * 0.25)))
        else:
            silence_ratio = 0.0

        # Formulate acoustic summary for Qwen
        if db < -33:
            vol_desc = "очень тихо, шепот"
        elif db > -16:
            vol_desc = "громко, повышенный тон"
        else:
            vol_desc = "обычная громкость"

        if silence_ratio > 0.22:
            tempo_desc = "неторопливый темп, частые паузы и размышления"
        elif silence_ratio < 0.08:
            tempo_desc = "быстрый слитный темп без пауз"
        else:
            tempo_desc = "умеренный разговорный темп"

        acoustic_summary = f"громкость: {vol_desc}, темп: {tempo_desc}"

        # 3. LLM Intonation Reasoning (Qwen 2.5 1.5B)
        t_llm = time.time()
        user_msg = f"<|im_start|>user\nТЕКСТ: «{text}»\nАКУСТИКА: {acoustic_summary}<|im_end|>\n<|im_start|>assistant\n"
        full_prompt = SYSTEM_PROMPT + user_msg

        raw_tag = self.llm.generate(full_prompt, max_new_tokens=8).strip()
        llm_time = time.time() - t_llm

        tag = None
        if "[" in raw_tag and "]" in raw_tag:
            extracted = raw_tag[raw_tag.find("["):raw_tag.find("]")+1]
            if extracted.lower() not in ["[нет]", "[норма]", "[обычно]"]:
                tag = extracted

        # Fallback for whisper if very quiet
        if db < -33 and not tag:
            tag = "[шепотом]"

        # Diagnostic log
        print(f"\n--- Диагностика интонации ---")
        print(f"Текст: \"{text}\" (Whisper: {whisper_time:.2f}с)")
        print(f"Акустика: {acoustic_summary} ({db:.1f} dB, паузы {silence_ratio*100:.0f}%)")
        print(f"Qwen 1.5B: {raw_tag} ({llm_time*1000:.0f} мс)")
        print(f"Итог: {tag if tag else '(нейтрально, тег не ставится)'}")
        print("-" * 30)

        final_text = f"{tag} {text}" if tag else text
        self._paste_text(final_text)

    def _paste_text(self, text):
        try:
            pyperclip.copy(text)
            time.sleep(0.08)

            user32 = ctypes.windll.user32
            VK_SHIFT = 0x10
            VK_MENU = 0x12
            user32.keybd_event(VK_SHIFT, 0, 2, 0)
            user32.keybd_event(VK_MENU, 0, 2, 0)
            time.sleep(0.04)

            VK_CONTROL = 0x11
            VK_V = 0x56
            user32.keybd_event(VK_CONTROL, 0, 0, 0)
            user32.keybd_event(VK_V, 0, 0, 0)
            time.sleep(0.03)
            user32.keybd_event(VK_V, 0, 2, 0)
            user32.keybd_event(VK_CONTROL, 0, 2, 0)

            print(f"[📋 Вставлено]: \"{text}\"\n")
            winsound.Beep(1700, 60)
        except Exception as e:
            print(f"[!] Ошибка вставки: {e}")

    def on_hotkey_toggle(self):
        now = time.time()
        if now - self.last_toggle_time < 0.35:
            return
        self.last_toggle_time = now

        if not self.is_recording:
            threading.Thread(target=self.start_recording, daemon=True).start()
        else:
            threading.Thread(target=self.stop_recording, daemon=True).start()

    def run(self):
        keyboard.add_hotkey(HOTKEY, self.on_hotkey_toggle, suppress=False)
        try:
            keyboard.wait()
        except KeyboardInterrupt:
            print("\nВыход...")
        finally:
            if self.stream is not None:
                try:
                    self.stream.stop()
                    self.stream.close()
                except Exception:
                    pass

if __name__ == "__main__":
    app = SmartIntonationVoiceTyping()
    app.run()
