# BRT™ ArcVoice

> **Язык / Language:** [English (README.md)](README.md) | **Русский**

**Локальный голосовой ввод для Linux Wayland — написан на Rust + GTK4 / Relm4 (`libadwaita`).**

BRT™ ArcVoice полностью работает локально на видеокартах **Intel Arc / Xe (OpenVINO)** и любых процессорах **x86-64 (Telegram TinyASR)**. Нажмите глобальную горячую клавишу (например, `Ctrl+Alt+S`), чтобы надиктовать текст напрямую в любое активное окно Wayland (`Ctrl+V`, `Ctrl+Shift+V` для терминалов или режим `Только копировать`) с автоматическим сохранением и восстановлением буфера обмена.

---

## Политика поддержки платформ

**Linux (Wayland) — единственная официально поддерживаемая платформа для BRT™ ArcVoice.**

- **Поддерживаемые дистрибутивы:** Ubuntu 24.04 LTS+, Debian 13 (Trixie), Debian 14 (Forky), Fedora 42+ и Arch Linux.
- **Композиторы Wayland:** KDE Plasma 6, Hyprland, Sway (полноценный плавающий HUD на базе `gtk4-layer-shell`), а также GNOME Wayland (fallback через системный трей и звуковые сигналы).
- **Железо:** видеокарты Intel Arc / Xe через OpenVINO + любой процессор x86-64 через Telegram TinyASR. NVIDIA CUDA и AMD ROCm не поддерживаются.
- **Архивный код:** Windows навсегда снят с поддержки и не входит в планы разработки. Исторические скрипты для Windows сохранены без изменений в `legacy/` (**Experimental / Unsupported — предоставляется «как есть»**), а архивная реализация v3.0.0 на Python/Qt находится в `legacy/v3/`.

---

## Что нового в 4.0.0

ArcVoice 4.0.0 — это полная переработка приложения с Python/PySide6 на нативный **Rust + GTK4 / Relm4 (`libadwaita`)**:

- **Пакеты меньше примерно в 55 раз:** нативные `.deb` и `.rpm` уменьшились с `~210 МиБ` (v3.0.0) до **`3.6–3.9 МиБ`** за счёт отказа от CPython/Qt и выноса рантайма OpenVINO в загрузку по требованию с проверкой SHA-256.
- **Распознавание на CPU и нативный потоковый режим из коробки:** встроенный pure-Rust движок **Telegram TinyASR** (38 независимых языковых пакетов на 75 языков, автоопределение языка `tinylid`, живая диктовка в реальном времени).
- **Новые GPU-модели и 100 языков:** добавлены **GigaAM-v3 E2E** (высокоточный русский язык с пунктуацией и регистром) и **Whisper Large-v3** наряду с **Whisper Large-v3 Turbo**, плюс выпадающий список на **100 языков с живым поиском** (оригинальная письменность, русский, английский и ISO-коды).
- **Изолированный GPU-процесс (`--gpu-worker`) со 100% освобождением VRAM:** GPU-инференс работает в отдельном дочернем процессе, благодаря чему при простое (`Standby`), смене модели или переключении на CPU видеопамять гарантированно освобождается до **`0.0 МиБ`**.
- **Плавающий HUD и интеграция с Wayland:** неперехватывающий фокус HUD (`gtk4-layer-shell`, 9 позиций на экране) с живым превью текста, `xdg-desktop-portal` GlobalShortcuts, транскрибация аудио- и видеофайлов через `ffmpeg`, обрезка тишины и настраиваемый автостоп по паузе на базе Silero VAD, история последних расшифровок и экспериментальный словарь замен.
- **Удалено в 4.0.0:** `Qwen3-ASR` (`1.7B` / `0.6B`), рантайм Python и интерфейс Qt/PySide6 (сохранены в `legacy/v3/`).

---

## Поддерживаемые модели распознавания (ASR)

Веса нейросетей не включаются в репозиторий и установочные пакеты. Модели скачиваются прямо из раздела **Модели** с поддержкой докачки (HTTP Range), проверкой SHA-256, восстановлением повреждённых файлов и выбором собственной папки хранения (либо импортируются офлайн из локального каталога).

