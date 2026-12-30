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
import sounddevice as sd
import pyperclip
import keyboard
import openvino_genai
from scipy.signal import resample_poly
from math import gcd

# --- Configuration ---
MODEL_PATH = r"C:\Intel\whisper\models\whisper-large-v3-turbo-fp16-ov"
CACHE_DIR = r"C:\Intel\whisper\cache"
HOTKEY = "shift+alt+s"
DEVICE = "GPU"  # Intel Arc B580 (XMX)
LANGUAGE = "<|ru|>"  # Russian
TASK = "transcribe"
MIN_RMS_THRESHOLD = 0.002  # Filter out complete silence to prevent hallucinations

class WhisperVoiceTyping:
    def __init__(self):
        self.is_recording = False
        self.audio_queue = queue.Queue()
        self.last_toggle_time = 0
        self.lock = threading.Lock()
        self.stream = None

        print("=" * 60)
        print("  Whisper Large-v3 Turbo (Intel Arc B580 XMX Acceleration)")
        print("=" * 60)
        print(f"[*] Загрузка модели на {DEVICE}...")
        t0 = time.time()

        # Load OpenVINO WhisperPipeline on Intel Arc GPU
        self.pipe = openvino_genai.WhisperPipeline(
            MODEL_PATH,
            device=DEVICE,
            config={"CACHE_DIR": CACHE_DIR}
        )
        print(f"[+] Модель готова к работе за {time.time() - t0:.2f} сек!")

        # Query audio input device
        try:
            default_input_idx = sd.default.device[0]
            dev_info = sd.query_devices(default_input_idx)
            self.input_device = default_input_idx
            self.samplerate = int(dev_info["default_samplerate"])
            dev_name = dev_info["name"]
            print(f"[+] Микрофон: [{default_input_idx}] {dev_name} ({self.samplerate} Гц)")
        except Exception as e:
            print(f"[!] Предупреждение при определении микрофона: {e}")
            self.input_device = None
            self.samplerate = 44100

        # Ready beep
        try:
            winsound.Beep(1000, 100)
            winsound.Beep(1500, 150)
        except Exception:
            pass

        print(f"\n>>> Готово! Перейдите в любое поле ввода.")
        print(f">>> Нажмите [{HOTKEY.upper()}] чтобы НАЧАТЬ говорить.")
        print(f">>> Нажмите [{HOTKEY.upper()}] снова чтобы ВСТАВИТЬ текст.")
        print(f">>> Для выхода нажмите Ctrl + C в этом окне.\n")

    def _audio_callback(self, indata, frames, time_info, status):
        if self.is_recording:
            self.audio_queue.put(indata.copy())

    def start_recording(self):
        with self.lock:
            self.is_recording = True
            # Clear queue
            while not self.audio_queue.empty():
                try:
                    self.audio_queue.get_nowait()
                except queue.Empty:
                    break

            try:
                winsound.Beep(1200, 90)
            except Exception:
                pass

            self.stream = sd.InputStream(
                samplerate=self.samplerate,
                channels=1,
                dtype="float32",
                device=self.input_device,
                callback=self._audio_callback
            )
            self.stream.start()
            print("[🔴 ЗАПИСЬ НАЧАТА...] Говорите в микрофон (нажмите Shift+Alt+S для окончания)")

    def stop_recording(self):
        with self.lock:
            if not self.is_recording:
                return
            self.is_recording = False

            try:
                winsound.Beep(800, 90)
            except Exception:
                pass

            if self.stream is not None:
                try:
                    self.stream.stop()
                    self.stream.close()
                except Exception:
                    pass
                self.stream = None

            print("[⏳ РАСПОЗНАВАНИЕ НА INTEL ARC B580 (XMX)...]")

        # Collect audio chunks
        chunks = []
        while not self.audio_queue.empty():
            try:
                chunks.append(self.audio_queue.get_nowait())
            except queue.Empty:
                break

        if not chunks:
            print("[!] Нет аудиоданных.")
            return

        audio = np.concatenate(chunks, axis=0).flatten()
        duration = len(audio) / self.samplerate
        if duration < 0.3:
            print("[!] Слишком короткая запись (< 0.3 сек).")
            return

        # Check silence
        rms = np.sqrt(np.mean(audio ** 2))
        if rms < MIN_RMS_THRESHOLD:
            print(f"[!] Тишина (RMS {rms:.5f} < {MIN_RMS_THRESHOLD}), отмена.")
            return

        # Resample to 16kHz for Whisper
        if self.samplerate != 16000:
            g = gcd(self.samplerate, 16000)
            up = 16000 // g
            down = self.samplerate // g
            audio_16k = resample_poly(audio, up, down).astype(np.float32)
        else:
            audio_16k = audio

        # Transcribe on GPU
        t0 = time.time()
        try:
            res = self.pipe.generate(
                audio_16k,
                language=LANGUAGE,
                task=TASK
            )
            raw_texts = getattr(res, "texts", [str(res)])
            text = "".join(raw_texts).strip()
            elapsed = time.time() - t0

            if not text:
                print(f"[!] Ничего не распознано ({elapsed:.2f} сек).")
                return

            print(f"[✅ Распознано за {elapsed:.2f} сек]: \"{text}\"")
            self._paste_text(text)

        except Exception as e:
            print(f"[❌ Ошибка распознавания]: {e}")

    def _paste_text(self, text):
        try:
            # Copy to clipboard
            pyperclip.copy(text)
            time.sleep(0.08)

            # Release modifier keys to avoid Ctrl+Shift+Alt+V
            user32 = ctypes.windll.user32
            VK_SHIFT = 0x10
            VK_MENU = 0x12  # Alt
            user32.keybd_event(VK_SHIFT, 0, 2, 0)
            user32.keybd_event(VK_MENU, 0, 2, 0)
            time.sleep(0.04)

            # Send Ctrl+V
            VK_CONTROL = 0x11
            VK_V = 0x56
            user32.keybd_event(VK_CONTROL, 0, 0, 0)
            user32.keybd_event(VK_V, 0, 0, 0)
            time.sleep(0.03)
            user32.keybd_event(VK_V, 0, 2, 0)
            user32.keybd_event(VK_CONTROL, 0, 2, 0)
            print("[📋 Вставлено в активное поле ввода!]")

            # Confirmation beep
            winsound.Beep(1800, 60)
        except Exception as e:
            print(f"[!] Ошибка при вставке: {e}")

    def on_hotkey_toggle(self):
        now = time.time()
        # Debounce: minimum 0.35s between toggles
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
            print("\nЗавершение работы...")
        finally:
            if self.stream is not None:
                try:
                    self.stream.stop()
                    self.stream.close()
                except Exception:
                    pass

if __name__ == "__main__":
    app = WhisperVoiceTyping()
    app.run()
