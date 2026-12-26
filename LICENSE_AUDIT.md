# BRT™ ArcVoice — Аудит совместимости с `GPL-3.0-or-later`

Дата аудита: **26.12.2026**
Ветка: `dev/release-readiness-v3`
Выбранная лицензия проекта: **GNU General Public License v3.0 or later (`GPL-3.0-or-later`)**.

## 1. Итоговый вердикт

- **Исходный код BRT™ ArcVoice:** совместим с `GPL-3.0-or-later`. Заимствованного стороннего кода с несовместимыми лицензиями не обнаружено.
- **Комбинированные бинарные пакеты Linux (DEB, RPM, portable `.tar.gz`):** совместимы с GPLv3 при условии **двух обязательных мер**:
  1. **Исключение неиспользуемого `_dbm.cpython-314-x86_64-linux-gnu.so` из CPython** (`python-build-standalone`): модуль статически содержит **Oracle Berkeley DB 6.0.19 (`AGPL-3.0-only`)**. ArcVoice не использует `dbm`, `_dbm` или `shelve`. Модуль удаляется при сборке stage в `packaging/build_stage.py` (наряду с `_tkinter`).
  2. **Распространение комбинированной бинарной сборки под `GPL-3.0`** (так как в `PySide6_Essentials 6.12.0` / `Qt 6.12.0` входят библиотеки под `LGPL-3.0-only OR GPL-2.0-only OR GPL-3.0-only`, а отдельные модули Qt вроде `QtWaylandCompositor` / `QtLottie` распространяются upstream под `GPL-3.0-only`). При этом сам исходный код ArcVoice остаётся `GPL-3.0-or-later`.
- **Сторонние модели (`Whisper`, `Qwen3-ASR`):** не входят в пакеты, не перелицензируются под GPL и сохраняют свои исходные лицензии (`MIT` и `Apache-2.0`).
- **Остаточные вопросы, требующие внимания владельца (не являются несовместимостью библиотек):**
  1. Подтверждение авторства / чистоты прав на графические ресурсы (`icon.ico`, `icon_ready.png`, `icon_rec.png`).
  2. Организация предоставления **Corresponding Source** (GPLv3 §6(d) / §6(b)) при публичной раздаче бинарных сборок (см. раздел 5).

---

## 2. Покомпонентная таблица совместимости

### 2.1. Собственный код и ресурсы
| Компонент | Происхождение | Лицензия | Совместимость с `GPL-3.0-or-later` |
| --- | --- | --- | --- |
| `arc_voice_linux.py`, `arc_voice_toggle.py`, `model_store.py`, `model_dialog.py`, `test_*.py`, `packaging/*.py`, `*.sh` | Собственный код ByReT (FqU); проверка `grep` на чужие copyright/adapted headers чиста | `GPL-3.0-or-later` | Совместимо |
| Исторические Windows-скрипты (`arc_voice.pyw`, `arc_voice_v2.pyw`, `voice_typing.py`, `experiments/`, `*.bat`, `*.vbs`) | Собственный код; **Experimental / Unsupported — provided as is.** | `GPL-3.0-or-later` | Совместимо (не входят в Linux-пакеты) |
| `icon.ico` (7508 B), `icon_ready.png` (478 B), `icon_rec.png` (480 B) | Добавлены в коммите `09cba656f8`. Визуально — простые 3-цветные геометрические иконки микрофона (64×64 PNG, без EXIF/текстовых метаданных) | **Требуется подтверждение владельца** | См. раздел 4 |

