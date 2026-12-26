# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 ByReT (FqU)
# Experimental / Unsupported — provided as is.
import os
import sys
import time
import queue
import ctypes
import ctypes.wintypes
import winsound
import threading
import numpy as np
import sounddevice as sd
import pyperclip
import openvino_genai
from scipy.signal import resample_poly
from math import gcd
from PIL import Image

import tkinter as tk
from tkinter import ttk
import pystray

# --- Paths & Configuration ---
BASE_DIR = r"C:\Intel\whisper"
MODEL_PATH = os.path.join(BASE_DIR, r"models\whisper-large-v3-turbo-fp16-ov")
CACHE_DIR = os.path.join(BASE_DIR, "cache")
ICON_READY_PATH = os.path.join(BASE_DIR, "icon_ready.png")
ICON_REC_PATH = os.path.join(BASE_DIR, "icon_rec.png")
ICON_ICO_PATH = os.path.join(BASE_DIR, "icon.ico")
LOG_PATH = os.path.join(BASE_DIR, "arc_voice_v2.log")

DEVICE = "GPU"
MIN_RMS_THRESHOLD = 0.002

STARTUP_LNK = os.path.expandvars(r"%APPDATA%\Microsoft\Windows\Start Menu\Programs\Startup\ArcVoice.lnk")
PROGRAMS_LNK = os.path.expandvars(r"%APPDATA%\Microsoft\Windows\Start Menu\Programs\ArcVoice.lnk")
EXE_PATH = os.path.join(BASE_DIR, "ArcVoiceV2.exe")

# Win32 Constants for RegisterHotKey
MOD_ALT = 0x0001
MOD_SHIFT = 0x0004
MOD_NOREPEAT = 0x4000
VK_S = 0x53  # Virtual-Key code for 'S'
HOTKEY_ID = 101
WM_HOTKEY = 0x0312
WM_QUIT = 0x0012

def log(msg):
    try:
        with open(LOG_PATH, "a", encoding="utf-8") as f:
            f.write(f"[{time.strftime('%Y-%m-%d %H:%M:%S')}] {msg}\n")
    except Exception:
        pass

