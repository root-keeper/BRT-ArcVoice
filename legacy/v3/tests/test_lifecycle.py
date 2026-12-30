# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 ByReT (FqU)
import os
import sys
import tempfile
import threading
import time
import unittest
from pathlib import Path
from unittest.mock import MagicMock, patch

os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")

SRC_DIR = Path(__file__).resolve().parent.parent / "src"
if str(SRC_DIR) not in sys.path:
    sys.path.insert(0, str(SRC_DIR))

from PySide6.QtWidgets import QApplication, QMessageBox

import arc_voice_linux as app_mod
import arc_voice_toggle
import model_dialog
import model_store as store


def _ensure_qapp():
    app = QApplication.instance()
    if app is None:
        app = QApplication([])
        app.setQuitOnLastWindowClosed(False)
    return app


class LifecycleTests(unittest.TestCase):
    def setUp(self):
        self.qapp = _ensure_qapp()
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.enterContext(patch.object(store, "DATA", self.root / "models"))
        self.enterContext(patch.object(store, "CONFIG", self.root / "config"))
        self.enterContext(patch.object(store, "CACHE", self.root / "cache"))
        self.enterContext(patch.object(app_mod, "CONFIG_PATH", self.root / "config" / "config_v3.json"))
        self.enterContext(patch.object(app_mod, "LOG_PATH", self.root / "cache" / "arc_voice_linux.log"))
        self.enterContext(patch.object(app_mod, "SOCK_PATH", self.root / "runtime" / "arc_voice.sock"))
        self.enterContext(patch.object(app_mod, "LOCK_PATH", self.root / "runtime" / "arc_voice.lock"))
        self.enterContext(patch.object(app_mod, "AUTOSTART_DESKTOP", self.root / "config" / "autostart.desktop"))
        (self.root / "runtime").mkdir(parents=True, exist_ok=True)
        # Save and restore MODELS paths around each test
        self._orig_models = {k: dict(v) for k, v in app_mod.MODELS.items()}
        self.addCleanup(self._restore_models)
        for key in app_mod.MODELS:
            app_mod.MODELS[key]["path"] = store.managed(key)
            app_mod.MODELS[key]["cache_dir"] = store.CACHE / key

    def _restore_models(self):
        for key, orig in self._orig_models.items():
            app_mod.MODELS[key].clear()
            app_mod.MODELS[key].update(orig)

    def _make_app(self):
        with patch.object(app_mod, "VirtualKeyboard") as mock_kbd, \
             patch.object(app_mod.ArcVoiceApp, "_start_ipc_server"), \
             patch.object(app_mod.ArcVoiceApp, "load_or_prompt"):
            kbd = MagicMock()
            kbd.fd = None
            mock_kbd.return_value = kbd
            win = app_mod.ArcVoiceApp()
        self.addCleanup(self._cleanup_win, win)
        return win

    def _cleanup_win(self, win):
        win.running = False
        win._quitting = True
        try:
            win.tray.hide()
            win.close()
            win.deleteLater()
        except Exception:
            pass
        self.qapp.processEvents()

    def test_delete_active_model_releases_pipeline_before_unlink(self):
        win = self._make_app()
        key = "qwen3"
        dest = store.managed(key)
        dest.mkdir(parents=True, exist_ok=True)
        (dest / "config.json").write_text('{"model_type":"qwen3_asr"}')
        store.write_marker(dest, key)
        app_mod.MODELS[key]["path"] = dest
        win.active_model_key = key
        win.pipe = object()
        win.is_ready = True

        events = []
        orig_release = win.release_pipeline

        def tracked_release(reason="unload"):
            events.append(("release", dest.exists()))
            orig_release(reason=reason)

        orig_remove = store.remove

        def tracked_remove(k):
            events.append(("remove", win.pipe is None))
            orig_remove(k)

        dlg = model_dialog.ModelDialog(win, app_mod.MODELS, app_mod.tr)
        dlg.combo.setCurrentIndex(dlg.combo.findData(key))
        with patch.object(win, "release_pipeline", side_effect=tracked_release), \
             patch.object(store, "remove", side_effect=tracked_remove), \
             patch.object(model_dialog.QMessageBox, "question", return_value=QMessageBox.Yes):
            dlg.remove()
        dlg.deleteLater()

        self.assertEqual(events[:2], [("release", True), ("remove", True)])
        self.assertIsNone(win.pipe)
        self.assertFalse(win.is_ready)
        self.assertFalse((dest / "config.json").exists())

    def test_quit_app_during_download_cancels_and_closes_without_popup(self):
        win = self._make_app()
        started = threading.Event()
        cancelled = threading.Event()

        def fake_download(_key, event, _progress):
            started.set()
            if event.wait(timeout=5):
                cancelled.set()
                raise InterruptedError()
            return store.managed(_key)

        dlg = model_dialog.ModelDialog(win, app_mod.MODELS, app_mod.tr)
        win.manager = dlg

        with patch.object(store, "download", side_effect=fake_download), \
             patch.object(model_dialog.QMessageBox, "warning") as warn_mock, \
             patch.object(app_mod.QApplication, "quit"):
            dlg.start(None)
            self.assertTrue(started.wait(timeout=5))
            t0 = time.monotonic()
            win.quit_app(reason="test")
            elapsed = time.monotonic() - t0
            self.qapp.processEvents()

        self.assertTrue(cancelled.is_set())
        self.assertLess(elapsed, 3.0)
        warn_mock.assert_not_called()
        dlg.deleteLater()

    def test_uinput_denied_copy_only_and_paste_modes(self):
        with patch("os.open", side_effect=PermissionError("permission denied")):
            kbd = app_mod.VirtualKeyboard()
        self.assertIsNone(kbd.fd)
        self.assertFalse(kbd.send_paste(with_shift=False))

        win = self._make_app()
        win.kbd = MagicMock()
        win.kbd.fd = None

        with patch.object(app_mod.subprocess, "run") as run_mock, \
             patch.object(app_mod, "play_chime"):
            win.paste_mode = "copy_only"
            win._paste_text("hello")
            self.assertEqual(run_mock.call_args.args[0][0], "wl-copy")
            win.kbd.send_paste.assert_not_called()

            win.paste_mode = "ctrl_v"
            win._paste_text("hello")
            win.kbd.send_paste.assert_called_with(with_shift=False)

            win.paste_mode = "ctrl_shift_v"
            win._paste_text("hello")
            win.kbd.send_paste.assert_called_with(with_shift=True)

    def test_resource_paths_resolved_in_repo_layout(self):
        self.assertTrue(app_mod.ICON_READY_PATH.is_file())
        self.assertTrue(app_mod.ICON_REC_PATH.is_file())
        self.assertTrue(app_mod.LAUNCH_SCRIPT_PATH.is_file())
        self.assertTrue(arc_voice_toggle._launch_script().is_file())