### 2.2. Компоненты, входящие в бинарные пакеты Linux
| Компонент | Версия | Исходная лицензия | Включённые тексты/уведомления | Совместимость |
| --- | --- | --- | --- | --- |
| **CPython** (`python-build-standalone`) | `3.14.10` | `PSF-2.0` | `licenses/cpython/LICENSE.txt` | Совместимо с GPLv3 |
| └ OpenSSL (встроен в CPython) | `3.5.9` | `Apache-2.0` | Ссылки в `THIRD-PARTY.txt` / `CORRESPONDING-SOURCE.txt` | Совместимо (Apache-2.0 → GPLv3 односторонне) |
| └ SQLite | `3.54.1` | Public Domain | То же | Совместимо |
| └ libffi, zlib, bzip2, xz/liblzma, zstd, expat 2.11.0, libedit, ncurses 6.5, mpdecimal, libuuid, HACL* | см. `libpython3.14` | `MIT`, `Zlib`, `bzip2`, `0BSD`, `BSD-2/3-Clause`, `Apache-2.0` | То же | Совместимо |
| └ `_dbm.cpython-314-x86_64-linux-gnu.so` (Berkeley DB 6.0.19) | `6.0.19` | **`AGPL-3.0-only`** | **Удалён из stage** (`packaging/build_stage.py`) | Не используется и **не поставляется** в пакетах |
| **PySide6_Essentials** | `6.12.0` | `LGPL-3.0-only OR GPL-2.0-only OR GPL-3.0-only` | `licenses/qt-pyside6/{GPL-3,LGPL-3}.txt` (wheel не содержит текстов) | Совместимо под **`GPL-3.0`** |
| **shiboken6** | `6.12.0` | `LGPL-3.0-only OR GPL-2.0-only OR GPL-3.0-only` | То же | Совместимо под **`GPL-3.0`** |
| **Qt 6 libraries** (в составе `PySide6_Essentials`, вкл. `QtWaylandCompositor`, `QtLottie`) | `6.12.0` | `LGPL-3.0-only` / `GPL-3.0-only` (отдельные модули) | То же | Совместимо под **`GPL-3.0`** (комбинированный пакет распространяется под GPL-3.0) |
| └ ICU (в составе Qt) | `73` | Unicode / ICU License | Пермиссивная, отмечена в `THIRD-PARTY.txt` | Совместимо с GPLv3 |
| **openvino** | `2026.4.1` | `Apache-2.0` | `LICENSE` + `onednn_third-party-programs.txt`, `onetbb_third-party-programs.txt`, `runtime-third-party-programs.txt` | Совместимо (Apache-2.0 → GPLv3) |
| └ `liburing` (в `runtime-third-party-programs.txt`) | — | `LGPL-2.1 OR MIT` (OpenVINO использует под **MIT**) | В составе `runtime-third-party-programs.txt` | Совместимо |
| └ `oneTBB` workaround (bug 62258) | — | `GPL-3.0 WITH GCC-exception-3.1` | В составе `onetbb_third-party-programs.txt` | Совместимо |
| └ Прочие вложенные (oneDNN, gflags, ITT, safe string, pugixml, rapidjson, XByak, cnpy, zlib, ONNX, Paddle, TF, nlohmann/json, flatbuffers, OpenCV, level-zero, onnxruntime, libxsmm, compute-runtime, snappy, kleidiai, yaml-cpp, XeTLA, Boost, Doctest и др.) | — | Пермиссивные (`Apache-2.0`, `BSD-2/3-Clause`, `MIT`, `Zlib`, `BSL-1.0`) | В составе 3 файлов `*-third-party-programs.txt` | Совместимо |
| **openvino-genai** | `2026.4.1.0` | `Apache-2.0` | `LICENSE` + `third-party-programs.txt` | Совместимо |
| **openvino-tokenizers** | `2026.4.1.0` | `Apache-2.0` | `LICENSE` + `third-party-programs.txt` | Совместимо |
| **openvino-telemetry** | `2025.2.0` | `Apache-2.0` | `LICENSE` | Совместимо |
| **numpy** | `2.5.4` | `BSD-3-Clause AND 0BSD AND MIT AND Zlib AND CC0-1.0` | Все 17 файлов из `dist-info/licenses/` | Совместимо |
| └ `numpy.libs/libscipy_openblas64_*.so` | — | `BSD-3-Clause` | В `numpy-2.5.4/licenses/LICENSE.txt` | Совместимо |
| └ `numpy.libs/libgfortran*.so` | — | `GPL-3.0-or-later WITH GCC-exception-3.1` | В `numpy-2.5.4/licenses/LICENSE.txt` | Совместимо |
| └ `numpy.libs/libquadmath*.so` | — | `LGPL-2.1-or-later` | `numpy-2.5.4/licenses/LICENSE.txt` + `licenses/numpy-2.5.4/LGPL-2.1.txt` | Совместимо |

