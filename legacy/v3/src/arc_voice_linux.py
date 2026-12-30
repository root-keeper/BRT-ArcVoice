#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 ByReT (FqU)
"""
ArcVoice Linux V3 (Wayland / KDE Plasma 6)
Local Push-to-Talk Speech-to-Text powered by OpenVINO GenAI (ASRPipeline) on Intel GPU.
Uses Whisper Large-v3 Turbo or Qwen3-ASR strictly on Intel Arc GPU (no CPU fallback).
"""

import fcntl
import gc
import glob
import io
import json
import os
import signal
import socket
import struct
import subprocess
import sys
import threading
import time
import wave
from pathlib import Path

import model_store as store
from model_dialog import ModelDialog
from PySide6.QtCore import QLocale
import numpy as np
import openvino as ov
import openvino_genai
from PySide6.QtCore import QObject, QSocketNotifier, Qt, Signal
from PySide6.QtGui import QAction, QActionGroup, QIcon
from PySide6.QtWidgets import (
    QApplication,
    QCheckBox,
    QComboBox,
    QFrame,
    QHBoxLayout,
    QLabel,
    QLineEdit,
    QMainWindow,
    QMenu,
    QPushButton,
    QSystemTrayIcon,
    QVBoxLayout,
    QWidget,
)

# --- Paths & Configuration ---
def _resolve_resource(*candidates: Path) -> Path:
    for path in candidates:
        if path.exists():
            return path
    return candidates[0]


BASE_DIR = Path(__file__).resolve().parent
CONFIG_PATH = store.CONFIG / "config_v3.json"
ICON_READY_PATH = _resolve_resource(BASE_DIR / "icon_ready.png", BASE_DIR.parent / "assets" / "icon_ready.png")
ICON_REC_PATH = _resolve_resource(BASE_DIR / "icon_rec.png", BASE_DIR.parent / "assets" / "icon_rec.png")
LAUNCH_SCRIPT_PATH = _resolve_resource(BASE_DIR / "launch_linux.sh", BASE_DIR.parent / "scripts" / "launch_linux.sh")
LOG_PATH = store.CACHE / "arc_voice_linux.log"

RUNTIME_DIR = Path(os.environ.get("XDG_RUNTIME_DIR") or f"/run/user/{os.getuid()}")
SOCK_PATH = RUNTIME_DIR / "arc_voice.sock"
LOCK_PATH = RUNTIME_DIR / "arc_voice.lock"
AUTOSTART_DESKTOP = store.CONFIG.parent / "autostart" / "arc-voice.desktop"

MODELS = {
    "qwen3": {
        "label": "Qwen3-ASR 1.7B",
        "short": "Qwen3-1.7B",
        "path": store.locate("qwen3"),
        "cache_dir": store.CACHE / "qwen3",
    },
    "whisper": {
        "label": "Whisper Large-v3 Turbo (FP16)",
        "short": "Whisper-Turbo",
        "path": store.locate("whisper"),
        "cache_dir": store.CACHE / "whisper",
    },
}

DEVICE = "GPU"
SAMPLE_RATE = 16000
MIN_DURATION_SEC = 0.3
MIN_RMS_THRESHOLD = 0.002
WHISPER_LANGUAGE = "<|ru|>"
WHISPER_TASK = "transcribe"
QWEN_MAX_NEW_TOKENS = 512

# Linux uinput constants
EV_SYN = 0x00
EV_KEY = 0x01
SYN_REPORT = 0
KEY_LEFTCTRL = 29
KEY_LEFTSHIFT = 42
KEY_V = 47

UI_SET_EVBIT = 0x40045564
UI_SET_KEYBIT = 0x40045565
UI_DEV_SETUP = 0x405C5503
UI_DEV_CREATE = 0x5501
UI_DEV_DESTROY = 0x5502

_chimes_disabled = threading.Event()
_chime_lock = threading.Lock()
_active_chime_procs: set[subprocess.Popen] = set()


def log(msg: str) -> None:
    line = f"[{time.strftime('%Y-%m-%d %H:%M:%S')}] {msg}\n"
    try:
        LOG_PATH.parent.mkdir(parents=True, exist_ok=True)
        with open(LOG_PATH, "a", encoding="utf-8") as f:
            f.write(line)
    except Exception:
        pass


def _parse_fdinfo_vram_mb(value_str: str, unit_str: str) -> float:
    val = float(value_str)
    unit = unit_str.strip().lower()
    if unit in ("kib", "kb", ""):
        return val / 1024.0
    if unit in ("mib", "mb"):
        return val
    if unit in ("gib", "gb"):
        return val * 1024.0
    if unit == "b":
        return val / (1024.0 * 1024.0)
    return val / 1024.0


def get_process_vram_mb() -> float:
    """Read resident discrete GPU VRAM (MB) from Linux xe drm fdinfo."""
    best_mb = 0.0
    for path in glob.glob("/proc/self/fdinfo/*"):
        try:
            with open(path, "r", encoding="utf-8", errors="ignore") as f:
                for line in f:
                    if line.startswith("drm-resident-vram0:"):
                        parts = line.split(":", 1)[1].strip().split()
                        if parts:
                            unit = parts[1] if len(parts) > 1 else "KiB"
                            mb = _parse_fdinfo_vram_mb(parts[0], unit)
                            if mb > best_mb:
                                best_mb = mb
        except Exception:
            pass
    return best_mb


def default_model_key() -> str:
    if (MODELS["qwen3"]["path"] / "config.json").is_file():
        return "qwen3"
    if (MODELS["whisper"]["path"] / "config.json").is_file():
        return "whisper"
    return "qwen3"


def load_settings() -> dict:
    fallback_key = default_model_key()
    settings = {
        "model_key": fallback_key,
        "paste_mode": "ctrl_v",
        "qwen_language": "Russian",
        "qwen_context": "",
        "paths": {},
        "source": "",
    }
    config = CONFIG_PATH
    if not config.exists():
        for legacy_cfg in (BASE_DIR / "config_v3.json", BASE_DIR.parent / "config_v3.json"):
            if legacy_cfg.exists():
                config = legacy_cfg
                break
    if not config.exists():
        return settings
    try:
        raw = json.loads(config.read_text(encoding="utf-8"))
        if isinstance(raw, dict):
            if isinstance(raw.get("source"), str):
                settings["source"] = raw["source"]
            if isinstance(raw.get("paths"), dict):
                for key, path in raw["paths"].items():
                    if key in MODELS and isinstance(path, str):
                        settings["paths"][key] = path
                        MODELS[key]["path"] = store.locate(key, path)
                settings["model_key"] = default_model_key()
            mk = raw.get("model_key")
            if mk in MODELS and (MODELS[mk]["path"] / "config.json").is_file():
                settings["model_key"] = mk
            pm = raw.get("paste_mode")
            if pm in ("ctrl_v", "ctrl_shift_v", "copy_only"):
                settings["paste_mode"] = pm
            ql = raw.get("qwen_language")
            if ql in ("Russian", "English", ""):
                settings["qwen_language"] = ql
            qc = raw.get("qwen_context")
            if isinstance(qc, str):
                settings["qwen_context"] = qc
    except Exception as e:
        log(f"Settings load warning: {e}")
    return settings