class ArcVoiceV2App:
    def __init__(self):
        # Single instance check via named mutex (V2 specific)
        self.mutex = ctypes.windll.kernel32.CreateMutexW(None, False, "ArcVoice_V2_SingleInstance_Mutex")
        if ctypes.windll.kernel32.GetLastError() == 183:  # ERROR_ALREADY_EXISTS
            sys.exit(0)

        log("Starting ArcVoice V2 (Native RegisterHotKey engine)")

        self.is_recording = False
        self.audio_queue = queue.Queue()
        self.last_toggle_time = 0
        self.lock = threading.Lock()
        self.stream = None
        self.pipe = None
        self.is_ready = False
        self.status_text = "Загрузка модели на Intel Arc B580..."
        self.hotkey_thread_id = None
        self.hotkey_ready = threading.Event()

        # Load Tray Icons
        self.icon_ready = Image.open(ICON_READY_PATH)
        self.icon_rec = Image.open(ICON_REC_PATH)

        # Audio device info
        try:
            default_idx = sd.default.device[0]
            dev_info = sd.query_devices(default_idx)
            self.input_device = default_idx
            self.samplerate = int(dev_info["default_samplerate"])
            self.mic_name = dev_info["name"]
        except Exception as e:
            log(f"Audio init warning: {e}")
            self.input_device = None
            self.samplerate = 44100
            self.mic_name = "Устройство по умолчанию"

        # Initialize GUI in main thread
        self._init_window()

        # Initialize System Tray
        self._init_tray()

        # Background thread to load Whisper model on GPU
        threading.Thread(target=self._load_model_worker, daemon=True).start()

        # Start native Win32 RegisterHotKey listener thread (0% CPU, no keyboard hooks!)
        threading.Thread(target=self._hotkey_listener_worker, daemon=True).start()

    def _init_window(self):
        self.root = tk.Tk()
        self.root.title("ArcVoice V2 (Pure Win32)")
        self.root.geometry("480x400")
        self.root.resizable(False, False)
        self.root.configure(bg="#1E1E2E")

        # Set taskbar & window icon
        try:
            self.root.iconbitmap(ICON_ICO_PATH)
        except Exception:
            pass

        # Windows 11 Dark Mode Titlebar
        try:
            hwnd = ctypes.windll.user32.GetParent(self.root.winfo_id())
            ctypes.windll.dwmapi.DwmSetWindowAttribute(
                hwnd, 20, ctypes.byref(ctypes.c_int(1)), ctypes.sizeof(ctypes.c_int)
            )
        except Exception:
            pass

        # Intercept close [X] -> hide to tray instead of quitting
        self.root.protocol("WM_DELETE_WINDOW", self.hide_window)

        # Styles
        style = ttk.Style()
        style.theme_use("clam")
        style.configure("TLabel", background="#1E1E2E", foreground="#CDD6F4", font=("Segoe UI", 10))
        style.configure("Header.TLabel", background="#1E1E2E", foreground="#89B4FA", font=("Segoe UI Semibold", 16))
        style.configure("Status.TLabel", background="#1E1E2E", foreground="#A6E3A1", font=("Segoe UI", 11, "bold"))
        style.configure("Dim.TLabel", background="#1E1E2E", foreground="#A6ADC8", font=("Segoe UI", 9))
        style.configure("Card.TFrame", background="#252538")

        # Container
        main_frame = tk.Frame(self.root, bg="#1E1E2E", padx=25, pady=20)
        main_frame.pack(fill="both", expand=True)

        # Header
        header = ttk.Label(main_frame, text="🎙️ ArcVoice V2", style="Header.TLabel")
        header.pack(anchor="w")

        sub = ttk.Label(main_frame, text="Голосовой ввод на Intel Arc B580 (Native Win32 RegisterHotKey)", style="Dim.TLabel")
        sub.pack(anchor="w", pady=(0, 15))

        # Card: Status & Info
        card = tk.Frame(main_frame, bg="#26263B", padx=15, pady=12, highlightthickness=1, highlightbackground="#313244")
        card.pack(fill="x", pady=5)

        self.lbl_status = tk.Label(card, text="● Загрузка модели на GPU...", bg="#26263B", fg="#F9E2AF", font=("Segoe UI Semibold", 11))
        self.lbl_status.pack(anchor="w")

        lbl_device = tk.Label(card, text="Видеокарта: Intel(R) Arc(TM) B580 (VRAM: ~1.6 ГБ)", bg="#26263B", fg="#BAC2DE", font=("Segoe UI", 9))
        lbl_device.pack(anchor="w", pady=(5, 2))

        lbl_mic = tk.Label(card, text=f"Микрофон: {self.mic_name}", bg="#26263B", fg="#BAC2DE", font=("Segoe UI", 9))
        lbl_mic.pack(anchor="w", pady=2)

        lbl_hotkey = tk.Label(card, text="Хоткей: ALT + SHIFT + S (RegisterHotKey, 0% CPU)", bg="#26263B", fg="#A6E3A1", font=("Segoe UI Semibold", 9))
        lbl_hotkey.pack(anchor="w", pady=(2, 0))

        # Instructions
        inst_frame = tk.Frame(main_frame, bg="#1E1E2E", pady=10)
        inst_frame.pack(fill="x")
        lbl_inst = tk.Label(
            inst_frame,
            text="Нажмите [ALT + SHIFT + S] в любом окне (Telegram, браузер, код),\nчтобы надиктовать текст и вставить его.\n✓ Без перехвата обычных клавиш (без хуков)\n✓ Не засыпает и не лагает при нагрузке",
            bg="#1E1E2E", fg="#A6ADC8", font=("Segoe UI", 9), justify="left"
        )
        lbl_inst.pack(anchor="w")

        # Autostart checkbox
        self.autostart_var = tk.BooleanVar(value=os.path.exists(STARTUP_LNK))
        chk_autostart = tk.Checkbutton(
            main_frame,
            text="Запускать автоматически вместе с Windows",
            variable=self.autostart_var,
            command=self._toggle_autostart,
            bg="#1E1E2E", fg="#CDD6F4", selectcolor="#313244", activebackground="#1E1E2E", activeforeground="#89B4FA",
            font=("Segoe UI", 9)
        )
        chk_autostart.pack(anchor="w", pady=(5, 12))

        # Button row
        btn_frame = tk.Frame(main_frame, bg="#1E1E2E")
        btn_frame.pack(fill="x", side="bottom")

        btn_hide = tk.Button(
            btn_frame,
            text="Свернуть в трей",
            command=self.hide_window,
            bg="#45475A", fg="#CDD6F4", activebackground="#585B70", activeforeground="#FFFFFF",
            relief="flat", padx=16, pady=7, font=("Segoe UI Semibold", 9), cursor="hand2"
        )
        btn_hide.pack(side="left")

        btn_quit = tk.Button(
            btn_frame,
            text="Выход",
            command=self.quit_app,
            bg="#313244", fg="#F38BA8", activebackground="#45475A", activeforeground="#F38BA8",
            relief="flat", padx=16, pady=7, font=("Segoe UI", 9), cursor="hand2"
        )
        btn_quit.pack(side="right")

    def _init_tray(self):
        menu = pystray.Menu(
            pystray.MenuItem("ArcVoice V2: Открыть", self.show_window, default=True),
            pystray.MenuItem("Запись (Alt+Shift+S)", lambda: threading.Thread(target=self.on_hotkey_toggle).start()),
            pystray.Menu.SEPARATOR,
            pystray.MenuItem("Выход", self.quit_app)
        )
        self.tray = pystray.Icon("ArcVoiceV2", self.icon_ready, "ArcVoice V2 (Intel Arc B580)", menu)
        threading.Thread(target=self.tray.run, daemon=True).start()

    def _hotkey_listener_worker(self):
        """Native Win32 RegisterHotKey listener thread."""
        user32 = ctypes.windll.user32
        kernel32 = ctypes.windll.kernel32

        self.hotkey_thread_id = kernel32.GetCurrentThreadId()

        # Register ALT + SHIFT + S with MOD_NOREPEAT
        success = user32.RegisterHotKey(None, HOTKEY_ID, MOD_ALT | MOD_SHIFT | MOD_NOREPEAT, VK_S)
        if not success:
            err = kernel32.GetLastError()
            log(f"RegisterHotKey failed with error {err}")
        else:
            log("RegisterHotKey successfully registered for ALT+SHIFT+S")

        self.hotkey_ready.set()

        msg = ctypes.wintypes.MSG()
        while True:
            # GetMessage blocks waiting for messages with 0% CPU consumption
            res = user32.GetMessageW(ctypes.byref(msg), None, 0, 0)
            if res == 0 or res == -1:
                break
            if msg.message == WM_HOTKEY:
                if msg.wParam == HOTKEY_ID:
                    self.on_hotkey_toggle()
            user32.TranslateMessage(ctypes.byref(msg))
            user32.DispatchMessageW(ctypes.byref(msg))

        user32.UnregisterHotKey(None, HOTKEY_ID)
        log("RegisterHotKey unregistered cleanly")

    def _load_model_worker(self):
        t0 = time.time()
        try:
            self.pipe = openvino_genai.WhisperPipeline(
                MODEL_PATH,
                device=DEVICE,
                config={"CACHE_DIR": CACHE_DIR}
            )
            self.is_ready = True
            elapsed = time.time() - t0
            self.status_text = f"● Готов к работе ({elapsed:.1f}с)"
            log(f"Model loaded successfully in {elapsed:.2f}s")
            self.root.after(0, self._update_status_ui, "● Готов к работе (XMX GPU)", "#A6E3A1")
            winsound.Beep(1000, 70)
            winsound.Beep(1400, 100)
        except Exception as e:
            self.status_text = f"Ошибка загрузки: {e}"
            log(f"Model load error: {e}")
            self.root.after(0, self._update_status_ui, "● Ошибка загрузки модели", "#F38BA8")

    def _update_status_ui(self, text, color):
        self.lbl_status.config(text=text, fg=color)

    def show_window(self):
        self.root.after(0, self._show_window_main)

    def _show_window_main(self):
        self.root.deiconify()
        self.root.lift()
        self.root.focus_force()

    def hide_window(self):
        self.root.withdraw()

    def _toggle_autostart(self):
        enable = self.autostart_var.get()
        try:
            if enable:
                import win32com.client
                w = win32com.client.Dispatch("WScript.Shell")
                s = w.CreateShortcut(STARTUP_LNK)
                s.TargetPath = EXE_PATH
                s.WorkingDirectory = BASE_DIR
                s.Save()
                log("Autostart shortcut created via COM")
            else:
                if os.path.exists(STARTUP_LNK):
                    os.remove(STARTUP_LNK)
                    log("Autostart shortcut removed")
        except Exception as e:
            log(f"Autostart error: {e}")

    def _set_tray_icon(self, recording=False):
        try:
            self.tray.icon = self.icon_rec if recording else self.icon_ready
        except Exception:
            pass

    def on_hotkey_toggle(self):
        now = time.time()
        if now - self.last_toggle_time < 0.35:
            return
        self.last_toggle_time = now

        if not self.is_recording:
            threading.Thread(target=self.start_recording, daemon=True).start()
        else:
            threading.Thread(target=self.stop_recording, daemon=True).start()

    def start_recording(self):
        if not self.is_ready:
            try:
                winsound.Beep(500, 100)
            except Exception:
                pass
            return

        with self.lock:
            self.is_recording = True
            while not self.audio_queue.empty():
                try:
                    self.audio_queue.get_nowait()
                except queue.Empty:
                    break

            self._set_tray_icon(True)
            try:
                winsound.Beep(1200, 80)
            except Exception:
                pass

            try:
                self.stream = sd.InputStream(
                    samplerate=self.samplerate,
                    channels=1,
                    dtype="float32",
                    device=self.input_device,
                    callback=self._audio_callback
                )
                self.stream.start()
            except Exception as e:
                log(f"Microphone start error: {e}")
                self.is_recording = False
                self._set_tray_icon(False)
                try:
                    winsound.Beep(500, 150)
                except Exception:
                    pass

    def _audio_callback(self, indata, frames, time_info, status):
        if self.is_recording:
            self.audio_queue.put(indata.copy())

    def stop_recording(self):
        with self.lock:
            if not self.is_recording:
                return
            self.is_recording = False
            self._set_tray_icon(False)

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
            return

        rms = np.sqrt(np.mean(audio ** 2))
        if rms < MIN_RMS_THRESHOLD:
            return

        # Resample to 16kHz
        if self.samplerate != 16000:
            g = gcd(self.samplerate, 16000)
            up = 16000 // g
            down = self.samplerate // g
            audio_16k = resample_poly(audio, up, down).astype(np.float32)
        else:
            audio_16k = audio

        # Transcribe on GPU
        try:
            res = self.pipe.generate(audio_16k, language="<|ru|>", task="transcribe")
            text = "".join(getattr(res, "texts", [str(res)])).strip()
            if text:
                self._paste_text(text)
        except Exception as e:
            log(f"Inference error: {e}")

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

            winsound.Beep(1700, 60)
        except Exception as e:
            log(f"Paste text error: {e}")

    def quit_app(self):
        log("Quitting ArcVoice V2...")
        try:
            self.tray.stop()
        except Exception:
            pass

        # Terminate hotkey thread cleanly
        if self.hotkey_thread_id:
            try:
                ctypes.windll.user32.PostThreadMessageW(self.hotkey_thread_id, WM_QUIT, 0, 0)
            except Exception:
                pass

        self.root.after(0, self.root.destroy)
        sys.exit(0)

    def run(self):
        self.root.mainloop()

if __name__ == "__main__":
    app = ArcVoiceV2App()
    app.run()