*Примечание:* системные библиотеки (glibc, Mesa/OpenGL/EGL, Wayland, PipeWire, Fontconfig, FreeType, GLib, D-Bus, zlib, libstdc++, libgcc, ocl-icd) **не вшиваются** в пакеты, а объявляются зависимостями ОС (Debian/Fedora).

### 2.3. Windows-only зависимости в `uv.lock` (не входят в Linux-пакеты)
| Пакет | Версия | Лицензия (PyPI) | Совместимость с `GPL-3.0-or-later` |
| --- | --- | --- | --- |
| `keyboard` | `0.13.5` | `MIT` | Совместимо |
| `pillow` | `13.0.0` | `MIT-CMU` | Совместимо |
| `pyperclip` | `1.11.0` | `BSD` | Совместимо |
| `pystray` | `0.19.5` | `LGPL-3.0` | Совместимо |
| `scipy` | `1.18.1` | `BSD-3-Clause` | Совместимо |
| `sounddevice` | `0.5.6` | `MIT` | Совместимо |
| `cffi` | `2.1.1` | `MIT-0` | Совместимо |
| `pycparser` | `3.12` | `BSD-3-Clause` | Совместимо |
| `six` | `1.17.0` | `MIT` | Совместимо |

---

## 3. Модели ASR (рассматриваются отдельно, НЕ под GPL)

Веса моделей **не включены** в репозиторий и распространяемые пакеты и **не перелицензируются** под `GPL-3.0-or-later`:
- `OpenVINO/whisper-large-v3-turbo-fp16-ov` (производная от `openai/whisper-large-v3-turbo`): **MIT License**.
- `FqU/Qwen3-ASR-1.7B-OpenVINO-FP16-INT8` (производная от `Qwen/Qwen3-ASR-1.7B`): **Apache License 2.0**.
- `circulus/Qwen3-ASR-1.7B-int8-ov` (legacy, только локальный read-only импорт): производная от `Qwen/Qwen3-ASR-1.7B` (**Apache License 2.0**).

---

## 4. Аудит графических ресурсов (иконок)

| Файл | Размер | SHA-256 | Описание и метаданные |
| --- | ---: | --- | --- |
| `icon.ico` | 7508 B | `981604cd084cfb0916a0e5e59202f5ebfde1f4216c72a3e021d7accd81e53c30` | MS Windows icon (5 размеров PNG), без метаданных |
| `icon_ready.png` | 478 B | `2c1aedd302e3b58d56de735ea418841c2ab77ab21b330b4d6289d3c168817906` | 64×64 RGBA, 3 цвета: `#0071C5` (синий круг), белый микрофон, прозрачный фон; без EXIF/tEXt |
| `icon_rec.png` | 480 B | `b2f9b29a07af046339685c3ecd876994bd7d0c9155c93b0661a5e626e9a6c9ca` | 64×64 RGBA, 3 цвета: `#DC2626` (красный круг), белый микрофон, прозрачный фон; без EXIF/tEXt |

**Неопределённость для владельца:** файлы были добавлены в первом коммите `09cba656f8` без сопроводительного описания происхождения. До публичной публикации владельцу необходимо письменно подтвердить, что иконки созданы самостоятельно (или указать их исходную лицензию/атрибуцию).

---

## 5. Обязательства при распространении бинарных пакетов (помимо включения текстов лицензий)

Простое наличие файлов `GPL-3.txt` и `LGPL-3.txt` в архиве **не исчерпывает** требований GPLv3/LGPLv3/Apache-2.0. Ниже — статус каждого требования:

| Требование | Норма | Как выполнено / что требуется при публикации |
| --- | --- | --- |
| Сохранение авторских прав и уведомлений | GPLv3 §4–5, Apache-2.0 §4(c), BSD, MIT | В корне и в пакетах (`usr/share/doc/brt-arcvoice/` + корень portable) поставляются `LICENSE`, `NOTICE`, `THIRD-PARTY.txt`, `CORRESPONDING-SOURCE.txt` и `licenses/` со всеми `third-party-programs.txt` и лицензиями NumPy/CPython/Qt/OpenVINO |
| Тексты лицензий (вкл. LGPL-2.1, LGPL-3.0, GPL-3.0) | GPLv3 §4, LGPLv3 §4(a), LGPLv2.1 §1 | Скопированы `GPL-3.txt`, `LGPL-3.txt`, `LGPL-2.1.txt` (для `libquadmath`), `cpython/LICENSE.txt`, все `LICENSE`/`third-party-programs.txt` из колёс |
| Уведомление об изменениях / отсутствии гарантии | GPLv3 §5, §15–16 | В `LICENSE`, `NOTICE`, SPDX-заголовках собственных исходников и метаданных `pyproject.toml` / `brt-build.yml` (`license: GPL-3.0-or-later`) |
| Возможность модификации приложения и замены библиотек | GPLv3 §6, LGPLv3 §4(d), LGPLv2.1 §6 | Исходные `.py`-файлы приложения поставляются в открытом виде (не скомпилированы в бинарник); все `.so` (Qt/PySide6, OpenVINO, NumPy, `libquadmath`, `libgfortran`, `libpython3.14`) линкуются динамически и могут быть заменены пользователем; сборочные скрипты `packaging/` и `uv.lock` открыты |
| **Corresponding Source** для бинарных сборок | GPLv3 §6(d) / §6(b) | В пакетах включён `CORRESPONDING-SOURCE.txt` с точными версиями, ссылками и описанием пересборки. **Перед публичным релизом на GitHub Releases** для безусловного соблюдения GPLv3 §6(d) рекомендуется дополнительно приложить/зеркалировать точные исходники сторонних скомпилированных компонентов (Qt/PySide6 6.12.0, OpenVINO 2026.4.1, NumPy 2.5.4 + OpenBLAS/GCC libs, CPython 3.14.10) на том же сервере загрузок либо оформить письменное предложение (Written Offer) на 3 года по §6(b). |
| Граница товарных знаков | GPLv3 §7(e), Apache-2.0 §6 | В `NOTICE` явно указано, что права на знак `BRT™` не передаются лицензией |
| Исключение AGPLv3 из бинарных сборок | AGPL-3.0 | Неиспользуемый `_dbm.cpython-314-x86_64-linux-gnu.so` (Berkeley DB 6.0.19) автоматически удаляется на этапе `build_stage.py` и проверяется функцией `audit()` |

---

## 6. Первоисточники

- GNU General Public License v3.0: https://www.gnu.org/licenses/gpl-3.0.html
- GNU Lesser General Public License v3.0: https://www.gnu.org/licenses/lgpl-3.0.html
- GNU Lesser General Public License v2.1: https://www.gnu.org/licenses/old-licenses/lgpl-2.1.html
- FSF License List & Compatibility Matrix (Apache-2.0, PSF-2.0, GPLv3): https://www.gnu.org/licenses/license-list.html
- GCC Runtime Library Exception 3.1: https://www.gnu.org/licenses/gcc-exception-3.1.html
- Qt for Python / PySide6 Licensing: https://doc.qt.io/qtforpython-6/licenses.html
- Qt Modules Licensing (LGPL/GPL-3.0-only): https://doc.qt.io/qt-6/qtmodules.html
- Intel OpenVINO License & Third-Party Notices: https://github.com/openvinotoolkit/openvino/blob/master/LICENSE
- CPython License (`PSF-2.0`): https://docs.python.org/3/license.html
- python-build-standalone (Berkeley DB `_dbm` note): https://github.com/astral-sh/python-build-standalone
- NumPy License & Bundled Libraries: https://github.com/numpy/numpy/blob/main/LICENSE.txt
- OpenBLAS (`BSD-3-Clause`): https://github.com/OpenMathLib/OpenBLAS/blob/develop/LICENSE
- Whisper Large-v3 Turbo (`MIT`): https://huggingface.co/OpenVINO/whisper-large-v3-turbo-fp16-ov
- Qwen3-ASR 1.7B (`Apache-2.0`): https://huggingface.co/Qwen/Qwen3-ASR-1.7B
- FqU OpenVINO Qwen3-ASR export: https://huggingface.co/FqU/Qwen3-ASR-1.7B-OpenVINO-FP16-INT8