def save_settings(settings: dict) -> None:
    try:
        CONFIG_PATH.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
        tmp = CONFIG_PATH.with_suffix(".tmp")
        tmp.write_text(json.dumps(settings, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
        tmp.replace(CONFIG_PATH)
    except Exception as e:
        log(f"Settings save error: {e}")


def build_tone_wav(tones: list[tuple[float, float]], sample_rate: int = 44100, volume: float = 0.22) -> bytes:
    """Synthesize a clean sine chime WAV in memory (list of (freq_hz, duration_sec))."""
    parts = []
    for freq, dur in tones:
        n = max(1, int(sample_rate * dur))
        t = np.linspace(0.0, dur, n, endpoint=False, dtype=np.float32)
        wave_arr = np.sin(2.0 * np.pi * freq * t) * volume
        fade = min(int(sample_rate * 0.008), n // 4)
        if fade > 0:
            env = np.linspace(0.0, 1.0, fade, dtype=np.float32)
            wave_arr[:fade] *= env
            wave_arr[-fade:] *= env[::-1]
        parts.append(wave_arr)
    samples = np.concatenate(parts)
    pcm16 = np.clip(samples * 32767.0, -32768, 32767).astype(np.int16)
    buf = io.BytesIO()
    with wave.open(buf, "wb") as wf:
        wf.setnchannels(1)
        wf.setsampwidth(2)
        wf.setframerate(sample_rate)
        wf.writeframes(pcm16.tobytes())
    return buf.getvalue()


CHIMES = {
    "ready": build_tone_wav([(1000, 0.065), (1400, 0.095)]),
    "rec_start": build_tone_wav([(1200, 0.075)]),
    "rec_stop": build_tone_wav([(800, 0.075)]),
    "done": build_tone_wav([(1700, 0.06)]),
    "error": build_tone_wav([(500, 0.14)]),
}


def stop_all_chimes() -> None:
    """Disable future chimes and terminate any active pw-play subprocesses."""
    _chimes_disabled.set()
    with _chime_lock:
        procs = list(_active_chime_procs)
        _active_chime_procs.clear()
    for proc in procs:
        try:
            proc.terminate()
            proc.wait(timeout=0.3)
        except Exception:
            try:
                proc.kill()
                proc.wait(timeout=0.2)
            except Exception:
                pass


def play_chime(name: str) -> None:
    if _chimes_disabled.is_set():
        return
    wav_bytes = CHIMES.get(name)
    if not wav_bytes:
        return

    def _play():
        if _chimes_disabled.is_set():
            return
        proc: subprocess.Popen | None = None
        try:
            proc = subprocess.Popen(
                ["pw-play", "--container=wav", "-"],
                stdin=subprocess.PIPE,
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
            )
            with _chime_lock:
                _active_chime_procs.add(proc)
            if _chimes_disabled.is_set():
                proc.terminate()
                return
            try:
                proc.communicate(input=wav_bytes, timeout=3)
            except subprocess.TimeoutExpired:
                proc.kill()
                try:
                    proc.communicate(timeout=0.5)
                except Exception:
                    pass
        except Exception:
            pass
        finally:
            if proc is not None:
                with _chime_lock:
                    _active_chime_procs.discard(proc)

    threading.Thread(target=_play, daemon=True).start()


def tr(en, ru):
    return ru if QLocale.system().language() == QLocale.Russian else en


def sources():
    try:
        raw = subprocess.check_output(["pactl", "-f", "json", "list", "sources"],
                                      timeout=2, stderr=subprocess.DEVNULL)
        return {s["name"]: s.get("description") or s["name"] for s in json.loads(raw)
                if not s["name"].endswith(".monitor")}
    except (OSError, subprocess.SubprocessError, ValueError, KeyError):
        return {}


class VirtualKeyboard:
    """Persistent /dev/uinput virtual keyboard for Wayland Ctrl+V / Ctrl+Shift+V injection."""

    def __init__(self) -> None:
        self.fd: int | None = None
        try:
            fd = os.open("/dev/uinput", os.O_WRONLY | os.O_NONBLOCK)
            fcntl.ioctl(fd, UI_SET_EVBIT, EV_KEY)
            for key in (KEY_LEFTCTRL, KEY_LEFTSHIFT, KEY_V):
                fcntl.ioctl(fd, UI_SET_KEYBIT, key)
            setup = struct.pack("<HHHH80sI", 0x03, 0x1234, 0x5678, 1, b"ArcVoice Virtual Keyboard", 0)
            fcntl.ioctl(fd, UI_DEV_SETUP, setup)
            fcntl.ioctl(fd, UI_DEV_CREATE)
            self.fd = fd
            log("uinput virtual keyboard initialized")
        except Exception as e:
            log(f"uinput init failed (clipboard-only fallback): {e}")
            self.fd = None

    def _emit(self, ev_type: int, code: int, value: int) -> None:
        if self.fd is None:
            return
        # struct input_event on 64-bit Linux: timeval (int64, int64), uint16 type, uint16 code, int32 value
        pkt = struct.pack("<qqHHi", 0, 0, ev_type, code, value)
        os.write(self.fd, pkt)

    def send_paste(self, with_shift: bool = False) -> bool:
        if self.fd is None:
            return False
        try:
            self._emit(EV_KEY, KEY_LEFTCTRL, 1)
            if with_shift:
                self._emit(EV_KEY, KEY_LEFTSHIFT, 1)
            self._emit(EV_SYN, SYN_REPORT, 0)
            time.sleep(0.015)

            self._emit(EV_KEY, KEY_V, 1)
            self._emit(EV_SYN, SYN_REPORT, 0)
            time.sleep(0.025)

            self._emit(EV_KEY, KEY_V, 0)
            if with_shift:
                self._emit(EV_KEY, KEY_LEFTSHIFT, 0)
            self._emit(EV_KEY, KEY_LEFTCTRL, 0)
            self._emit(EV_SYN, SYN_REPORT, 0)
            return True
        except Exception as e:
            log(f"uinput send_paste error: {e}")
            return False

    def close(self) -> None:
        if self.fd is not None:
            try:
                fcntl.ioctl(self.fd, UI_DEV_DESTROY)
            except Exception:
                pass
            try:
                os.close(self.fd)
            except Exception:
                pass
            self.fd = None


class Bridge(QObject):
    status_changed = Signal(str, str)
    recording_changed = Signal(bool)
    transcript_ready = Signal(str, float)
    gpu_changed = Signal(str)
    model_load_started = Signal()
    model_load_finished = Signal(bool)
    show_requested = Signal()
    quit_requested = Signal()


class ArcVoiceApp(QMainWindow):
    def __init__(self) -> None:
        super().__init__()
        self.bridge = Bridge()
        self.bridge.status_changed.connect(self._on_status_changed)
        self.bridge.recording_changed.connect(self._on_recording_changed)
        self.bridge.transcript_ready.connect(self._on_transcript_ready)
        self.bridge.gpu_changed.connect(self._on_gpu_changed)
        self.bridge.model_load_started.connect(self._on_model_load_started)
        self.bridge.model_load_finished.connect(self._on_model_load_finished)
        self.bridge.show_requested.connect(self.show_and_raise)
        self.bridge.quit_requested.connect(lambda: self.quit_app(reason="ipc"))

        settings = load_settings()
        self.active_model_key: str = settings["model_key"]
        self.active_device: str = DEVICE
        self.paste_mode: str = settings["paste_mode"]  # "ctrl_v", "ctrl_shift_v", "copy_only"
        self.qwen_language: str = settings["qwen_language"]
        self.qwen_context: str = settings["qwen_context"]

        self.tray_model_actions = {}
        self._syncing_ui = False
        self.processing = False
        self.is_ready = False
        self.is_loading_model = False
        self.is_recording = False
        self.last_toggle_time = 0.0
        self.lock = threading.Lock()
        self.model_lock = threading.Lock()
        self.pipe_lock = threading.Lock()
        self.rec_proc: subprocess.Popen | None = None
        self.rec_chunks: list[bytes] = []
        self.rec_reader_thread: threading.Thread | None = None
        self.pipe = None
        self.running = True
        self._quitting = False
        self.sock_server: socket.socket | None = None
        self._ipc_thread: threading.Thread | None = None
        self._load_thread: threading.Thread | None = None
        self._worker_lock = threading.Lock()
        self._worker_threads: set[threading.Thread] = set()

        self.paths = settings["paths"]
        self.target_source = settings["source"]
        self.manager = None
        self.model_load_failed: set[str] = set()
        if not CONFIG_PATH.exists():
            self._save_current_settings()

        self.kbd = VirtualKeyboard()

        self.icon_ready = QIcon(str(ICON_READY_PATH)) if ICON_READY_PATH.exists() else QIcon.fromTheme("audio-input-microphone")
        self.icon_rec = QIcon(str(ICON_REC_PATH)) if ICON_REC_PATH.exists() else QIcon.fromTheme("media-record")

        self._init_ui()
        self._init_tray()
        self._start_ipc_server()
        self.load_or_prompt()

    def load_or_prompt(self):
        if (MODELS[self.active_model_key]["path"] / "config.json").is_file():
            self._start_model_load(self.active_model_key)
        else:
            self.is_ready = False
            self.btn_toggle.setEnabled(False)
            self.lbl_gpu.setText("GPU: —")
            self._on_status_changed(tr("Download or open a model", "Скачайте или выберите модель"), "#f9e2af")
            self.show()

    def manage_models(self):
        if self.is_loading_model or self.is_recording or self.processing or self.manager or self.lock.locked():
            return
        self.manager = ModelDialog(self, MODELS, tr)
        self.manager.exec()
        self.manager.deleteLater()
        self.manager = None

    def release_pipeline(self, reason: str = "unload") -> None:
        vram_before = get_process_vram_mb()
        acquired = self.pipe_lock.acquire(timeout=1.5)
        try:
            self.is_ready = False
            self.pipe = None
        finally:
            if acquired:
                self.pipe_lock.release()
        gc.collect()
        vram_after = get_process_vram_mb()
        log(f"OpenVINO pipeline released ({reason}) | resident VRAM: {vram_before:.1f} MB -> {vram_after:.1f} MB")

    def use_path(self, key, path):
        self.model_load_failed.discard(key)
        MODELS[key]["path"] = path
        self.paths[key] = str(path) if path != store.managed(key) else ""
        exists = (path / "config.json").is_file()
        self.tray_model_actions[key].setEnabled(exists)
        self.cmb_model.model().item(self.cmb_model.findData(key)).setEnabled(exists)
        if exists or key == self.active_model_key:
            if not exists and key == self.active_model_key:
                self.release_pipeline(reason="model_removed")
            self.active_model_key = key if exists else default_model_key()
            self._sync_model_selectors(self.active_model_key)
            self.load_or_prompt()
        self._save_current_settings()

    def change_source(self):
        self.target_source = self.mic.currentData()
        self._save_current_settings()

    def _init_ui(self) -> None:
        self.setWindowTitle("ArcVoice Linux V3 (Wayland)")
        self.setWindowIcon(self.icon_ready)
        self.resize(660, 650)

        self.setStyleSheet("""
            QMainWindow, QWidget#root {
                background-color: #1e1e2e;
                color: #cdd6f4;
                font-family: 'Noto Sans', 'Segoe UI', sans-serif;
            }
            QFrame#card {
                background-color: #26263b;
                border: 1px solid #313244;
                border-radius: 12px;
            }
            QLabel#title {
                color: #cba6f7;
                font-size: 20px;
                font-weight: 700;
            }
            QLabel#subtitle {
                color: #a6adc8;
                font-size: 12px;
            }
            QLabel#status {
                font-size: 14px;
                font-weight: 600;
            }
            QLabel#meta {
                color: #bac2de;
                font-size: 12px;
            }
            QLabel#transcript {
                background-color: #181825;
                border: 1px solid #313244;
                border-radius: 8px;
                padding: 8px 10px;
                color: #cdd6f4;
                font-size: 12px;
            }
            QComboBox, QLineEdit {
                background-color: #313244;
                color: #cdd6f4;
                border: 1px solid #45475a;
                border-radius: 6px;
                padding: 5px 10px;
                font-size: 12px;
            }
            QLineEdit:focus, QComboBox:focus {
                border: 1px solid #cba6f7;
            }
            QComboBox:disabled, QLineEdit:disabled {
                color: #6c7086;
                background-color: #26263b;
            }
            QCheckBox {
                color: #cdd6f4;
                font-size: 12px;
                spacing: 8px;
            }
            QPushButton {
                background-color: #45475a;
                color: #cdd6f4;
                border: none;
                border-radius: 8px;
                padding: 8px 14px;
                font-size: 12px;
                font-weight: 600;
            }
            QPushButton:hover { background-color: #585b70; }
            QPushButton:disabled {
                background-color: #313244;
                color: #6c7086;
            }
            QPushButton#primary {
                background-color: #cba6f7;
                color: #11111b;
            }
            QPushButton#primary:hover { background-color: #b4befe; }
            QPushButton#primary:disabled {
                background-color: #45475a;
                color: #7f849c;
            }
            QPushButton#danger {
                background-color: #313244;
                color: #f38ba8;
            }
            QPushButton#danger:hover { background-color: #45475a; }
        """)

        root = QWidget(self)
        root.setObjectName("root")
        self.setCentralWidget(root)

        layout = QVBoxLayout(root)
        layout.setContentsMargins(20, 18, 20, 18)
        layout.setSpacing(10)

        title = QLabel("ArcVoice Linux V3")
        title.setObjectName("title")
        layout.addWidget(title)

        sub = QLabel(tr("Local voice typing · OpenVINO ASRPipeline · PipeWire · Wayland", "Локальный голосовой ввод на Intel GPU (OpenVINO ASRPipeline + PipeWire + Wayland)"))
        sub.setObjectName("subtitle")
        layout.addWidget(sub)

        card = QFrame()
        card.setObjectName("card")
        card_layout = QVBoxLayout(card)
        card_layout.setContentsMargins(14, 12, 14, 12)
        card_layout.setSpacing(6)

        self.lbl_status = QLabel(tr("● Loading model on Intel GPU…", "● Загрузка модели на Intel GPU..."))
        self.lbl_status.setWordWrap(True)
        self.lbl_status.setObjectName("status")
        self.lbl_status.setStyleSheet("color: #f9e2af;")
        card_layout.addWidget(self.lbl_status)

        self.lbl_gpu = QLabel(tr("GPU: checking OpenVINO…", "GPU: проверка OpenVINO..."))
        self.lbl_gpu.setObjectName("meta")
        card_layout.addWidget(self.lbl_gpu)

        self.mic = QComboBox()
        self.mic.addItem(tr("System default microphone", "Системный микрофон"), "")
        for name, description in sources().items():
            self.mic.addItem(description, name)
        self.mic.setCurrentIndex(max(0, self.mic.findData(self.target_source)))
        self.target_source = self.mic.currentData()
        self.mic.currentIndexChanged.connect(self.change_source)
        card_layout.addWidget(self.mic)

        uinput_state = tr("active (/dev/uinput)", "активна (/dev/uinput)") if self.kbd.fd is not None else tr("clipboard only (wl-copy)", "только буфер (wl-copy)")
        self.lbl_hotkey = QLabel(tr(f"Shortcut: Ctrl + Alt + S (KDE Global) · Auto-paste: {uinput_state}", f"Хоткей: Ctrl + Alt + S (KDE Global) · Автовставка: {uinput_state}"))
        self.lbl_hotkey.setObjectName("meta")
        self.lbl_hotkey.setStyleSheet("color: #a6e3a1; font-size: 12px;")
        card_layout.addWidget(self.lbl_hotkey)

        layout.addWidget(card)

        self.lbl_transcript = QLabel(tr("Your last transcript will appear here…", "Последняя фраза появится здесь..."))
        self.lbl_transcript.setTextFormat(Qt.PlainText)
        self.lbl_transcript.setObjectName("transcript")
        self.lbl_transcript.setWordWrap(True)
        self.lbl_transcript.setMinimumHeight(64)
        self.lbl_transcript.setAlignment(Qt.AlignmentFlag.AlignTop | Qt.AlignmentFlag.AlignLeft)
        layout.addWidget(self.lbl_transcript)

        model_row = QHBoxLayout()
        model_lbl = QLabel(tr("ASR model:", "Модель ASR:"))
        model_lbl.setObjectName("meta")
        model_lbl.setMinimumWidth(135)
        self.cmb_model = QComboBox()
        for key, spec in MODELS.items():
            exists = (spec["path"] / "config.json").is_file()
            label = spec["label"]
            self.cmb_model.addItem(label, key)
            item = self.cmb_model.model().item(self.cmb_model.count() - 1)
            if item is not None:
                item.setEnabled(exists)
        idx_model = self.cmb_model.findData(self.active_model_key)
        if idx_model >= 0:
            self.cmb_model.setCurrentIndex(idx_model)
        self.cmb_model.currentIndexChanged.connect(self._on_model_combo_changed)
        model_row.addWidget(model_lbl)
        model_row.addWidget(self.cmb_model, 1)
        self.manage = QPushButton(tr("Models…", "Модели…"))
        self.manage.clicked.connect(self.manage_models)
        model_row.addWidget(self.manage)
        layout.addLayout(model_row)

        lang_row = QHBoxLayout()
        lang_lbl = QLabel(tr("Language:", "Язык:"))
        lang_lbl.setObjectName("meta")
        lang_lbl.setMinimumWidth(135)
        self.cmb_lang = QComboBox()
        self.cmb_lang.addItem(tr("Russian", "Русский (принудительно)"), "Russian")
        self.cmb_lang.addItem("English", "English")
        self.cmb_lang.addItem(tr("Auto-detect", "Автоопределение"), "")
        idx_lang = self.cmb_lang.findData(self.qwen_language)
        if idx_lang >= 0:
            self.cmb_lang.setCurrentIndex(idx_lang)
        self.cmb_lang.currentIndexChanged.connect(self._on_qwen_lang_changed)
        lang_row.addWidget(lang_lbl)
        lang_row.addWidget(self.cmb_lang, 1)
        layout.addLayout(lang_row)

        ctx_row = QHBoxLayout()
        ctx_lbl = QLabel(tr("Context / terms:", "Контекст / термины:"))
        ctx_lbl.setObjectName("meta")
        ctx_lbl.setMinimumWidth(135)
        self.edt_context = QLineEdit()
        self.edt_context.setPlaceholderText("OpenVINO, GPU, PipeWire, Wayland, Git...")
        self.edt_context.setClearButtonEnabled(True)
        self.edt_context.setText(self.qwen_context)
        self.edt_context.textChanged.connect(self._on_qwen_context_changed)
        ctx_row.addWidget(ctx_lbl)
        ctx_row.addWidget(self.edt_context, 1)
        layout.addLayout(ctx_row)

        mode_row = QHBoxLayout()
        mode_lbl = QLabel(tr("After recognition:", "После распознавания:"))
        mode_lbl.setObjectName("meta")
        mode_lbl.setMinimumWidth(135)
        self.cmb_paste = QComboBox()
        self.cmb_paste.addItem(tr("Copy and paste (Ctrl+V)", "Скопировать + вставить (Ctrl+V)"), "ctrl_v")
        self.cmb_paste.addItem(tr("Copy and paste into terminal (Ctrl+Shift+V)", "Скопировать + вставить в терминал (Ctrl+Shift+V)"), "ctrl_shift_v")
        self.cmb_paste.addItem(tr("Copy only (wl-copy)", "Только копировать в буфер (wl-copy)"), "copy_only")
        idx_paste = self.cmb_paste.findData(self.paste_mode)
        if idx_paste >= 0:
            self.cmb_paste.setCurrentIndex(idx_paste)
        self.cmb_paste.currentIndexChanged.connect(self._on_paste_mode_changed)
        mode_row.addWidget(mode_lbl)
        mode_row.addWidget(self.cmb_paste, 1)
        layout.addLayout(mode_row)

        self._sync_qwen_controls_enabled(self.active_model_key)

        self.chk_autostart = QCheckBox(tr("Start automatically when signing in to KDE Plasma", "Запускать автоматически при входе в KDE Plasma"))
        self.chk_autostart.setChecked(AUTOSTART_DESKTOP.exists())
        self.chk_autostart.toggled.connect(self._toggle_autostart)
        layout.addWidget(self.chk_autostart)

        btn_row = QHBoxLayout()
        self.btn_toggle = QPushButton(tr("Record (Ctrl+Alt+S)", "Запись (Ctrl+Alt+S)"))
        self.btn_toggle.setObjectName("primary")
        self.btn_toggle.clicked.connect(self.on_hotkey_toggle)

        btn_hide = QPushButton(tr("Hide to tray", "В трей"))
        btn_hide.clicked.connect(self.hide)

        btn_quit = QPushButton(tr("Quit", "Выход"))
        btn_quit.setObjectName("danger")
        btn_quit.clicked.connect(self.quit_app)

        btn_row.addWidget(self.btn_toggle)
        btn_row.addStretch(1)
        btn_row.addWidget(btn_hide)
        btn_row.addWidget(btn_quit)
        layout.addLayout(btn_row)

    def _init_tray(self) -> None:
        self.tray = QSystemTrayIcon(self.icon_ready, self)
        self.tray.setToolTip(tr("ArcVoice Linux V3 — loading…", "ArcVoice Linux V3 — загрузка..."))

        self.tray_menu = QMenu(self)
        act_show = QAction(tr("Open window", "Открыть окно"), self)
        act_show.triggered.connect(self.show_and_raise)
        act_toggle = QAction(tr("Record / Stop (Ctrl+Alt+S)", "Запись / Стоп (Ctrl+Alt+S)"), self)
        act_toggle.triggered.connect(self.on_hotkey_toggle)

        self.model_menu = QMenu(tr("ASR model", "Модель ASR"), self.tray_menu)
        self.tray_model_group = QActionGroup(self)
        self.tray_model_group.setExclusive(True)
        for key, spec in MODELS.items():
            act = QAction(spec["label"], self)
            act.setCheckable(True)
            act.setEnabled((spec["path"] / "config.json").is_file())
            act.setChecked(key == self.active_model_key)
            act.triggered.connect(lambda checked=False, mk=key: self._request_model_switch(mk))
            self.tray_model_group.addAction(act)
            self.model_menu.addAction(act)
            self.tray_model_actions[key] = act

        act_quit = QAction(tr("Quit", "Выход"), self)
        act_quit.triggered.connect(self.quit_app)

        self.tray_menu.addAction(act_show)
        self.tray_menu.addAction(act_toggle)
        self.tray_menu.addMenu(self.model_menu)
        self.tray_menu.addSeparator()
        self.tray_menu.addAction(act_quit)

        self.tray.setContextMenu(self.tray_menu)
        self.tray.activated.connect(self._on_tray_activated)
        self.tray.show()

    def _on_tray_activated(self, reason: QSystemTrayIcon.ActivationReason) -> None:
        if reason in (QSystemTrayIcon.ActivationReason.Trigger, QSystemTrayIcon.ActivationReason.DoubleClick):
            if self.isVisible():
                self.hide()
            else:
                self.show_and_raise()

    def show_and_raise(self) -> None:
        self.show()
        self.raise_()
        self.activateWindow()

    def closeEvent(self, event) -> None:
        event.ignore()
        self.hide()

    def _save_current_settings(self, model_key: str | None = None) -> None:
        save_settings(
            {
                "model_key": model_key or self.active_model_key,
                "paste_mode": self.paste_mode,
                "paths": self.paths,
                "source": self.target_source,
                "qwen_language": self.qwen_language,
                "qwen_context": self.qwen_context,
            }
        )

    def _sync_qwen_controls_enabled(self, model_key: str) -> None:
        is_qwen = model_key == "qwen3"
        self.edt_context.setEnabled(is_qwen)

    def _sync_model_selectors(self, model_key: str) -> None:
        self._syncing_ui = True
        try:
            idx = self.cmb_model.findData(model_key)
            if idx >= 0:
                self.cmb_model.setCurrentIndex(idx)
            act = self.tray_model_actions.get(model_key)
            if act is not None:
                act.setChecked(True)
            self._sync_qwen_controls_enabled(model_key)
        finally:
            self._syncing_ui = False

    def _on_paste_mode_changed(self) -> None:
        self.paste_mode = self.cmb_paste.currentData()
        self._save_current_settings()

    def _on_qwen_lang_changed(self) -> None:
        self.qwen_language = self.cmb_lang.currentData()
        self._save_current_settings()

    def _on_qwen_context_changed(self, text: str) -> None:
        self.qwen_context = text
        self._save_current_settings()

    def _on_model_combo_changed(self) -> None:
        if self._syncing_ui:
            return
        model_key = self.cmb_model.currentData()
        if model_key:
            self._request_model_switch(model_key)

    def _request_model_switch(self, model_key: str) -> None:
        if model_key not in MODELS or not MODELS[model_key]["path"].exists():
            self._sync_model_selectors(self.active_model_key)
            play_chime("error")
            return
        if self.manager or self.processing or self.is_recording or self.is_loading_model or self.lock.locked():
            self._sync_model_selectors(self.active_model_key)
            play_chime("error")
            return
        if model_key == self.active_model_key and self.pipe is not None:
            self._sync_model_selectors(model_key)
            return

        self._save_current_settings(model_key=model_key)
        self._sync_model_selectors(model_key)
        self._start_model_load(model_key)

    def _ready_status_text(self) -> str:
        short_name = MODELS[self.active_model_key]["short"]
        return tr(f"● Ready: {short_name} ({self.active_device})", f"● Готов: {short_name} ({self.active_device})")

    def _toggle_autostart(self, enabled: bool) -> None:
        try:
            if enabled:
                AUTOSTART_DESKTOP.parent.mkdir(parents=True, exist_ok=True)
                content = (
                    "[Desktop Entry]\n"
                    "Type=Application\n"
                    "Name=ArcVoice Linux\n"
                    "Comment=Local Speech-to-Text on Intel GPU\n"
                    f'Exec=/bin/bash "{LAUNCH_SCRIPT_PATH}" --minimized\n'
                    f"Icon={ICON_READY_PATH}\n"
                    "Terminal=false\n"
                    "Categories=Utility;AudioVideo;\n"
                    "X-KDE-autostart-after=panel\n"
                )
                AUTOSTART_DESKTOP.write_text(content, encoding="utf-8")
                log("Autostart desktop file enabled")
            else:
                if AUTOSTART_DESKTOP.exists():
                    AUTOSTART_DESKTOP.unlink()
                    log("Autostart desktop file removed")
        except Exception as e:
            log(f"Autostart toggle error: {e}")

    def _on_status_changed(self, text: str, color: str) -> None:
        self.lbl_status.setText(text)
        self.lbl_status.setStyleSheet(f"color: {color};")
        self.tray.setToolTip(f"ArcVoice Linux — {text.lstrip('● ')}")

    def _on_recording_changed(self, recording: bool) -> None:
        self.tray.setIcon(self.icon_rec if recording else self.icon_ready)
        if recording:
            self.btn_toggle.setText(tr("Stop recording", "Остановить запись"))
        else:
            self.btn_toggle.setText(tr("Record (Ctrl+Alt+S)", "Запись (Ctrl+Alt+S)"))

    def _on_model_load_started(self) -> None:
        self.manage.setEnabled(False)
        self.btn_toggle.setEnabled(False)
        self.model_menu.setEnabled(False)
        self.cmb_model.setEnabled(False)

    def _on_model_load_finished(self, success: bool) -> None:
        self.manage.setEnabled(True)
        self.btn_toggle.setEnabled(success)
        if not success:
            self.show()
        self.model_menu.setEnabled(True)
        self.cmb_model.setEnabled(True)

    def _on_transcript_ready(self, text: str, elapsed: float) -> None:
        self.lbl_transcript.setText(f"[{elapsed:.2f}s · {MODELS[self.active_model_key]['short']}] {text}")

    def _on_gpu_changed(self, name: str) -> None:
        self.lbl_gpu.setText(f"GPU: {name}")

    def _spawn_worker(self, target) -> None:
        if not self.running:
            return
        with self._worker_lock:
            if not self.running:
                return
            t_ref: list[threading.Thread] = []

            def _runner():
                try:
                    target()
                finally:
                    with self._worker_lock:
                        if t_ref:
                            self._worker_threads.discard(t_ref[0])

            t = threading.Thread(target=_runner, daemon=True)
            t_ref.append(t)
            self._worker_threads.add(t)
            t.start()

    def _start_model_load(self, model_key) -> None:
        if not self.running:
            return
        self.active_model_key = model_key
        self.is_loading_model = True
        self.is_ready = False
        self.bridge.model_load_started.emit()
        self._load_thread = threading.Thread(target=self._load_model_worker, daemon=True)
        self._load_thread.start()

    def _load_model_worker(self) -> None:
        spec = MODELS[self.active_model_key]
        model_path = spec["path"]
        cache_dir = spec["cache_dir"]
        success = False

        if not self.running:
            self.is_loading_model = False
            return

        with self.model_lock:
            t0 = time.time()
            try:
                if not self.running:
                    return
                if not model_path.exists():
                    raise FileNotFoundError(tr(f"Model not found: {model_path}", f"Модель не найдена: {model_path}"))

                with self.pipe_lock:
                    if self.pipe is not None:
                        self.is_ready = False
                        before = get_process_vram_mb()
                        self.pipe = None
                        gc.collect()
                        log(f"Unload VRAM {before:.1f} -> {get_process_vram_mb():.1f} MiB")

                try:
                    store.verify(self.active_model_key, model_path)
                except (OSError, ValueError) as ve:
                    self.model_load_failed.add(self.active_model_key)
                    raise ve
                cache_dir.mkdir(parents=True, exist_ok=True)
                has_cache = any(cache_dir.iterdir())
                if self.running:
                    if has_cache:
                        self.bridge.status_changed.emit(
                            tr(f"● Loading {MODELS[self.active_model_key]['short']} on Intel GPU…", f"● Загрузка {MODELS[self.active_model_key]['short']} на Intel GPU..."),
                            "#f9e2af",
                        )
                    else:
                        self.bridge.status_changed.emit(
                            tr(f"● Compiling GPU shaders for {MODELS[self.active_model_key]['short']}…", f"● Первый запуск {MODELS[self.active_model_key]['short']}: компиляция шейдеров GPU..."),
                            "#f9e2af",
                        )

                core = ov.Core()
                devices = core.available_devices
                if not any(d.split(".")[0] == DEVICE for d in devices):
                    raise RuntimeError(
                        tr(f"OpenVINO GPU unavailable ({devices}). CPU fallback disabled.", f"Intel Arc GPU не обнаружен в OpenVINO (доступны: {devices}). Fallback на CPU запрещён.")
                    )

                gpu_name = core.get_property(DEVICE, "FULL_DEVICE_NAME")
                pipe = openvino_genai.ASRPipeline(
                    str(model_path),
                    DEVICE,
                    CACHE_DIR=str(cache_dir),
                )

                if not self.running:
                    pipe = None
                    gc.collect()
                    log("Aborted model load during shutdown")
                    return

                with self.pipe_lock:
                    if not self.running:
                        pipe = None
                        gc.collect()
                        log("Aborted model load during shutdown")
                        return
                    self.pipe = pipe
                    self.active_device = DEVICE
                    self.is_ready = True

                elapsed = time.time() - t0
                vram_mb = get_process_vram_mb()
                gpu_info = tr(f"{gpu_name} · VRAM: {vram_mb / 1024:.2f} GiB", f"{gpu_name} · VRAM: {vram_mb / 1024:.2f} ГБ") if vram_mb > 0 else gpu_name
                self.bridge.gpu_changed.emit(gpu_info)
                log(
                    f"Model {self.active_model_key} loaded on {DEVICE} ({gpu_name}) "
                    f"in {elapsed:.2f}s | resident VRAM: {vram_mb:.1f} MB"
                )
                self.bridge.status_changed.emit(
                    tr(f"● Ready: {MODELS[self.active_model_key]['short']} ({elapsed:.1f}s, {DEVICE})", f"● Готов: {MODELS[self.active_model_key]['short']} ({elapsed:.1f}s, {DEVICE})"),
                    "#a6e3a1",
                )
                self.model_load_failed.discard(self.active_model_key)
                success = True
                play_chime("ready")
            except Exception as e:
                if not model_path.exists():
                    self.model_load_failed.add(self.active_model_key)
                with self.pipe_lock:
                    self.pipe = None
                    self.is_ready = False
                log(f"Model load error ({self.active_model_key}): {e}")
                if self.running:
                    self.bridge.gpu_changed.emit(tr("Initialization failed (CPU fallback disabled)", "Ошибка инициализации (fallback на CPU отключён)"))
                    self.bridge.status_changed.emit(tr(f"● Loading failed: {e}", f"● Ошибка загрузки: {e}"), "#f38ba8")
                    play_chime("error")
            finally:
                self.is_loading_model = False
                if self.running:
                    self.bridge.model_load_finished.emit(success)

    def _start_ipc_server(self) -> None:
        try:
            if SOCK_PATH.exists():
                SOCK_PATH.unlink()
            srv = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
            srv.bind(str(SOCK_PATH))
            os.chmod(SOCK_PATH, 0o600)
            srv.settimeout(0.5)
            srv.listen(8)
            self.sock_server = srv
        except Exception as e:
            log(f"IPC socket bind error: {e}")
            return

        def _accept_loop():
            while self.running:
                try:
                    conn, _ = srv.accept()
                except socket.timeout:
                    continue
                except OSError:
                    break
                with conn:
                    if not self.running:
                        break
                    try:
                        cmd = conn.recv(256).decode("utf-8", "ignore").strip().lower()
                        if not self.running:
                            break
                        if cmd == "toggle":
                            self.on_hotkey_toggle()
                            conn.sendall(b"ok\n")
                        elif cmd == "start":
                            if not self.is_recording:
                                self.on_hotkey_toggle()
                            conn.sendall(b"ok\n")
                        elif cmd == "stop":
                            if self.is_recording:
                                self.on_hotkey_toggle()
                            conn.sendall(b"ok\n")
                        elif cmd == "show":
                            self.bridge.show_requested.emit()
                            conn.sendall(b"ok\n")
                        elif cmd == "quit":
                            self.bridge.quit_requested.emit()
                            conn.sendall(b"ok\n")
                        elif cmd == "status":
                            st = "recording" if self.is_recording else ("ready" if self.is_ready else "loading" if self.is_loading_model else "unavailable")
                            conn.sendall(f"{st}\n".encode())
                    except Exception:
                        pass

        self._ipc_thread = threading.Thread(target=_accept_loop, daemon=True)
        self._ipc_thread.start()

    def _stop_recording_proc(self, force_fast: bool = False) -> bool:
        """Stop active pw-record subprocess and join stdout reader thread cleanly."""
        with self.lock:
            was_recording = self.is_recording or (self.rec_proc is not None)
            self.is_recording = False
            proc = self.rec_proc
            reader = self.rec_reader_thread
            self.rec_proc = None
            self.rec_reader_thread = None

        if not was_recording:
            return False

        if proc is not None:
            wait_sec = 0.5 if force_fast else 2.0
            try:
                if force_fast:
                    proc.terminate()
                else:
                    proc.send_signal(signal.SIGINT)
                proc.wait(timeout=wait_sec)
            except Exception:
                try:
                    proc.kill()
                    proc.wait(timeout=0.5)
                except Exception:
                    pass
            try:
                if proc.stdout is not None:
                    proc.stdout.close()
            except Exception:
                pass

        if reader is not None and reader is not threading.current_thread():
            reader.join(timeout=0.5 if force_fast else 2.0)

        return True

    def on_hotkey_toggle(self) -> None:
        if not self.running:
            return
        now = time.time()
        if now - self.last_toggle_time < 0.35:
            return
        self.last_toggle_time = now

        if self.processing or self.manager:
            return
        if not self.is_recording:
            self._spawn_worker(self.start_recording)
        else:
            self._spawn_worker(self.stop_recording)

    def start_recording(self) -> None:
        if not self.running:
            return
        if not self.is_ready:
            play_chime("error")
            return

        with self.lock:
            if not self.running or self.is_recording or self.manager or not self.is_ready:
                return
            if not self.running:
                return


            cmd = [
                "pw-record",
                "--container=raw",
                f"--rate={SAMPLE_RATE}",
                "--channels=1",
                "--format=f32",
            ]
            if self.target_source:
                cmd.append(f"--target={self.target_source}")
            cmd.append("-")

            self.rec_chunks = []
            try:
                self.rec_proc = subprocess.Popen(
                    cmd,
                    stdout=subprocess.PIPE,
                    stderr=subprocess.DEVNULL,
                )
            except Exception as e:
                log(f"pw-record start error: {e}")
                play_chime("error")
                return

            self.is_recording = True
            self.bridge.recording_changed.emit(True)
            self.bridge.status_changed.emit(tr("● Recording…", "● Идёт запись..."), "#f38ba8")
            play_chime("rec_start")

            proc = self.rec_proc

            def _read_stdout():
                assert proc.stdout is not None
                try:
                    while True:
                        chunk = proc.stdout.read(4096)
                        if not chunk:
                            break
                        self.rec_chunks.append(chunk)
                except Exception:
                    pass

            self.rec_reader_thread = threading.Thread(target=_read_stdout, daemon=True)
            self.rec_reader_thread.start()

    def stop_recording(self) -> None:
        self.processing = True
        try:
            self._finish_recording()
        finally:
            self.processing = False

    def _finish_recording(self) -> None:
        if not self._stop_recording_proc(force_fast=False):
            return

        if not self.running:
            self.rec_chunks = []
            return

        self.bridge.recording_changed.emit(False)
        self.bridge.status_changed.emit(tr("● Transcribing (GPU)…", "● Распознавание (GPU)..."), "#89b4fa")
        play_chime("rec_stop")

        raw = b"".join(self.rec_chunks)
        self.rec_chunks = []
        n_bytes = len(raw) - (len(raw) % 4)
        if n_bytes == 0:
            self.bridge.status_changed.emit(self._ready_status_text(), "#a6e3a1")
            return

        audio = np.frombuffer(raw[:n_bytes], dtype=np.float32)
        duration = len(audio) / SAMPLE_RATE
        if duration < MIN_DURATION_SEC:
            self.bridge.status_changed.emit(self._ready_status_text(), "#a6e3a1")
            return

        rms = float(np.sqrt(np.mean(audio ** 2)))
        if rms < MIN_RMS_THRESHOLD:
            self.bridge.status_changed.emit(self._ready_status_text(), "#a6e3a1")
            return

        try:
            with self.pipe_lock:
                if not self.running or self.pipe is None:
                    if self.running:
                        self.bridge.status_changed.emit(tr("● No model loaded", "● Модель не загружена"), "#f38ba8")
                        play_chime("error")
                    return
                pipe = self.pipe
                gen_cfg = pipe.get_generation_config()
                if self.active_model_key == "qwen3":
                    gen_cfg.language = self.qwen_language if self.qwen_language else None
                    ctx = self.qwen_context.strip()
                    gen_cfg.context = ctx if ctx else None
                    gen_cfg.max_new_tokens = QWEN_MAX_NEW_TOKENS
                    gen_cfg.num_beams = 1
                    gen_cfg.return_timestamps = False
                else:
                    gen_cfg.language = {"Russian": WHISPER_LANGUAGE, "English": "<|en|>", "": None}[self.qwen_language]
                    gen_cfg.task = WHISPER_TASK

                t0 = time.time()
                res = pipe.generate(audio, gen_cfg)
                elapsed = time.time() - t0

            if not self.running:
                return

            text = "".join(getattr(res, "texts", [str(res)])).strip()
            rtf = elapsed / duration if duration > 0 else 0.0
            try:
                pm = res.perf_metrics
                langs = getattr(res, "languages", [])
                log(
                    f"ASR [{MODELS[self.active_model_key]['short']}] dev={self.active_device} dur={duration:.2f}s "
                    f"wall={elapsed:.3f}s rtf={rtf:.3f} "
                    f"enc={pm.get_encode_inference_duration().mean:.1f}ms "
                    f"tpot={pm.get_tpot().mean:.2f}ms toks={pm.get_num_generated_tokens()} "
                    f"langs={langs}"
                )
            except Exception:
                log(f"ASR [{MODELS[self.active_model_key]['short']}] dev={self.active_device} dur={duration:.2f}s wall={elapsed:.3f}s rtf={rtf:.3f}")

            if text and self.running:
                self.bridge.transcript_ready.emit(text, elapsed)
                self._paste_text(text)
            if self.running:
                self.bridge.status_changed.emit(self._ready_status_text(), "#a6e3a1")
        except Exception as e:
            log(f"Inference error: {e}")
            if self.running:
                self.bridge.status_changed.emit(tr(f"● Recognition failed: {e}", f"● Ошибка инференса: {e}"), "#f38ba8")
                play_chime("error")

    def _paste_text(self, text: str) -> None:
        try:
            subprocess.run(
                ["wl-copy", "--type", "text/plain;charset=utf-8"],
                input=text.encode("utf-8"),
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
                timeout=2,
                check=True,
            )
            if self.paste_mode != "copy_only":
                time.sleep(0.06)
                self.kbd.send_paste(with_shift=(self.paste_mode == "ctrl_shift_v"))
            play_chime("done")
        except Exception as e:
            log(f"Paste error: {e}")
            play_chime("error")

    def quit_app(self, reason: str = "user") -> None:
        if self._quitting:
            return
        self._quitting = True
        self.running = False
        if self.manager:
            self.manager.force_close()
        log(f"Quitting ArcVoice Linux ({reason})...")

        stop_all_chimes()

        if self.sock_server is not None:
            try:
                self.sock_server.shutdown(socket.SHUT_RDWR)
            except Exception:
                pass
            try:
                self.sock_server.close()
            except Exception:
                pass
            self.sock_server = None
        try:
            if SOCK_PATH.exists():
                SOCK_PATH.unlink()
        except Exception:
            pass
        if self._ipc_thread is not None and self._ipc_thread is not threading.current_thread():
            self._ipc_thread.join(timeout=0.6)

        if self._stop_recording_proc(force_fast=True):
            log("Stopped active PipeWire recording during shutdown")
        self.rec_chunks = []

        with self._worker_lock:
            threads_to_join = list(self._worker_threads)
        if self._load_thread is not None and self._load_thread.is_alive():
            threads_to_join.append(self._load_thread)

        deadline = time.monotonic() + 2.5
        cur = threading.current_thread()
        for t in threads_to_join:
            if t is cur:
                continue
            rem = deadline - time.monotonic()
            if rem <= 0:
                break
            t.join(timeout=rem)

        self.release_pipeline(reason="quit")

        self.kbd.close()
        self.tray.hide()
        QApplication.quit()


def acquire_single_instance():
    LOCK_PATH.parent.mkdir(parents=True, exist_ok=True)
    lock_fd = open(LOCK_PATH, "w")
    try:
        fcntl.flock(lock_fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
        lock_fd.write(str(os.getpid()))
        lock_fd.flush()
        return lock_fd
    except BlockingIOError:
        lock_fd.close()
        return None


def send_ipc(cmd: str) -> bool:
    if not SOCK_PATH.exists():
        return False
    try:
        with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as s:
            s.settimeout(1.5)
            s.connect(str(SOCK_PATH))
            s.sendall(f"{cmd}\n".encode())
            s.recv(64)
        return True
    except Exception:
        return False


def main() -> None:
    minimized = "--minimized" in sys.argv
    lock_fd = acquire_single_instance()
    if lock_fd is None:
        send_ipc("show")
        sys.exit(0)

    _chimes_disabled.clear()
    log("Starting ArcVoice Linux")
    app = QApplication(sys.argv)
    app.setQuitOnLastWindowClosed(False)
    app.setApplicationName("ArcVoice Linux")

    win = ArcVoiceApp()
    if not minimized:
        win.show()

    sig_r, sig_w = socket.socketpair(socket.AF_UNIX, socket.SOCK_STREAM)
    sig_r.setblocking(False)
    sig_w.setblocking(False)
    prev_wakeup_fd = signal.set_wakeup_fd(sig_w.fileno(), warn_on_full_buffer=False)

    def _noop_signal_handler(_signum, _frame) -> None:
        pass

    for sig in (signal.SIGINT, signal.SIGTERM, signal.SIGHUP):
        signal.signal(sig, _noop_signal_handler)

    notifier = QSocketNotifier(sig_r.fileno(), QSocketNotifier.Type.Read, app)

    def _on_signal_fd() -> None:
        notifier.setEnabled(False)
        sig_bytes = b""
        while True:
            try:
                chunk = sig_r.recv(64)
                if not chunk:
                    break
                sig_bytes += chunk
            except BlockingIOError:
                break
            except OSError:
                break
        names: list[str] = []
        for b in sig_bytes:
            try:
                names.append(signal.Signals(b).name)
            except ValueError:
                names.append(str(b))
        reason = f"signal({','.join(names) or 'unknown'})"
        win.quit_app(reason=reason)

    notifier.activated.connect(_on_signal_fd)
    app.aboutToQuit.connect(lambda: win.quit_app(reason="aboutToQuit"))
    app.commitDataRequest.connect(lambda _mgr: win.quit_app(reason="sessionShutdown"))

    try:
        rc = app.exec()
    finally:
        try:
            signal.set_wakeup_fd(prev_wakeup_fd)
        except Exception:
            try:
                signal.set_wakeup_fd(-1)
            except Exception:
                pass
        for s in (sig_r, sig_w):
            try:
                s.close()
            except Exception:
                pass
        lock_fd.close()
    sys.exit(rc)


if __name__ == "__main__":
    main()
