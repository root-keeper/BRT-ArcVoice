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
        self.stop.clicked.connect(self.cancel.set)
        self.combo.currentIndexChanged.connect(self.refresh)
        self.progress.connect(self.update_progress)
        self.finished_job.connect(self.finish)
        self.refresh()

    def refresh(self):
        key = self.combo.currentData()
        tr = self.tr_text
        path = self.models[key]["path"]
        state = tr("Not installed", "Не установлена")
        if (path / "config.json").is_file():
            state = tr("Installed", "Установлена") + f" · {path}"
        elif store.managed(key).with_suffix(".partial").exists():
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
        self.fetch.setEnabled(not self.busy and not store.managed(key).exists())
        self.delete.setEnabled(not self.busy and store.owned(key))
        self.stop.setEnabled(self.busy)

    def choose(self):
        folder = QFileDialog.getExistingDirectory(self, self.windowTitle())
        if folder:
            self.start(Path(folder))

    def start(self, path):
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
        if path:
            self.parent().use_path(self.combo.currentData(), path)
            self.accept()
        else:
            self.refresh()
            if error:
                QMessageBox.warning(self, self.windowTitle(), error)

    def reject(self):
        if self.busy:
            self.cancel.set()
        else:
            super().reject()

    def remove(self):
        key = self.combo.currentData()
        path = store.managed(key)
        question = self.tr_text("Delete downloaded files?", "Удалить скачанные файлы?")
        if QMessageBox.question(self, self.windowTitle(), f"{question}\n{path}",
                                QMessageBox.Yes | QMessageBox.No, QMessageBox.No) != QMessageBox.Yes:
            return
        try:
            store.remove(key)
            if self.models[key]["path"] == path:
                self.parent().use_path(key, store.locate(key))
        except (OSError, ValueError) as exc:
            QMessageBox.warning(self, self.windowTitle(), str(exc))
        self.refresh()
