# Локальный голосовой ввод Whisper Large-v3 Turbo (Intel Arc B580)

Автономная утилита голосового ввода для Windows, работающая полностью локально на вашей видеокарте **Intel Arc B580 (Xe2 Battlemage)** через аппаратные матричные ядра **Intel XMX (OpenVINO)**.

---

### Как пользоваться:

1. Запустите файл `start_voice_typing.bat` (или `start_hidden.vbs` для запуска без окна консоли).
2. Поставьте курсор в **любое** поле ввода (в чат Antigravity, Telegram, браузер, Word, Discord и т.д.).
3. Нажмите комбинацию: **`Shift + Alt + S`**
   * Прозвучит высокий звуковой сигнал (бип) — **запись пошла**, говорите фразу в микрофон Fifine.
4. Когда закончили говорить, нажмите **`Shift + Alt + S`** еще раз:
   * Прозвучит низкий сигнал — запись завершится.
   * Видеокарта за долю секунды расшифрует речь.
   * Прозвучит подтверждающий сигнал, и текст **автоматически вставится в активное поле ввода**!

---

### Файлы:

* `start_voice_typing.bat` — запуск с открытым окном консоли (виден статус, время распознавания и текст).
* `start_hidden.vbs` — запуск в невидимом фоновом режиме (только звуковые сигналы).
* `stop_voice_typing.bat` — остановка фонового процесса.
* `voice_typing.py` — исходный код на Python.
* `models/` — модель `OpenVINO/whisper-large-v3-turbo-fp16-ov`.
* `cache/` — кэш скомпилированных шейдеров Intel Arc (для мгновенного старта).

---

### Настройки в `voice_typing.py`:

* `HOTKEY = "shift+alt+s"` — горячая клавиша (можно сменить на `f8`, `caps lock` и т.д.).
* `LANGUAGE = "<|ru|>"` — язык распознавания (русский по умолчанию).
* `MIN_RMS_THRESHOLD = 0.002` — порог тишины (чтобы отсекать случайные нажатия в тишине).

---

## Linux (Debian 14 Forky / KDE Plasma 6 Wayland)

Адаптированная Linux-версия (`arc_voice_linux.py`) использует **Whisper Large-v3 Turbo (FP16)** строго на GPU **Intel Arc B580** (без fallback на CPU), запись через **PipeWire** (`pw-record`), буфер обмена **Wayland** (`wl-copy`), автовставку через `/dev/uinput` (`uaccess`) и глобальную горячую клавишу **`Ctrl + Alt + S`** в KDE Plasma 6.

### Системные требования (Debian 14 Forky)
1. Пакеты:
   ```bash
   sudo apt update && sudo apt install -y intel-opencl-icd libze-intel-gpu1 wl-clipboard libnotify-bin
   ```
2. Доступ к `/dev/uinput` через `uaccess` (без `chmod 666` и без группы `input`):
   * `/etc/modules-load.d/uinput.conf` → `uinput`
   * `/etc/udev/rules.d/70-uinput-uaccess.rules` → `KERNEL=="uinput", SUBSYSTEM=="misc", TAG+="uaccess", OPTIONS+="static_node=uinput"`
3. Python `3.14` и `uv` (`uv sync` ставит только `numpy`, `openvino-genai` и `pyside6-essentials`).
4. Модель `OpenVINO/whisper-large-v3-turbo-fp16-ov` в `models/whisper-large-v3-turbo-fp16-ov/`.

### Запуск и интеграция в KDE Plasma
* Установка ярлыков, автозапуска и хоткея `Ctrl + Alt + S`: `bash install_linux.sh`
* Обычный запуск: `bash launch_linux.sh` (или `bash launch_linux.sh --minimized` в системный трей)
* Переключение записи вручную: `python3 arc_voice_toggle.py`
