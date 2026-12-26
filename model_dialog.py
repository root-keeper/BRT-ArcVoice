# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 ByReT (FqU)
import threading
from pathlib import Path

from PySide6.QtCore import Signal, Qt
from PySide6.QtWidgets import (QComboBox, QDialog, QFileDialog, QHBoxLayout,
                               QLabel, QMessageBox, QProgressBar, QPushButton, QVBoxLayout)
import model_store as store


class ModelDialog(QDialog):
    progress = Signal(int, float)
    finished_job = Signal(object, str)

    def __init__(self, parent, models, tr):
        super().__init__(parent)
        self.setWindowTitle(tr("Models", "Модели"))
        self.models = models
        self.tr_text = tr
        self.cancel = threading.Event()
        self.busy = False
        self._closing_for_quit = False
        layout = QVBoxLayout(self)
        self.combo = QComboBox()
        for key, spec in models.items():
            size = sum(x[0] for x in store.CATALOG[key]["files"].values())
            self.combo.addItem(f"{spec['label']}  ·  {size / 2**30:.2f} GiB", key)
        self.combo.setCurrentIndex(self.combo.findData(parent.active_model_key))
        self.link = QLabel()
        self.link.setOpenExternalLinks(True)
        self.info = QLabel()
        self.info.setWordWrap(True)
        self.info.setTextFormat(Qt.PlainText)
        self.bar = QProgressBar()
        for widget in (self.combo, self.link, self.info, self.bar):
            layout.addWidget(widget)
        row = QHBoxLayout()
        layout.addLayout(row)
        self.fetch = QPushButton(tr("Download / resume", "Скачать / продолжить"))
        self.local = QPushButton(tr("Open folder", "Выбрать папку"))
        self.delete = QPushButton(tr("Delete download", "Удалить загрузку"))
        self.stop = QPushButton(tr("Cancel", "Отмена"))
        for button in (self.fetch, self.local, self.delete, self.stop):
            row.addWidget(button)
        self.fetch.clicked.connect(lambda: self.start(None))
        self.local.clicked.connect(self.choose)
        self.delete.clicked.connect(self.remove)
        self.stop.clicked.connect(lambda: store.cancel_transfer(self.cancel))
        self.combo.currentIndexChanged.connect(self.refresh)
        self.progress.connect(self.update_progress)
        self.finished_job.connect(self.finish)
        self.refresh()

    def _managed_state(self, key):
        managed_dir = store.managed(key)
        is_owned = store.owned(key)
        has_part = store.has_partial(key)
        failed = key in getattr(self.parent(), "model_load_failed", set())
        damaged = is_owned and (not store.has_manifest_files(key, managed_dir) or failed)
        empty_dir = (
            managed_dir.exists()
            and managed_dir.is_dir()
            and not managed_dir.is_symlink()
            and not any(managed_dir.iterdir())
        )
        return managed_dir, is_owned, has_part, damaged, empty_dir

    def refresh(self):
        key = self.combo.currentData()
        tr = self.tr_text
        path = self.models[key]["path"]
        managed_dir, is_owned, has_part, damaged, empty_dir = self._managed_state(key)
        state = tr("Not installed", "Не установлена")
        if damaged:
            state = tr("Damaged / incomplete", "Повреждена / неполная") + f" · {managed_dir}"
        elif (path / "config.json").is_file():
            state = tr("Installed", "Установлена") + f" · {path}"
        elif has_part:
            state = tr("Incomplete", "Скачана частично")
        repo = store.CATALOG[key]["repo"]
        self.link.setText(f'<a href="https://huggingface.co/{repo}">{repo}</a>')
        if key == "qwen3":
            encoder = path / "openvino_encoder_model.bin"
            if encoder.is_file():
                primary = store.CATALOG[key]["files"][encoder.name][0]
                precision = "FP16" if encoder.stat().st_size == primary else "INT8"
                state += f"\nAudio {precision} · Text INT8"
            state += "\n" + tr("Download", "Загрузка") + " · Audio FP16 · Text INT8"
        self.info.setText(state)
        self.bar.reset()
        self.bar.setFormat("%p%")
        self.combo.setEnabled(not self.busy)
        self.local.setEnabled(not self.busy)
        can_fetch = (not managed_dir.exists()) or damaged or empty_dir
        self.fetch.setEnabled(not self.busy and can_fetch)
        self.delete.setText(
            tr("Delete partial download", "Удалить частичную загрузку")
            if (has_part and not is_owned)
            else tr("Delete download", "Удалить загрузку")
        )
        self.delete.setEnabled(not self.busy and (is_owned or has_part))
        self.stop.setEnabled(self.busy)

    def choose(self):
        folder = QFileDialog.getExistingDirectory(self, self.windowTitle())
        if folder:
            self.start(Path(folder))

    def start(self, path):
        if self.busy:
            return
        key = self.combo.currentData()
        self.cancel.clear()
        self.busy = True
        self.refresh()
        self.info.setText(self.tr_text("Verifying files…", "Проверка файлов…") if path else store.CATALOG[key]["repo"])

        def worker():
            try:
                if path:
                    store.verify(key, path, self.cancel)
                    result = path
                else:
                    result = store.download(key, self.cancel, self.progress.emit)
                self.finished_job.emit(result, "")
            except InterruptedError:
                self.finished_job.emit(None, "")
            except Exception as exc:
                self.finished_job.emit(None, str(exc))

        self.parent()._spawn_worker(worker)

    def update_progress(self, percent, speed):
        self.bar.setValue(percent)
        self.bar.setFormat(f"%p%  ·  {speed:.1f} MiB/s")

    def finish(self, path, error):
        self.busy = False
        if self._closing_for_quit or not getattr(self.parent(), "running", True):
            super().reject()
            return
        if path:
            self.parent().use_path(self.combo.currentData(), path)
            self.accept()
        else:
            self.refresh()
            if error:
                QMessageBox.warning(self, self.windowTitle(), error)

    def force_close(self):
        self._closing_for_quit = True
        store.cancel_transfer(self.cancel)
        super().reject()

    def reject(self):
        if self.busy and not self._closing_for_quit:
            store.cancel_transfer(self.cancel)
        else:
            super().reject()

    def remove(self):
        key = self.combo.currentData()
        is_owned = store.owned(key)
        has_part = store.has_partial(key)
        if not is_owned and not has_part:
            self.refresh()
            return
        path = store.managed(key) if is_owned else store.partial_path(key)
        question = (
            self.tr_text("Delete downloaded files?", "Удалить скачанные файлы?")
            if is_owned
            else self.tr_text("Delete partial download files?", "Удалить частично скачанные файлы?")
        )
        if QMessageBox.question(self, self.windowTitle(), f"{question}\n{path}",
                                QMessageBox.Yes | QMessageBox.No, QMessageBox.No) != QMessageBox.Yes:
            return
        try:
            if is_owned:
                if self.models[key]["path"] == path and key == self.parent().active_model_key:
                    self.parent().release_pipeline(reason="delete_active_model")
                store.remove(key)
                if has_part:
                    store.remove_partial(key)
                if self.models[key]["path"] == path:
                    self.parent().use_path(key, store.locate(key))
            else:
                store.remove_partial(key)
        except (OSError, ValueError) as exc:
            QMessageBox.warning(self, self.windowTitle(), str(exc))
        self.refresh()