| Модель | Устройство | Пакетный | Реальное время | Языки | Размер | Лицензия | Источник |
| --- | --- | :---: | :---: | --- | ---: | --- | --- |
| **Whisper Large-v3 Turbo (FP16)** *(Рекомендуется)* | Intel Arc GPU | Да | Экспериментально (вкл. в настройках) | 100 (99 + кантонский `yue`) + Авто | `1.52 ГиБ` | `MIT` | [OpenVINO/whisper-large-v3-turbo-fp16-ov](https://huggingface.co/OpenVINO/whisper-large-v3-turbo-fp16-ov) |
| **Whisper Large-v3 (FP16)** *(Макс. точность)* | Intel Arc GPU | Да | Запланировано (v4.1) | 100 + Авто | `~3.0 ГиБ` | `Apache-2.0` | [OpenVINO/whisper-large-v3-fp16-ov](https://huggingface.co/OpenVINO/whisper-large-v3-fp16-ov) |
| **GigaAM-v3 E2E (`e2e_rnnt`, FP16)** | Intel Arc GPU | Да *(Рекомендуется)* | Экспериментально (вкл. в настройках) | Русский (`ru`) | `428 МиБ` | `MIT` | [FqU/GigaAM-v3-E2E-RNNT-OpenVINO-FP16](https://huggingface.co/FqU/GigaAM-v3-E2E-RNNT-OpenVINO-FP16) (из [ai-sage/GigaAM-v3](https://huggingface.co/ai-sage/GigaAM-v3/tree/e2e_rnnt)) |
| **Telegram TinyASR** | CPU x86-64 (SIMD) | Да | **Нативный (по умолчанию)** | 38 пакетов / 75 языков + авто `tinylid` | `~30–38 МиБ` / пакет | `Apache-2.0` (VAD: `MIT`) | [TelegramMessenger/TinyASR](https://huggingface.co/TelegramMessenger/TinyASR) |

### Контрольные замеры производительности
Измерено на **Debian 14 x86-64**, **Intel Core i5-10400F (AVX2)**, **Intel Arc B580 (12 ГБ VRAM)**, **OpenVINO GenAI 2026.5.1.0** на фрагментах речи длиной 11.29 с (RU) и 11.00 с (EN):

| Модель | Тёплая загрузка | Время RU (RTF) | Время EN (RTF) | Примечание |
| --- | ---: | ---: | ---: | --- |
| **GigaAM-v3 E2E FP16** (Arc B580) | `0.34 с` | `0.079 с` (`0.007` — 143× RT) | — | Только русский, пунктуация и регистр |
| **Whisper Large-v3 Turbo FP16** (Arc B580) | `0.59 с` | `0.244 с` (`0.022` — 46× RT) | `0.155 с` (`0.014` — 71× RT) | Лучший универсальный GPU-движок |
| **TinyASR `en-ru-uk`** (CPU AVX2) | `0.25 с` | `0.40 с` (`0.036`) | `0.27 с` (`0.025`) | Нативный поток; `~75–130 МиБ` ОЗУ |

---

## Основные возможности

- **Режим реального времени и пакетный режим:**
  - **Реальное время (Real-Time):** показывает промежуточный текст в плавающем HUD и вставляет зафиксированные фразы по ходу речи; буфер обмена сохраняется в начале сессии и восстанавливается после завершения.
  - **Пакетный режим (Batch):** записывает речь до повторного нажатия горячей клавиши (или до автостопа по паузе Silero VAD), обрезает тишину, расшифровывает целиком и вставляет готовый текст.
- **Умное управление видеопамятью (VRAM):**
  - Изолированный процесс `--gpu-worker` возвращает **100% VRAM (`0.0 МиБ`)** при выгрузке.
  - Автовыгрузка при простое в пакетном режиме (`Standby`, настраиваемый таймаут) с мгновенным параллельным прогревом модели сразу при старте записи или выборе файла.
  - Задержка `1.5 с` при переключении моделей в списке (защита от лишних загрузок при прокликивании) и `12 с` отсрочка выгрузки GPU при переключении на `TinyASR`.
  - Опция **«Держать TinyASR в ОЗУ»** в Настройках (`~75–130 МиБ` ОЗУ) для мгновенного перехвата диктовки на CPU при сбое GPU.
- **Удобный выбор из 100 языков с поиском:**
  - Языки отображаются на своих родных письменностях (например, `العربية`, `日本語`, `Русский`, `Deutsch`), при этом поиск работает одновременно по русскому названию, английскому названию, оригиналу, ISO-коду и популярным синонимам.
  - Список автоматически подстраивается под активную модель (только русский для GigaAM-v3, языки установленного пакета + авто для TinyASR, все 100 языков + авто для Whisper).
- **Глубокая интеграция с Wayland:**
  - Неперехватывающий фокус плавающий HUD (`gtk4-layer-shell`) с **9 позициями на экране** и индикатором уровня микрофона.
  - Значок в системном трее (`ksni`) с быстрым переключением моделей и режима вставки; при сворачивании в трей скрытое окно не тратит ресурсы на перерисовку.
  - Глобальные горячие клавиши через `xdg-desktop-portal` (`GlobalShortcuts`), кнопка настройки для KDE Plasma 6 и быстрая CLI-команда `arc-voice --toggle` / `arc-voice-toggle`.
- **Silero VAD и расшифровка аудио-/видеофайлов:**
  - Настраиваемый автостоп по паузе в пакетном режиме в секундах (`1.0–30.0 с`, шаг `0.5 с`, по умолчанию `6.0 с`, рекомендуется `5–7 с`).
  - Перетаскивание (Drag-and-Drop) или выбор файлов (`.wav`, `.mp3`, `.ogg`, `.opus`, `.flac`, `.m4a`, `.mp4`, `.mkv`, `.webm` и др.) с локальным декодированием через системный `ffmpeg`.
- **История и словарь замен *(Экспериментально)*:**
  - Хранит в ОЗУ последние 20 расшифровок с копированием в один клик (на диск не записывается).
  - Встроенный графический **Словарь замен** (точные совпадения и регулярные выражения с живым предпросмотром). Функция отмечена как **экспериментальная** на период длительного тестирования на реальной диктовке.
- **Двуязычный интерфейс:** полная поддержка русского и английского языков (переключается в Настройках).

---

## Установка из пакетов (v4.0.0)

Скачайте пакет со страницы [GitHub Releases](https://github.com/root-keeper/BRT-ArcVoice/releases) и проверьте контрольную сумму командой `sha256sum -c SHA256SUMS.txt`:

| Система | Пакет | Размер | Установка / запуск |
| --- | --- | ---: | --- |
| **Ubuntu 24.04 LTS+** | `brt-arcvoice_4.0.0_ubuntu24.04_amd64.deb` | `3.6 МиБ` | `sudo apt install ./brt-arcvoice_4.0.0_ubuntu24.04_amd64.deb` |
| **Debian 13 (Trixie) / 14 (Forky)** | `brt-arcvoice_4.0.0_debian13_amd64.deb` | `3.6 МиБ` | `sudo apt install ./brt-arcvoice_4.0.0_debian13_amd64.deb` |
| **Fedora 42+** | `brt-arcvoice-4.0.0-1.fc42.x86_64.rpm` | `3.9 МиБ` | `sudo dnf install ./brt-arcvoice-4.0.0-1.fc42.x86_64.rpm` |
| **Arch Linux (AUR)** | `PKGBUILD` | `2.1 КиБ` | `makepkg -si` |
| **Универсальный Linux (Portable)** | `BRT-ArcVoice-4.0.0-x86_64.AppImage` | `27 МиБ` | `chmod +x BRT-ArcVoice-4.0.0-x86_64.AppImage && ./BRT-ArcVoice-4.0.0-x86_64.AppImage` |
| **Портативный архив (Fallback)** | `brt-arcvoice-4.0.0-linux-x86_64.tar.gz` | `5.1 МиБ` | Распаковать и запустить `./arc-voice` |

> **Примечание для Ubuntu 24.04:** в репозиториях Ubuntu Noble нет пакета `libgtk4-layer-shell0`, поэтому `.deb` для Ubuntu 24.04 включает приватную ~60 КиБ библиотеку `libgtk4-layer-shell.so.0` (`v1.0.4`, MIT) в `/usr/lib/brt-arcvoice/`. Пользователи Kubuntu, Hyprland и Sway на 24.04 получают полноценный HUD без сторонних PPA.

### Рантайм OpenVINO GPU по требованию
Пакеты приложения намеренно не содержат `.so`-библиотек OpenVINO (~140+ МиБ).
- **CPU (`TinyASR`)** работает сразу без OpenVINO.
- **GPU-модели (`Whisper`, `GigaAM-v3`):** откройте вкладку **Модели** внутри приложения и нажмите **Скачать** для OpenVINO GenAI `2026.5.1.0` (с проверкой SHA-256), **либо** скачайте урезанный архив `openvino-genai-2026.5.1.0-linux-x86_64-trimmed.tar.zst` (`34 МиБ`) / `.tar.gz` (`46 МиБ`) со страницы релиза, распакуйте его и укажите папку в **Модели → Открыть папку** (или через переменную `ARCVOICE_RUNTIME_DIR`).

### Системные требования на хосте
- **Аудио и буфер обмена:** PipeWire (`pw-record`, `pw-play`), `pactl` (`pulseaudio-utils`), `wl-clipboard` (`wl-copy`, `wl-paste`) и опционально `ffmpeg` (для расшифровки файлов).
- **Ускорение Intel Arc GPU (опционально):** вычислительный рантайм Intel (`intel-opencl-icd` в Debian/Ubuntu, `intel-compute-runtime` в Fedora/Arch) и доступ к `/dev/dri/renderD*` (группы `render` / `video`).
- **Автовставка (`/dev/uinput`):** отправка `Ctrl+V` / `Ctrl+Shift+V` требует прав на запись в `/dev/uinput`. Без них ArcVoice автоматически переходит в режим **Только копировать**. Пример правила udev:
  ```sh
  echo 'KERNEL=="uinput", MODE="0660", GROUP="input", OPTIONS+="static_node=uinput"' \
    | sudo tee /etc/udev/rules.d/99-arcvoice-uinput.rules
  sudo usermod -aG input "$USER"
  sudo udevadm control --reload-rules && sudo udevadm trigger /dev/uinput
  ```
  *(После добавления пользователя в группу `input` перезайдите в сессию.)*

### Настройка глобальных горячих клавиш
- **Wayland Portal (`xdg-desktop-portal`):** ArcVoice запрашивает привязку GlobalShortcuts автоматически, если композитор поддерживает портал.
- **KDE Plasma 6:** воспользуйтесь кнопкой настройки в **Настройках**, либо назначьте `Ctrl+Alt+S` в *Параметры системы → Клавиатура → Комбинации клавиш* на команду `arc-voice-toggle` (или `arc-voice --toggle`).
- **Hyprland:** `bind = CTRL ALT, S, exec, arc-voice-toggle`
- **Sway:** `bindsym Control+Mod1+s exec arc-voice-toggle`
- **GNOME Wayland:** *Настройки → Клавиатура → Пользовательские комбинации* → команда `arc-voice-toggle` (или `arc-voice --toggle`).

---

## Командная строка (CLI)

`arc-voice` обрабатывает IPC- и CLI-команды мгновенно до инициализации GTK4:

```sh
arc-voice                         # Запуск GUI (или показ уже открытого окна)
arc-voice --minimized             # Запуск свёрнутым в трей
arc-voice --toggle                # Старт/стоп записи (аналог `arc-voice-toggle`)
arc-voice --start | --stop | --cancel | --show | --status | --quit
arc-voice --list-mics             # Список микрофонов PipeWire
arc-voice --search-tinyasr ru     # Поиск языковых пакетов TinyASR на Hugging Face
arc-voice --transcribe whisper-turbo audio.wav --lang auto
arc-voice --transcribe tinyasr:en-ru-uk audio.mp3 --live
arc-voice --transcribe gigaam-v3 speech.ogg --lang ru
arc-voice --help
```

---

## Приватность и расположение файлов (XDG)

Всё распознавание речи выполняется **полностью локально**. Сетевые запросы отправляются только тогда, когда вы сами ищете или скачиваете модели / рантайм с Hugging Face или архива Intel. Аудио буферизуется в ОЗУ; история расшифровок хранится только в оперативной памяти и очищается при выходе. Учитывайте, что при автовставке текст проходит через буфер обмена Wayland, где его могут сохранять сторонние менеджеры буфера обмена.

| Путь по умолчанию | Назначение |
| --- | --- |
| `~/.config/arcvoice/config_v4.json` | Настройки, выбранные модель/язык, микрофон, режим вставки, позиция HUD, правила словаря, путь к моделям |
| `~/.local/share/arcvoice/models/` | Скачанные модели (путь можно изменить в **Модели → Папка хранения**) |
| `~/.local/share/arcvoice/runtime/` | Рантайм OpenVINO GenAI C/C++ (переопределяется через `ARCVOICE_RUNTIME_DIR`) |
| `~/.cache/arcvoice/` | Кэши компиляции OpenVINO GPU и ротируемый лог `arcvoice.log` |
| `$XDG_RUNTIME_DIR/arc_voice.sock` | Локальный сокет управления для одного пользователя |

---

## Сборка из исходников и упаковка

### Зависимости для сборки
- Rust `>= 1.93` (`edition = "2024"`)
- `GTK 4.14+`, `libadwaita 1.5+`, `pkg-config` и заголовочные файлы `gtk4-layer-shell` (опционально с флагом `--no-default-features` для сборки без HUD)

```sh
git clone https://github.com/root-keeper/BRT-ArcVoice.git
cd BRT-ArcVoice
cargo build --release
cargo test
```

Аппаратные регрессионные тесты (требуют Intel Arc GPU, локальные модели и сессию Wayland):

```sh
cargo test --release --test hw_regression -- --ignored --test-threads=1 --nocapture
```

### Воспроизводимая кросс-дистрибутивная сборка (Podman)
Последовательная сборка `.deb` (Ubuntu 24.04 и Debian 13/14), `.rpm` (Fedora 42), `AppImage`, `.tar.gz`, `PKGBUILD`, урезанного OpenVINO и `SHA256SUMS.txt` с ограничением ОЗУ до `4.5 ГиБ` на контейнер:

```sh
bash packaging/build_all.sh
python3 packaging/audit_packages.py /home/fqu/.cache/arcvoice-v4-spike/dist-v4
```

---

## Документация (на английском)

- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) — архитектура Rust + GTK4/Relm4, трейты `AsrBackend`, изолированный `--gpu-worker`, HUD и загрузка рантайма
- [docs/MODEL_SOURCE.md](docs/MODEL_SOURCE.md) — происхождение моделей, закреплённые ревизии Hugging Face, SHA-256 и URL OpenVINO
- [docs/LICENSE_AUDIT.md](docs/LICENSE_AUDIT.md) — аудит совместимости лицензий и происхождение иконок
- [docs/ROADMAP.md](docs/ROADMAP.md) — фазы разработки, тестовые наборы и техдолг
- [docs/v4_features.md](docs/v4_features.md) и [docs/v4.1_features.md](docs/v4.1_features.md) — спецификация функций и планы на будущие обновления
- [AGENTS.md](AGENTS.md) — правила разработки и инструкция по добавлению новых ASR-моделей и языков

---

## Лицензирование и товарные знаки

- **Исходный код и иконки BRT™ ArcVoice:** GNU General Public License v3.0 или более поздней версии (**`GPL-3.0-or-later`**) — см. [LICENSE](LICENSE), [NOTICE](NOTICE) и [packaging/THIRD-PARTY.txt](packaging/THIRD-PARTY.txt).
- **Встроенная pure-Rust библиотека (`third_party/tinyasr`):** `Apache-2.0` (только исходный код; веса моделей не включены).
- **Библиотека `libgtk4-layer-shell` в `.deb` для Ubuntu 24.04 и `AppImage`:** `MIT`.
- **Рантайм OpenVINO по требованию (не входит в пакеты приложения):** `Apache-2.0` (сохраняет оригинальный Intel `LICENSE` и файлы `*-third-party-programs.txt`).
- **Модели ASR (не входят в репозиторий и пакеты, не перелицензируются под GPL):**
  - `OpenVINO/whisper-large-v3-turbo-fp16-ov`: `MIT`
  - `OpenVINO/whisper-large-v3-fp16-ov`: `Apache-2.0`
  - `FqU/GigaAM-v3-E2E-RNNT-OpenVINO-FP16`: `MIT`
  - `TelegramMessenger/TinyASR`: `Apache-2.0` (`Silero VAD`: `MIT`)
- **Товарные знаки:** товарный знак `BRT™` не передаётся по лицензии GPLv3 (раздел 7(e)).

---

> **Язык / Language:** [Read in English (README.md)](README.md) | **Русский**
