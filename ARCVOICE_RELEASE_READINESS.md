# BRT™ ArcVoice 3.0.0 — Отчёт о готовности к публичному релизу

Дата обновления: **26.12.2026**
Рабочая ветка: `dev/release-readiness-v3` (локальная, создана от `origin/build/packaging-v3`; push, merge, публикация релиза и изменение видимости **не выполнялись**).

---

## 1. Commit SHA и состояние Git

| Ветка / коммит | SHA-256 object ID | Примечание |
| --- | --- | --- |
| `origin/main` | `8748fddbc3943f58f39f308ba06eb59859c3c428202b33810af672bb9225fef9` | Не изменялась |
| `origin/build/packaging-v3` (PR #1) | `3ce1ea936b1a028e394e9cbf773fd37a49947c8ad7a641911e5dd86d659e52ef` | Опережает `main` на 2 коммита, отстаёт на 0 |
| `dev/release-readiness-v3` (код/HF/упаковка) | `2721de12518a8c8d6d9f39c0ba3986cea4e90e96349673c8b06bf928303f9262` | Укрепление менеджера моделей, pin Qwen HF, CI pin |
| `dev/release-readiness-v3` (отчёт v1) | `5767f947502e58a48c6cf47fdcbb93d2df2b7f2fad4aab15dbee7f6478c4f99d` | Первичная версия `ARCVOICE_RELEASE_READINESS.md` |
| `dev/release-readiness-v3` (финальный `HEAD`) | См. `git rev-parse HEAD` | Лицензия `GPL-3.0-or-later`, `LICENSE`, `NOTICE`, `LICENSE_AUDIT.md`, удаление `_dbm.so`, платформенная политика, пересобранные артефакты |

- Формат Git-объектов репозитория: **SHA-256** (64-значные hex SHA).
- Ветки `main` и `build/packaging-v3`, PR #1 и draft release `v3.0.0` не изменялись.
- Пользовательские каталоги `~/.config/arcvoice`, `~/.local/share/arcvoice`, `~/.cache/arcvoice` и `/home/fqu/AI-Models` не модифицировались.

---

## 2. Лицензирование (`GPL-3.0-or-later`) и платформа

- **Лицензия проекта:** владелец утвердил **GNU General Public License v3.0 or later (`GPL-3.0-or-later`)** (см. [LICENSE](LICENSE), [NOTICE](NOTICE), [LICENSE_AUDIT.md](LICENSE_AUDIT.md)).
- **Комбинированные бинарные пакеты Linux (DEB, RPM, portable `.tar.gz`):** в связи с включением PySide6/shiboken6/Qt 6.12.0 (`LGPL-3.0-only OR GPL-2.0-only OR GPL-3.0-only`, с отдельными модулями Qt под `GPL-3.0-only`) комбинированные пакеты распространяются под **GNU GPL v3.0 (`GPL-3.0`)**. Исходный код ArcVoice остаётся `GPL-3.0-or-later`.
- **Важная находка аудита:** из CPython 3.14.10 (`python-build-standalone`) удалён неиспользуемый модуль `lib-dynload/_dbm.cpython-314-x86_64-linux-gnu.so`, статически содержавший **Oracle Berkeley DB 6.0.19 (`AGPL-3.0-only`)**. Также удалён пустой `site-packages/.lock`, создаваемый `uv pip install --target`.
- **Метаданные и SPDX:** добавлены `LICENSE` (официальный текст GPLv3, 35 149 байт), `NOTICE`, `LICENSE_AUDIT.md`, `license = "GPL-3.0-or-later"` и `license-files = ["LICENSE", "NOTICE"]` в `pyproject.toml`, `license: GPL-3.0-or-later` в `brt-build.yml` (проверено в заголовке RPM `LICENSE=GPL-3.0-or-later`), `SPDX-License-Identifier: GPL-3.0-or-later` в собственных исходниках, `CORRESPONDING-SOURCE.txt` и `licenses/numpy-2.5.4/LGPL-2.1.txt` (для `libquadmath`).
- **Модели ASR:** не включены в пакеты и **не перелицензируются** под GPL (`Whisper`: MIT; `Qwen3-ASR`: Apache-2.0).

---

## 3. Политика поддержки платформ

- **Linux — единственная официально поддерживаемая платформа BRT™ ArcVoice.**
- **Windows не входит в дорожную карту проекта.** Поддержка Windows, исправление специфичных для неё ошибок, функциональный паритет с Linux, регулярное обновление Windows-сборок и выпуск Windows V3 **не планируются**.
- Исторические Windows-файлы (`arc_voice.pyw`, `arc_voice_v2.pyw`, `voice_typing.py`, `start_hidden.vbs`, `start_voice_typing.bat`, `stop_voice_typing.bat`, `experiments/`) сохранены в репозитории без изменения логики и обозначены как:
  **Experimental / Unsupported — provided as is.**
- Разработка нового Windows-порта, его упаковка и тестирование не выполняются.

---

## 4. Найденные проблемы и внесённые исправления (техническая сводка)

- **Hugging Face (`snapshots.json`):** `qwen3.revision` зафиксирован на `a99850c0b1778aa3bc8172d389f17ad4a22a9fef` (снимок `fp16-int8-bb0740b326c4a687`), все 17 runtime-файлов повторно сверены с API-деревом, LFS OID и `SHA256SUMS`.
- **Менеджер моделей (`model_store.py`, `model_dialog.py`, `arc_voice_linux.py`):** восстановление повреждённых установленных моделей на месте (`repair_mode`, сохранение пользовательских файлов), отсутствие ложной пометки «повреждена» при сбое GPU, строгая проверка HTTP 200/206/416 и `Content-Range`, обработка обрывов/тайм-аутов/`ENOSPC`, автосброс oversized/битых partial, внутрипроцессная и межпроцессная блокировка (`fcntl.flock`), защита от симлинков и traversal (`O_DIRECTORY | O_NOFOLLOW` + `dir_fd`), безопасный `.arcvoice`, `release_pipeline()` до удаления активной модели, `remove_partial()`, быстрая отмена сокета `cancel_transfer()` и закрытие диалога при `quit_app()`.
- **CI и упаковка:** `BRT-Build` закреплён на commit SHA `cbf4efdd97b1e7118942059c5dd51e171f920c1182796f21ecec9c47bf3d50e0` (`publish: false`, `contents: read` на `portable`); исправлен `Exec=` для toggle в `packaging/kde-setup.sh`; усилен `packaging/build_stage.py` (`audit()`, удаление `_dbm.so` и `.lock`, `LICENSE`/`NOTICE`/`THIRD-PARTY.txt`/`CORRESPONDING-SOURCE.txt`/`licenses/`).

---

## 5. Результаты тестов и сборок

- **Автоматические тесты (`unittest discover`):** **24/24 OK** (`0.431s` внутри `build_linux.sh`, 5 исходных + 16 новых `test_model_store.py` + 3 `test_lifecycle.py`).
- **`uv export --locked`:** OK (`uv.lock` не изменился после добавления метаданных лицензии в `pyproject.toml`).
- **Реальная загрузка Qwen3 с HF (изолированный каталог):** отмена за `3.77s` (`1,057,354` B в `.partial`), докачка HTTP Range за `90.20s` (`25.2–31.4 MiB/s`), проверка 17 файлов за `5.22s`.
- **Intel Arc B580 (GPU-only `ASRPipeline`, без изменения архитектуры):**
  - Qwen3: cold `15.21s` / warm `0.88s` (27 файлов в кэше `qwen3`), RU/EN/auto/context OK (`0.364–1.141s`, RTF `0.074–0.313`).
  - Whisper (read-only `/home/fqu/AI-Models/speech/whisper-large-v3-turbo-fp16-ov`): cold `9.41s` / warm `0.83s` (20 файлов в кэше `whisper`), RU/EN/auto OK (`0.115–0.391s`, RTF `0.021–0.107`).
  - Offline Whisper (`unshare -r -n`): verify `3.49s` + GPU-инференс OK.
  - UI/tray переключение + VRAM (`2329.3 -> 1008.4 MiB`, `2473.6 -> 1006.2 MiB`, quit `2363.4 -> 1008.7 MiB`).
  - Отказ без GPU (`C` / `ru_RU.UTF-8`), `SIGTERM` при загрузке (`rc=0`, `2.62s`) и записи (`rc=0`, `0.16s`), IPC (`0o600`), single-instance, `arc_voice_toggle.py`, PipeWire `sources()` (3 источника), `kde-setup.sh` dry run.
- **Контейнерная приёмка (`run_one_image.sh` + `accept.sh` + `brt_build.py verify`):**
  - `debian-13`: `accept-ok deb`, `image-ok debian-13`.
  - `debian-14`: `accept-ok deb`, `image-ok debian-14`.
  - `fedora-45`: `accept-ok rpm`, `image-ok fedora-45` (462 пустых каталога после erase из-за BRT-Build v1 / `nFPM 2.49.2`).

---

## 6. Финальные артефакты и SHA-256

| Артефакт | Размер (байт) | SHA-256 | Аудит (записи / forbidden / missing) |
| --- | ---: | --- | --- |
| `brt-arcvoice-3.0.0-linux-x86_64.tar.gz` | `203933508` | `ae6bb570a6e21c0c0c71817b54964874efa4db452fccda5895be10545258bfce` | `5684 / 0 / 0` |
| `brt-arcvoice_3.0.0_debian-13_amd64.deb` | `209756944` | `3243a055d6dfae229e311b8965ec6805e18dd929d90f0b6b6cd10c2264c106ea` | `5676 / 0 / 0` |
| `brt-arcvoice_3.0.0_debian-14_amd64.deb` | `209756958` | `0b42d2674b7d70e8229bcd15ebf39daf4f60e2ea869dc1d5819246dd367d0381` | `5676 / 0 / 0` |
| `brt-arcvoice-3.0.0-1.fedora-45.x86_64.rpm` | `216182154` | `a95dde5f8afaa9c2fca8b6404cbc1d6386e1eedfb814d391f4d4368131d6d58f` | `5165 / 0 / 0` |

- RPM заголовок: `brt-arcvoice 3.0.0 LICENSE=GPL-3.0-or-later`.
- Проверено отсутствие моделей, кэшей, `__pycache__`, `.pyc`, логов, аудио, токенов, `config_v3.json`, `install_linux.sh`, `.venv`, `.git`, `.env`, `GEMINI.md`, `ARCVOICE_RELEASE_READINESS.md`, `_dbm*.so` и `site-packages/.lock`.
- Проверено наличие `LICENSE`, `NOTICE`, `THIRD-PARTY.txt`, `CORRESPONDING-SOURCE.txt` (в `usr/share/doc/brt-arcvoice/` и в корне portable-архива), а также `licenses/cpython/LICENSE.txt`, `licenses/qt-pyside6/{GPL-3,LGPL-3}.txt`, `licenses/numpy-2.5.4/LGPL-2.1.txt` и `licenses/openvino-2026.4.1/licenses/LICENSE`.

---

## 7. Непроверенные live-сценарии

- Отображение иконки и контекстного меню трея в живой сессии KDE Plasma 6 Wayland.
- Физический `Ctrl+Alt+S` через живой `kglobalaccel` и автозапуск при входе в систему.
- Интерактивная диктовка с микрофона со вставкой `Ctrl+V` / `Ctrl+Shift+V` в живое приложение.
- Реальный запуск на хосте без прав записи в `/dev/uinput` (проверено unit-тестом).
- Загрузка VM `BRT-Debian14-QA` (использованы pinned-контейнеры).
- Свежий прогон GitHub Actions на `dev/release-readiness-v3` (ветка не отправлялась на GitHub).

---

## 8. Оставшиеся блокеры и решения владельца

1. **Подтверждение происхождения иконок** (`icon.ico`, `icon_ready.png`, `icon_rec.png`): метаданных нет, происхождение не зафиксировано в коммите `09cba656f8` (см. [LICENSE_AUDIT.md](LICENSE_AUDIT.md)).
2. **Corresponding Source при публичной раздаче бинарных пакетов (GPLv3 §6(d) / §6(b)):** перед публикацией на GitHub Releases рекомендуется приложить/зеркалировать точные исходные архивы скомпилированных сторонних компонентов (Qt/PySide6 6.12.0, OpenVINO 2026.4.1, NumPy 2.5.4 + OpenBLAS/GCC libs, CPython 3.14.10) на том же сервере загрузок либо опубликовать письменное предложение (3 года) по GPLv3 §6(b).
3. **Живая приёмка KDE Plasma 6 Wayland** (раздел 7).
4. **Upstream `root-keeper/BRT-Build`:** поддержка `type: dir` (462 пустых каталога при удалении RPM), read-only reusable workflow без требования `contents: write` при `publish: false`, и `PYTHONDONTWRITEBYTECODE=1` в `brt_build.py verify`.
5. **Оценка `openvino-telemetry==2025.2.0`** (транзитивная зависимость `openvino`) и решение по GPG-подписи пакетов.
6. **Разрешение на push, PR, обновление draft release `v3.0.0`, публикацию и/или изменение видимости репозитория.**
