# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 ByReT (FqU)
"""Import check for an installed or staged tree. Does not load a model."""

from __future__ import annotations

import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent
APP = ROOT / "app"
sys.path.insert(0, str(APP))

import numpy  # noqa: E402
import openvino  # noqa: E402
import openvino_genai  # noqa: E402
import PySide6  # noqa: E402
import model_store  # noqa: E402

plugins = list((Path(PySide6.__file__).parent).rglob("libqwayland*.so"))
print(
    "packaging-import-ok",
    "numpy", numpy.__version__,
    "openvino", openvino.__version__,
    "genai", openvino_genai.__version__,
    "pyside", PySide6.__version__,
    "catalog", model_store.CATALOG["whisper"]["revision"][:12],
    "wayland-plugins", len(plugins),
)
