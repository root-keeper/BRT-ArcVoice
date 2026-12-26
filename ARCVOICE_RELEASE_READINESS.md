# BRT™ ArcVoice 3.0.0 — Отчёт о готовности к публичному релизу

Дата подготовки: **26.12.2026**
Рабочая ветка: `dev/release-readiness-v3` (локальная, создана от `origin/build/packaging-v3`; push, merge и публикация релиза **не выполнялись**).

---

## 1. Commit SHA и состояние Git

| Ветка / коммит | SHA-256 object ID | Примечание |
| --- | --- | --- |
| `origin/main` | `8748fddbc3943f58f39f308ba06eb59859c3c428202b33810af672bb9225fef9` | Не изменялась |
| `origin/build/packaging-v3` (PR #1) | `3ce1ea936b1a028e394e9cbf773fd37a49947c8ad7a641911e5dd86d659e52ef` | Опережает `main` на 2 коммита, отстаёт на 0 |
| `dev/release-readiness-v3` (код/упаковка/доки) | `2721de12518a8c8d6d9f39c0ba3986cea4e90e96349673c8b06bf928303f9262` | Основной коммит исправлений и тестов |
| `dev/release-readiness-v3` (финальный HEAD) | См. `git rev-parse HEAD` | Добавляет данный файл `ARCVOICE_RELEASE_READINESS.md` |

- Формат Git-объектов репозитория: **SHA-256** (64-значные hex SHA).
- Ветки `main` и `build/packaging-v3` не изменялись. Существующий draft release `v3.0.0` и PR #1 не изменялись.
- Пользовательские каталоги `~/.config/arcvoice`, `~/.local/share/arcvoice`, `~/.cache/arcvoice` и `/home/fqu/AI-Models` не модифицировались (время изменения `config_v3.json`, `arc_voice_linux.log` и `whisper-large-v3-turbo-fp16-ov/config.json` подтверждено неизменным).

---

## 2. Найденные проблемы и внесённые исправления

### 2.1. Интеграция Hugging Face (`snapshots.json`)
- **Проблема:** `qwen3.revision` временно указывал на изменяемую ветку `"main"`.
- **Проверка:** все 17 runtime-файлов `FqU/Qwen3-ASR-1.7B-OpenVINO-FP16-INT8` на ревизии `a99850c0b1778aa3bc8172d389f17ad4a22a9fef` повторно сверены с API-деревом Hugging Face, LFS OID и опубликованным `SHA256SUMS` — 100% совпадение имён, размеров и SHA-256. (Дополнительные 4 файла вне манифеста: `.gitattributes`, `LICENSE`, `README.md`, `SHA256SUMS`.)
- **Исправление:** `qwen3.revision` зафиксирован на `a99850c0b1778aa3bc8172d389f17ad4a22a9fef`. Идентификатор снимка `fp16-int8-bb0740b326c4a687` сохранён. Поддержка `Whisper FP16` и legacy `circulus Qwen INT8` сохранена. Повторная конвертация/квантизация не выполнялась.

### 2.2. Менеджер моделей и жизненный цикл (`model_store.py`, `model_dialog.py`, `arc_voice_linux.py`)
- **Найденные пробелы и исправления:**
  - **Повреждённые установленные файлы:** при `download()` для уже принадлежащей менеджеру директории запускается `verify()`. Если файлы отсутствуют или не проходят контрольную сумму, включается режим восстановления на месте (`repair_mode`): нетронутые валидные файлы остаются в `dest`, повреждённые/отсутствующие докачиваются в `.partial` и атомарно заменяются через `os.replace`, пользовательские файлы вне манифеста сохраняются.
  - **Ложная пометка «повреждена» при отсутствии GPU:** в `arc_voice_linux.py` `model_load_failed` теперь выставляется только при ошибках проверки/отсутствия файлов модели, а не при ошибке инициализации OpenVINO GPU.
  - **HTTP 200 / 206 / 416 и `Content-Range`:** строгая проверка `Content-Range` (`^bytes (\d+)-(\d+)/(\d+|\*)$`), совпадения `start == offset`, границ и `Content-Length` (при отсутствии нестандартного `Content-Encoding`), отклонение неожиданных HTTP-статусов. При `HTTP 416` partial удаляется и выполняется один повтор с нуля.
  - **Обрывы соединения, тайм-ауты, нехватка диска:** обработка `HTTPError`, `URLError`, `TimeoutError`, `IncompleteRead`, `HTTPException` с сохранением частичных байт для докачки. Предварительная проверка `shutil.disk_usage()` и проброс `ENOSPC` при записи. Защита от `ZeroDivisionError` в расчёте скорости и процента прогресса.
  - **Повреждённые и слишком большие partial-файлы:** файлы с `offset > size` автоматически сбрасываются; полные по размеру, но битые partial-файлы перепроверяются и перекачиваются; при ошибке SHA-256 после докачки выполняется один автоматический повтор с нуля.
  - **Параллельные операции:** введена внутрипроцессная (`_active_ops`) и межпроцессная (`fcntl.flock` на `DATA/.<key>-<snapshot>.lock`) блокировка `_operation_lock()` для `download()`, `remove()` и `remove_partial()`.
  - **Симлинки и выход за пределы каталога:** `_ensure_inside_data()`, `_safe_member_name()`, открытие каталогов через `O_DIRECTORY | O_NOFOLLOW`, открытие файлов через `dir_fd` + `O_NOFOLLOW`, отклонение симлинков на `dest`, `stage`, файлы внутри `.partial` и `.arcvoice`, а также path traversal (`../`, `/`, `\`, `\0`, `.arcvoice`) в манифесте.
  - **Безопасность маркера владения `.arcvoice`:** `owned()` проверяет `S_ISREG`, ограничение размера `<= 256` байт, строгий UTF-8 и отсутствие симлинков без падения UI; `write_marker()` использует `O_CREAT | O_EXCL | O_NOFOLLOW`.
  - **Удаление активной модели и частичных загрузок:** добавлен `release_pipeline()`. При удалении активной модели из `ModelDialog.remove()` pipeline освобождается **до** удаления файлов с диска. Добавлена кнопка и метод `remove_partial()` для очистки `.partial` без ручного удаления папок.
  - **Корректное закрытие во время загрузки:** `cancel_transfer()` закрывает/останавливает активный сокет HTTP-ответа, `ModelDialog.force_close()` отменяет передачу и закрывает диалог без показа `QMessageBox` во время выхода; таймаут ожидания воркеров увеличен до `2.5s`.
  - Сохранена константа `CHUNK_SIZE = 2**20` и совместимость со всеми 5 исходными тестами.

### 2.3. Упаковка и CI (`.github/workflows/brt-build.yml`, `packaging/build_stage.py`, `packaging/kde-setup.sh`)
- **CI workflow:**
  - Заменён изменяемый тег `@v1` на неизменяемый commit SHA `root-keeper/BRT-Build/.github/workflows/reusable-build.yml@cbf4efdd97b1e7118942059c5dd51e171f920c1182796f21ecec9c47bf3d50e0 # v1`.
  - `publish: false` подтверждено на всех заданиях (`debian-13`, `debian-14`, `fedora-45`).
  - На задании `portable` явно добавлено `permissions: contents: read`.
  - На вызовах reusable workflow оставлено `permissions: contents: write`, так как GitHub Actions статически требует совпадения прав с внутренним job `publish` внутри `BRT-Build` даже при `publish: false` (задокументировано в комментарии и в разделе блокеров/улучшений).
- **`packaging/kde-setup.sh`:**
  - Исправлен `TOGGLE`: для системной установки в `/usr/lib/brt-arcvoice` используется `/usr/bin/arc-voice-toggle`, для portable-архива — `env LD_LIBRARY_PATH=$BASE/runtime/lib PYTHONDONTWRITEBYTECODE=1 ...` (убрана неработающая в `.desktop` подстановка `${XDG_CACHE_HOME:-$HOME/.cache}`).
- **`packaging/build_stage.py`:**
  - Расширен `audit()` (добавлены `GEMINI.md`, `ARCVOICE_RELEASE_READINESS.md`, `.partial`, `.lock`, `.pyc`, `.pyo`).
  - `collect_licenses()` читает PEP 639 `License-Expression`, `License` и `Classifier: License ::`, копирует лицензионные тексты CPython, NumPy, OpenVINO/GenAI/Tokenizers/Telemetry и `LGPL-3.txt`/`GPL-3.txt` для Qt/PySide6 из `/usr/share/common-licenses` в `usr/share/doc/brt-arcvoice/licenses/` (67 записей в DEB).
  - Устанавливается `QT_QPA_PLATFORM=offscreen` по умолчанию перед запуском `unittest discover` для headless CI.
- **Проблема пустых каталогов RPM:**
  - Проверен исходный код `root-keeper/BRT-Build` (`cbf4efdd97b1e7118942059c5dd51e171f920c1182796f21ecec9c47bf3d50e0`): `scripts/brt_build.py` формирует `contents` исключительно из `iter_stage_files(stage)` (без `type: dir`), а `scripts` поддерживает только `systemd_units`.
  - Опасные скрипты удаления (`rm -rf`) и альтернативная система сборки **не добавлялись**.
  - При удалении RPM все упакованные файлы удаляются, остаются **462 пустых каталога** под `/usr/lib/brt-arcvoice`.
  - **Рекомендуемое безопасное исправление upstream в `BRT-Build`:** в `package_linux()` добавить записи `{"dst": "/usr/lib/...", "type": "dir", "file_info": {"mode": 0o755}}` для каталогов внутри package-owned префиксов (`/usr/lib/<name>`, `/usr/share/doc/<name>`) и выставить `PYTHONDONTWRITEBYTECODE=1` в `brt_build.py verify`.

---

## 3. Результаты всех тестов и сборок

### 3.1. Автоматические unit- и lifecycle-тесты
Команда: `QT_QPA_PLATFORM=offscreen uv run --locked python -m unittest discover -v -s . -p "test_*.py"`
Результат: **24 из 24 тестов — OK** (`0.425s`, 0 предупреждений).
- `test_model_store.py` (21 тест): все 5 исходных тестов сохранены + 16 новых (восстановление повреждённой модели с сохранением пользовательских файлов, отсутствующий файл, HTTP 200/206/416, некорректный `Content-Range`, неправильный `Content-Length`, неожиданный статус, обрыв соединения и докачка, тайм-аут/`URLError`, нехватка диска pre-flight и mid-write, слишком большой и битый partial, блокировка параллельной загрузки в одном и разных процессах, симлинки и traversal, безопасность `.arcvoice`, `remove_partial()`, пустая директория).
- `test_lifecycle.py` (3 теста): освобождение pipeline до удаления активной модели, корректный `quit_app()` во время загрузки без `QMessageBox`, `copy_only` при отказе доступа к `/dev/uinput` и режимы `ctrl_v` / `ctrl_shift_v`.

### 3.2. Реальная загрузка с Hugging Face (изолированный каталог)
- Репозиторий: `FqU/Qwen3-ASR-1.7B-OpenVINO-FP16-INT8`, ревизия `a99850c0b1778aa3bc8172d389f17ad4a22a9fef`.
- Фаза 1 (отмена): остановка за `3.77s`, сохранено `1,057,354` байт в `.partial`, `dest_exists=False`.
- Фаза 2 (докачка HTTP Range): завершено за `90.20s` (скорость `25.2–31.4 MiB/s`), `owned=True`, `partial_exists=False`.
- Фаза 3 (проверка SHA-256 всех 17 файлов): OK за `5.22s`.

### 3.3. Inference на Intel Arc B580 (GPU-only `ASRPipeline`, без изменения архитектуры)
Среда: Debian forky/sid, kernel `7.3.9+deb14-amd64`, `Intel(R) Arc(TM) B580 Graphics (dGPU)`, OpenVINO `available_devices = ['CPU', 'GPU']`.
Тестовое аудио (без персональных записей):
- EN: `en_16k.wav` (`5.86s`, публичный датасет `hf-internal-testing/librispeech_asr_dummy`)
- RU: `ru_16k.wav` (`3.65s`, публичный датасет `bond005/sberdevices_golos_10h_crowd`)

| Сценарий | Время / RTF | Результат / примечание |
| --- | --- | --- |
| Qwen3 cold load | `15.21s` | VRAM `2.0 -> 2329.5 MiB`, кэш `qwen3`: 27 файлов |
| Qwen3 warm load | `0.88s` (прямой) / `6.21–6.40s` (с проверкой SHA-256 в UI) | VRAM `2654.2 MiB` (прямой) / `2329.3–2363.4 MiB` (UI) |
| Qwen3 RU (forced / auto / context) | `1.141s (0.313)` / `0.467s (0.128)` / `0.364s (0.100)` | Точное распознавание; context корректно повлиял на регистр |
| Qwen3 EN (forced / auto / context) | `0.977s (0.167)` / `0.472s (0.081)` / `0.431s (0.074)` | Точное распознавание; context `Mister Quilter` сработал |
| Whisper cold load | `9.41s` | VRAM `2338.2 MiB`, кэш `whisper`: 20 файлов (отдельный от Qwen) |
| Whisper warm load | `0.83s` (прямой) / `5.74s` (с проверкой в UI) | VRAM `1665.8 MiB` (прямой) / `2473.6 MiB` (UI после switch) |
| Whisper RU (forced / auto) | `0.391s (0.107)` / `0.115s (0.032)` | `'Можешь включить сериал «Теория большого взрыва»?'` |
| Whisper EN (forced / auto) | `0.125s (0.021)` / `0.131s (0.022)` | `'Mr. Quilter is the apostle of the middle classes, and we are glad to welcome his gospel.'` |
| Переключение UI (`cmb_model`) Qwen3 → Whisper | `Unload VRAM 2329.3 -> 1008.4 MiB` | OK; повторное выделение ~1.0 GiB драйверного пула остаётся до завершения процесса |
| Переключение трей (`tray_model_actions`) Whisper → Qwen3 | `Unload VRAM 2473.6 -> 1006.2 MiB` | OK; сохранение `qwen_language`, `qwen_context`, `paths` подтверждено |
| Завершение (`quit_app`) | `2363.4 -> 1008.7 MiB` | Pipeline освобождён, ОС освобождает пул при выходе процесса |
| Отказ при отсутствии GPU (`C` / `ru_RU.UTF-8`) | — | CPU fallback отключён; `model_load_failed` пустой; локализованные сообщения верны |
| Offline-импорт Whisper (`unshare -r -n`) | verify `3.49s` + GPU infer OK | Работает полностью без сети; исходный каталог не тронут |
| `SIGTERM` во время загрузки модели | `rc=0`, `2.62s` | Сокет удалён, pipeline освобождён |
| `SIGTERM` во время активной записи PipeWire | `rc=0`, `0.16s` | `pw-record` остановлен чисто |
| IPC (`arc_voice.sock`), single-instance, `arc_voice_toggle.py` | — | Права сокета `0o600`, повторный экземпляр завершается с `rc=0`, toggle `rc=0` |
| PipeWire `sources()` и `pw-record` | — | Обнаружено 3 non-monitor `alsa_input` источника; `pw-record` корректно стартует и останавливается по timeout |
| `packaging/kde-setup.sh` (изолированный dry run) | — | Генерирует валидные `.desktop` с `env LD_LIBRARY_PATH=... PYTHONDONTWRITEBYTECODE=1` |

*Примечание:* во время теста обнаружен лимит ядра Linux для `AF_UNIX` `sun_path` (108 байт): если `XDG_RUNTIME_DIR` превышает ~92 байта, bind `arc_voice.sock` завершится ошибкой (на стандартных системах `/run/user/<uid>` путь всегда короткий).

### 3.4. Сборка и приёмочные тесты пакетов в контейнерах Podman
Все 3 pinned-образа прошли `run_one_image.sh` → `accept.sh` → `brt_build.py verify`:
- **Debian 13 Trixie (`debian@sha256:3cda3ca472ce45507a5109c6a3907093e24d9ae67d55954c9a07a45665dafba2`):** `accept-ok deb`, `image-ok debian-13`.
- **Debian 14 Forky (`debian@sha256:f3671d5a279b1ae356c7318ce6cdb84c600c2063d708ee97d3cce607bebfb85a`):** `accept-ok deb`, `image-ok debian-14`.
- **Fedora 45 (`docker.io/library/fedora@sha256:a7d72ba2745b100a3351087472e5ee7b2450af7cf331e7673007e3817612839c`):** `accept-ok rpm`, `image-ok fedora-45` (462 пустых каталога после erase).
- **Portable tar.gz:** собран на Debian forky build-хосте (`glibc` потолок `2.34` из `PySide6/QtCore.abi3.so`).

---

## 4. Итоговые артефакты и SHA-256

| Артефакт | Размер (байт) | SHA-256 | Записей / аудит запрещённых файлов |
| --- | ---: | --- | --- |
| `brt-arcvoice-3.0.0-linux-x86_64.tar.gz` | `204801844` | `cb1a8b8826bbb05d3a81c35b24b85dc1c79f67dc6a1b61e37eb98e147f51cd3c` | 5678 / 0 проблем\* |
| `brt-arcvoice_3.0.0_debian-13_amd64.deb` | `210659672` | `a087babeeaa5cfff6e64cfea014ae543e06092e76720ce3970928338081eea4d` | 5674 / 0 проблем\* |
| `brt-arcvoice_3.0.0_debian-14_amd64.deb` | `210659780` | `de224899f0a3f4a5ef637ee7086ca0f3a9c222de761cce8965250feba4897dfa` | 5674 / 0 проблем\* |
| `brt-arcvoice-3.0.0-1.fedora-45.x86_64.rpm` | `217067464` | `d273959b6acbabc06520789d5bbf33c3b67da1ff202576f028e0027d7d912281` | 5163 / 0 проблем\* |

\* Во всех 4 архивах отсутствует всё запрещённое (модели, кэши, `__pycache__`, `.pyc`, логи, аудио, токены, `config_v3.json`, `install_linux.sh`, `.venv`, `.git`, `.env`, `GEMINI.md`, `ARCVOICE_RELEASE_READINESS.md`). Присутствует 1 безвредный пустой файл (0 байт) `site-packages/.lock`, создаваемый `uv pip install --target`.

---

## 5. Матрица проверенных и непроверенных сценариев

| Сценарий | Статус |
| --- | --- |
| Закрепление Qwen HF SHA и сверка 17 файлов | Проверено |
| Реальная загрузка, отмена, докачка HTTP Range и SHA-256 верификация Qwen | Проверено |
| Все сценарии сбоев/восстановления менеджера моделей (24 unit/lifecycle теста) | Проверено |
| Cold/warm load, раздельные кэши, RU/EN/auto/context на Intel Arc B580 | Проверено |
| Переключение Qwen ↔ Whisper через UI и трей + динамика VRAM | Проверено |
| Отказ без GPU (`C` и `ru_RU.UTF-8`), без CPU fallback | Проверено |
| Локально импортированный Whisper полностью offline (`unshare -r -n`) | Проверено |
| `SIGTERM` при загрузке модели, записи PipeWire и загрузке с HF (mock) | Проверено |
| Single-instance, IPC `arc_voice.sock` (`0o600`), `arc_voice_toggle.py` | Проверено |
| Сборка, двойная установка, запуск без модели, удаление в Debian 13/14 и Fedora 45 | Проверено |
| Иконка и контекстное меню трея в **живой** сессии KDE Plasma 6 Wayland | **Не проверено** (требуется живой Plasma) |
| Физический `Ctrl+Alt+S` через живой `kglobalaccel` и автозапуск при входе | **Не проверено** (не трогали живую сессию Plasma) |
| Интерактивная диктовка с микрофона и автовставка `Ctrl+V`/`Ctrl+Shift+V` в окно приложения | **Не проверено** (требуется живой сеанс) |
| Реальный запуск на хосте без прав записи в `/dev/uinput` | **Не проверено** (проверено unit-тестом) |
| Загрузка VM `BRT-Debian14-QA` и проверка внутри VM | **Не проверено** (использованы pinned-контейнеры) |
| Свежий прогон GitHub Actions на `dev/release-readiness-v3` | **Не проверено** (ветка не отправлялась на GitHub) |

---

## 6. Аудит лицензий, происхождения и истории Git

### 6.1. История Git и бинарные ассеты
- Полная проверка всех коммитов (`git log --all -p`) на секреты/токены (`ghp_`, `gho_`, `github_pat_`, `hf_`, private keys, AWS keys, passwords, bearers), личные пути (`/home/fqu`, `C:\Users\`), email и локальные IP: **совпадений не найдено**.
- Проверены бинарные ресурсы (`icon.ico` — 7508 B, `icon_ready.png` — 478 B, `icon_rec.png` — 480 B): добавлены в первом коммите `09cba656f8`, текстовых/EXIF/путевых метаданных не содержат. **Происхождение иконок** (авторские или из стороннего набора) должно быть письменно подтверждено владельцем до публикации.

### 6.2. Сторонние библиотеки в распространяемых Linux-пакетах
| Компонент | Версия | Лицензия | Статус текстов в пакете |
| --- | --- | --- | --- |
| CPython (python-build-standalone) | `3.14.10` | `PSF-2.0` | Скопирован `licenses/cpython/LICENSE.txt` |
| PySide6 Essentials | `6.12.0` | `LGPL-3.0-only OR GPL-2.0-only OR GPL-3.0-only` | Динамическая линковка; wheel не содержит текстов, добавлены `licenses/qt-pyside6/{LGPL-3,GPL-3}.txt` |
| shiboken6 | `6.12.0` | `LGPL-3.0-only OR GPL-2.0-only OR GPL-3.0-only` | То же |
| OpenVINO | `2026.4.1` | `Apache-2.0` | `LICENSE` + `onednn_third-party-programs.txt`, `onetbb_third-party-programs.txt`, `runtime-third-party-programs.txt` |
| OpenVINO GenAI | `2026.4.1.0` | `Apache-2.0` | `LICENSE` + `third-party-programs.txt` |
| OpenVINO Tokenizers | `2026.4.1.0` | `Apache-2.0` | `LICENSE` + `third-party-programs.txt` |
| OpenVINO Telemetry | `2025.2.0` | `Apache-2.0` | `LICENSE` |
| NumPy | `2.5.4` | `BSD-3-Clause AND 0BSD AND MIT AND Zlib AND CC0-1.0` | Все лицензионные файлы из `dist-info/licenses/` |

*Примечание:* зависимости только для Windows (`cffi`, `keyboard`, `pillow`, `pycparser`, `pyperclip`, `pystray`, `scipy`, `six`, `sounddevice`) присутствуют в `uv.lock`, но в Linux-пакеты **не попадают**.

### 6.3. Лицензии моделей (отдельно от приложения)
Веса моделей **не включаются** в пакеты:
- `OpenVINO/whisper-large-v3-turbo-fp16-ov` (от `openai/whisper-large-v3-turbo`): **MIT**.
- `FqU/Qwen3-ASR-1.7B-OpenVINO-FP16-INT8` (от `Qwen/Qwen3-ASR-1.7B`): **Apache-2.0** (в репозитории модели присутствует `LICENSE`).
- `circulus/Qwen3-ASR-1.7B-int8-ov` (legacy read-only import): производная от `Qwen/Qwen3-ASR-1.7B` (**Apache-2.0**).

### 6.4. Обязательные файлы `LICENSE` / `NOTICE` перед публичным релизом
- `LICENSE` в корне репозитория (после выбора лицензии владельцем).
- `NOTICE` в корне репозитория (для OpenVINO/Apache-2.0 уведомлений, указания прав на `BRT™` и ссылки на Qt/PySide6 LGPL-3.0).
- `THIRD-PARTY.txt` и `licenses/` — **уже генерируются** в `usr/share/doc/brt-arcvoice/` (для финального пакета также проверить включение текстов лицензий системных/колесных OpenSSL, ICU, libstdc++ при необходимости; в Qt bundled присутствует `libicudata.so.73`/`libicuuc.so.73`).

### 6.5. Варианты лицензии приложения (решение НЕ принято, остаётся за владельцем)
| Вариант | Совместимость с PySide6/Qt (LGPL-3.0) и OpenVINO (Apache-2.0) | Плюсы | Компромиссы |
| --- | --- | --- | --- |
| **Apache-2.0** | Полностью совместима (Qt динамически под LGPL-3.0) | Явный патентный грант, единая лицензия с Qwen3-ASR и OpenVINO | Требует сохранения `NOTICE` и не запрещает закрытые форки |
| **MIT** | Полностью совместима (Qt динамически под LGPL-3.0) | Максимально простая и популярная | Нет явного патентного гранта |
| **GPL-3.0-or-later** | Полностью совместима | Гарантирует открытость всех производных работ | Ограничивает коммерческое/закрытое повторное использование |
| **Proprietary / Source-available** | Совместима **только** при строгом соблюдении LGPL-3.0 для Qt/PySide6 (динамическая линковка, возможность замены библиотек, тексты LGPL-3/GPL-3, отсутствие запрета reverse engineering для отладки модификаций Qt) | Полный контроль над правами | Более высокая юридическая нагрузка на дистрибуцию |

---

## 7. Технический план экспериментального порта Windows 11 x86_64 (отдельная фаза после Linux 3.0.0)

Исторические Windows-скрипты (`arc_voice.pyw`, `arc_voice_v2.pyw`, `voice_typing.py`, `experiments/`) **не являются ArcVoice V3** и не должны выпускаться как 3.0.0. План отдельной фазы:
1. **Переиспользование общего слоя управления моделями:** использовать уже защищённый `model_store.py` + `snapshots.json` (заменив `fcntl.flock` на абстракцию с `msvcrt.locking` / Win32 mutex и адаптировав пути к `%LOCALAPPDATA%\ArcVoice\models`, `%APPDATA%\ArcVoice`, `%LOCALAPPDATA%\ArcVoice\cache`).
2. **OpenVINO GPU inference:** единый `openvino_genai.ASRPipeline` строго на `GPU` (без CPU fallback), раздельные кэши для `qwen3` и `whisper`, проверка доступности Intel Arc GPU и корректная диагностика при отсутствии драйвера Intel GPU для Windows.
3. **PySide6-интерфейс:** перенос `arc_voice_linux.py` → кроссплатформенное ядро UI + `model_dialog.py` (отказ от исторического Tkinter + `pystray` в пользу `QSystemTrayIcon` и Qt 6 на Windows).
4. **Аудио, системный трей, глобальный хоткей и clipboard:**
   - Захват аудио: `sounddevice` (WASAPI, 16 kHz mono float32) с явным выбором устройства вместо `pw-record`.
   - Системный трей: `QSystemTrayIcon`.
   - Глобальный хоткей: Win32 `RegisterHotKey` / `QAbstractNativeEventFilter` (без перехвата хуком `keyboard`, не требующий прав администратора).
   - Clipboard и вставка: `QClipboard` + Win32 `SendInput` (`Ctrl+V` / `Ctrl+Shift+V` / `copy_only`).
5. **Отказ от жёстко заданных путей `C:\Intel\whisper`:** все модели, кэш, логи и конфиг хранить в стандартных пользовательских каталогах Windows (`LOCALAPPDATA`/`APPDATA`), с read-only импортом любых локальных папок через **Open folder**.
6. **Отдельная упаковка и верификация на реальной Windows VM:** отдельный сборочный job в `BRT-Build` (`windows: true`), проверка чистой установки, загрузки/докачки HF, GPU inference на реальной Windows 11 VM с пробросом GPU (текущая локальная VM `win11` выключена и не имеет guest agent/SSH). Реализация Windows **не должна** задерживать выпуск Linux 3.0.0.

---

## 8. Оставшиеся блокеры релиза и решения владельца

### Технические блокеры / оставшиеся проверки
1. Ручная приёмка в живой сессии KDE Plasma 6 Wayland: отображение трея, физический `Ctrl+Alt+S`, автозапуск, запись с реального микрофона и вставка `Ctrl+V` / `Ctrl+Shift+V`, а также сценарий без прав записи в `/dev/uinput`.
2. Обновление (или решение оставить как известное ограничение) `root-keeper/BRT-Build`:
   - добавление `type: dir` для устранения 462 пустых каталогов при удалении RPM;
   - разделение read-only build workflow от `publish` workflow, чтобы вызовы в `.github/workflows/brt-build.yml` не требовали `permissions: contents: write` при `publish: false`;
   - добавление `PYTHONDONTWRITEBYTECODE=1` в `brt_build.py verify`.
3. Прогон GitHub Actions CI после отправки ветки/PR (после одобрения владельца).

### Решения, требующие явного согласования владельца
1. **Выбор лицензии приложения** (варианты приведены в разделе 6.5) и создание `LICENSE` + `NOTICE`.
2. **Подтверждение происхождения иконок** (`icon.ico`, `icon_ready.png`, `icon_rec.png`).
3. **Запрос на merge / push / открытие PR** из `dev/release-readiness-v3` и обновление PR #1 / draft release `v3.0.0` с новыми артефактами и хешами.
4. **Публикация релиза `v3.0.0`** и решение о переводе репозитория в public (с учётом того, что на тарифе GitHub Free для приватного репозитория организации ruleset не применяется).
5. **Оценка `openid`/`openvino-telemetry`:** `openvino-telemetry==2025.2.0` является транзитивной зависимостью `openvino` (решить, нужно ли явно отключать телеметрию или документировать её в `README.md`).
6. **Настройка RPM/DEB подписи (GPG):** текущие SHA-256 защищают только от случайного повреждения, но не являются криптографической подписью пакета.
