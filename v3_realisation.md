> Historical design notes. For current installation, supported snapshots and model management, see README.md and MODEL_SOURCE.md. No export is required.

# V3 Realisation: Миграция ArcVoice на Qwen3-ASR-1.7B (Mixed FP16 + INT8) для Intel Arc B580

Данный документ описывает технический план замены текущей модели `whisper-large-v3-turbo-fp16-ov` на **Qwen/Qwen3-ASR-1.7B** в проекте ArcVoice (основной фокус — `arc_voice_linux.py` под Fedora/Wayland/KDE Plasma 6, с заметками по переносу в Windows V2→V3).

---

## 1. Краткий вердикт и архитектура решения (Executive Summary)

### Будет ли `Qwen3-ASR-1.7B` нормально работать в INT8?
**Да, будет работать стабильно и с минимальной потерей качества — при условии использования смешанной точности (Mixed Precision): аудио-энкодер в FP16 + LLM-декодер в INT8 (`INT8_ASYM`, weight-only через NNCF).**

### Почему именно Mixed Precision (Encoder FP16 + Decoder INT8_ASYM), а не полный INT8 и не INT4
1. **Аудио-энкодер AuT (~300M параметров, 24 слоя, `d_model=1024`) — строго в `FP16`:**
   - Энкодер работает с непрерывными акустическими признаками (128-bin log-mel фильтрбанки) и чувствителен к посттренировочному квантованию (PTQ). Сжатие энкодера в INT8 или ниже часто приводит к заметной деградации WER на тихой речи, акцентах и фоновом шуме, так как ошибки в непрерывных эмбеддингах каскадно усиливаются на входе LLM.
   - В `FP16` энкодер весит всего **~600 МБ** — экономить здесь нет смысла.
2. **LLM-декодер Qwen3 (~1.4B параметров, 28 слоёв, `hidden_size=2048`, GQA 16Q / 8KV) — в `INT8_ASYM` (weight-only):**
   - Языковая часть обладает высокой избыточностью параметров и отлично переносит 8-битное сжатие весов: деградация качества относительно `FP16`/`BF16` минимальна (порядка +0.1–0.2% абсолютного WER на чистых бенчмарках).
   - В отличие от агрессивного 4-битного квантования, `INT8` сохраняет распределение логитов и практически не провоцирует зацикливания или галлюцинации.
   - GPU **Intel Arc B580 (Xe2 Battlemage)** аппаратно поддерживает `INT8` и `GPU_HW_MATMUL` на матричных ядрах XMX.
3. **Почему `INT4` не нужен:**
   - На карте с **12 ГБ VRAM** экономия ~0.8 ГБ между `INT8` и `INT4` некритична, а риск артефактов токенизации/повторов и потенциальных накладных расходов на деквантование для задачи диктовки не оправдан.

### Сводное сравнение конфигураций

| Параметр | Текущая: `whisper-large-v3-turbo` (FP16) | `Qwen3-ASR-1.7B` (полный FP16) | **Целевая V3: `Qwen3-ASR-1.7B` (Mixed: Enc FP16 + Dec INT8_ASYM)** |
|---|---|---|---|
| Размер на диске | ~1.6 ГБ | ~4.1 ГБ | **~2.3–2.5 ГБ** |
| Оценочное потребление VRAM | ~1.6 ГБ | ~4.8–5.5 ГБ (с KV-кэшем) | **~2.5–3.0 ГБ** (остаётся ~9 ГБ свободной VRAM на B580) |
| Архитектура декодера | 4 слоя (классический cross-attn) | 28 слоёв (Qwen3 LLM, MRoPE, GQA) | 28 слоёв (Qwen3 LLM, MRoPE, GQA) |
| Ожидаемое время отклика (короткая фраза) | ~0.4–1.0 с | медленнее из-за полосы памяти на 1.7B FP16 | **RTF ≪ 1 (~0.5–1.5 с на обычную фразу диктовки)** |
| Потери качества vs FP16 | Baseline | Baseline | **Околонулевые** |

### Честное сравнение качества для русского языка vs `whisper-large-v3-turbo`
- **Сильные стороны `Qwen3-ASR-1.7B`:**
  - **Нативный `context` (системный промпт):** можно передавать словарь IT-терминов, имён собственных, англицизмов и команд (например: `OpenVINO, Intel Arc B580, PipeWire, Wayland, KDE Plasma, uv, Git`) без костылей — для технической диктовки это даёт ощутимый прирост точности.
  - **Устойчивость на тишине:** модель обучена явно возвращать `language None<asr_text>`, что в сочетании с проверкой RMS снижает ложные вставки на фоновом шуме.
  - **Пунктуация и смешанная RU+EN речь:** архитектура на базе Qwen3-Omni / Qwen3 лучше справляется с пунктуацией и кодовым переключением при наличии контекста.
- **Компромиссы и риски (почему нужно оставить возможность переключения):**
  - В декодере 28 слоёв против 4 у Whisper Large-v3 Turbo — на длинных диктовках задержка авторегрессии может быть выше.
  - На ряде открытых и прикладных сравнений чисто русской разговорной речи `Qwen3-ASR-1.7B` идёт примерно на уровне или местами может уступать специализированным русским моделям (например, GigaAM) и дообученным вариантам Whisper на специфической лексике/сленге.
  - **Архитектурное решение:** так как `openvino_genai.ASRPipeline` поддерживает обе модели через единый класс, в V3 стоит сохранить папку `models/whisper-large-v3-turbo-fp16-ov` и переключатель модели, а перед финальным отказом от Whisper провести A/B-тест на `test_16k.wav` и реальных голосовых фразах.

---

## 2. Проверенная целевая среда и железо

Данные сняты непосредственно на текущей системе в `/path/to/ArcVoice`:

- **GPU (проверено через `ov.Core()` и `lspci`):**
  - Устройство: `03:00.0 VGA compatible controller: Intel Corporation Battlemage G21 [Arc B580]`
  - Имя в OpenVINO: `Intel(R) Arc(TM) B580 Graphics (dGPU)`
  - Объём VRAM (`GPU_DEVICE_TOTAL_MEM_SIZE`): `12 168 933 376` байт (~11.33 GiB / 12 ГБ)
  - Исполнительных блоков (`GPU_EXECUTION_UNITS_COUNT`): `160`
  - Аппаратные возможности (`OPTIMIZATION_CAPABILITIES`): `['FP32', 'BIN', 'FP16', 'INT8', 'GPU_HW_MATMUL', 'GPU_USM_MEMORY', 'EXPORT_IMPORT']`
- **CPU / RAM / Диск:**
  - CPU: `Intel(R) Core(TM) i5-10400F CPU @ 2.90GHz` (6 ядер / 12 потоков)
  - RAM: `15 GiB` RAM + `8.0 GiB` Swap
  - Диск: `/home` (`/dev/sdb3`), свободно **66 ГБ**
- **Runtime-окружение (`.venv`):**
  - Менеджер: `uv` (`~/.local/bin/uv`), Python `3.14.10`
  - Установленные пакеты: `openvino==2026.4.1`, `openvino-genai==2026.4.1.0`, `PySide6==6.12.0`, `numpy`, `scipy`, `sounddevice`
- **Ключевое преимущество текущего окружения:**
  - Установленная в `.venv` библиотека `libopenvino_genai.so.2641` (`openvino-genai==2026.4.1.0`) **уже содержит нативную C++ реализацию `Qwen3ASR`** (`src/cpp/src/automatic_speech_recognition/models/qwen3-asr/{audio_chunk,config,decoder,encoder,pipeline}.cpp`), доступную через `openvino_genai.ASRPipeline`.
  - В runtime `.venv` **не требуется** устанавливать PyTorch, Transformers или `qwen-asr` и менять текущие зависимости `pyproject.toml`.

---

## 3. Критические грабли совместимости (обязательно учитывать)

Анализ исходников `openvino.genai@releases/2026/4`, бинарного файла `libopenvino_genai.so.2641`, `optimum-intel` и Hugging Face выявил четыре критические точки отказа:

### Грабля №1: Выбор репозитория Hugging Face (`Qwen/Qwen3-ASR-1.7B` vs `-hf`)
- Брать **строго `Qwen/Qwen3-ASR-1.7B`**, а **НЕ** `Qwen/Qwen3-ASR-1.7B-hf`.
- **Причина (проверено в `qwen3-asr/config.cpp` и `libopenvino_genai.so.2641`):** C++ парсер `Qwen3ASRConfig` читает из `config.json` параметр `thinker_config.audio_config.n_window`.
  - У `Qwen/Qwen3-ASR-1.7B` в `config.json` присутствует `thinker_config` (с `audio_config.n_window = 50` и `text_config`).
  - У `Qwen/Qwen3-ASR-1.7B-hf` верхний уровень плоский (`audio_config`, `text_config` без `thinker_config`), и формат рассчитан на `transformers>=5.13` + ветку `optimum-intel` с новым VLM-подобным экспортом.

### Грабля №2: Запрещено использовать `dseditor/Qwen3-ASR-1.7B-INT8_OpenVINO`
- В этом комьюнити-репозитории модель разрезана вручную на нестандартные файлы (`audio_encoder_model.xml`, `decoder_kv_model.xml`, `decoder_prefill_kv_model.xml`, `thinker_embeddings_model.xml`).
- `openvino_genai.ASRPipeline` (2026.4.1.0) **не загрузит** эти имена файлов.

### Грабля №3: Версия `optimum-intel` и формат экспорта IR-файлов
- Стабильный `openvino-genai==2026.4.1.0` (проверено по `encoder.cpp`, `decoder.cpp` и дизассемблированию `libopenvino_genai.so.2641`) ожидает строго **2-файловый encoder/decoder формат**:
  - `openvino_encoder_model.xml` + `.bin`
  - `openvino_decoder_model.xml` + `.bin`
  - `openvino_tokenizer.xml` + `.bin`
  - `openvino_detokenizer.xml` + `.bin`
- **Что несовместимо с `2026.4.1.0`:**
  - PyPI-релиз `optimum-intel==2.2.0` вообще **не содержит** поддержки `qwen3_asr`.
  - Ветка `optimum-intel@main` после PR `#1985` (коммит `d304fb5660` от `2026-10-15`) перешла на новый **3-файловый split-формат** (`openvino_audio_encoder_model.xml`, `openvino_text_embeddings_model.xml`, `openvino_language_model.xml`). Этот формат поддерживается только в `openvino-genai` `master` / `2026.5+` и **не загрузится** в `2026.4.1.0`.
- **Единственно верный pin для экспорта под `openvino-genai==2026.4.1.0`:**
  Использовать exact commit SHA из официального `openvino.genai@releases/2026/4/samples/export-requirements.txt`:
  ```text
  optimum-intel @ git+https://github.com/huggingface/optimum-intel.git@4f1a926025ac7e5236c8661ab868640ce8076998
  ```
  Этот коммит (от `2026-08-07`) уже включает поддержку `Qwen3-ASR` (PR `#1677`) и исправление длинного аудио (PR `#1782`), но предшествует ломающему формату PR `#1985`.
- *Заметка на будущее:* при последующем обновлении runtime на `openvino-genai>=2026.5` модель можно будет переэкспортировать с `optimum-intel@main` в 3-файловый split-формат (где добавлена поддержка PagedAttention/continuous batching).

### Грабля №4: Зависимости `qwen-asr` и Python 3.14
- Пакет `qwen-asr==0.0.6` жёстко требует `transformers==4.57.6` и `nagisa==0.2.11`.
- В текущем runtime `.venv` стоит **Python 3.14.10**, для которого сборка старых зависимостей экспорта и CPU-колёс PyTorch может завершаться ошибкой.
- **Решение:** выполнять одноразовый экспорт модели во временном изолированном окружении на **Python 3.12** (`/tmp/qwen3-asr-export`), а после сохранения готовой папки модели в `/path/to/ArcVoice/models/qwen3-asr-1.7b-int8-ov` временное окружение и кэш Hugging Face удалить.
- **Ограничение по RAM (15 GiB + 8 GiB swap):** на время экспорта на CPU пиковое потребление памяти при трассировке 1.7B-модели достигает ~8–10 ГБ. Перед экспортом стоит закрыть тяжёлые вкладки браузера и не запускать параллельно инференс.

---

## 4. Пошаговая инструкция экспорта и выборочного INT8-квантования

### Шаг 1. Подготовка временного экспорт-окружения (Python 3.12)
```bash
# Создание изолированного venv для экспорта (runtime .venv проекта не затрагивается)
~/.local/bin/uv venv --python 3.12 /tmp/qwen3-asr-export

# Установка CPU PyTorch + OpenVINO + pinned optimum-intel + qwen-asr
~/.local/bin/uv pip install --python /tmp/qwen3-asr-export/bin/python \
  --extra-index-url https://download.pytorch.org/whl/cpu \
  torch torchvision torchaudio \
  "openvino==2026.4.1" \
  "openvino-tokenizers==2026.4.1.0" \
  "nncf" \
  "einops==0.8.2" \
  "qwen-asr==0.0.6" \
  "optimum-intel @ git+https://github.com/huggingface/optimum-intel.git@4f1a926025ac7e5236c8661ab868640ce8076998"
```
> **Примечание:** если `qwen-asr==0.0.6` конфликтует по версии `transformers` с конкретными зависимостями, проверьте совместимость пакетов в `/tmp/qwen3-asr-export` до экспорта (для `4f1a9260` в `export-requirements.txt` также фигурировали совместимые версии `transformers`; именно из-за `qwen-asr==0.0.6` важно не смешивать это окружение с рабочим `.venv`).

### Шаг 2. Детерминированный 2-шаговый экспорт (Encoder FP16 + Decoder INT8_ASYM)

> **Почему НЕ стоит передавать `--weight-format int8` сразу в `optimum-cli`:**
> При передаче `--weight-format int8` в `optimum-cli` (`_apply_model_size_based_quantization` в `optimum/exporters/openvino/__main__.py`) заданный `ov_config.quantization_config` применяется ко **всем** сабмоделям, включая `openvino_encoder_model.xml`. Чтобы гарантированно сохранить аудио-энкодер в `FP16`, нужно сначала экспортировать оба компонента в `FP16`, а затем сжать NNCF **только декодер**.

#### Шаг 2А. Экспорт базового OpenVINO IR в FP16
```bash
HF_HOME=/tmp/hf_cache \
/tmp/qwen3-asr-export/bin/optimum-cli export openvino \
  --trust-remote-code \
  --model Qwen/Qwen3-ASR-1.7B \
  --task automatic-speech-recognition-with-past \
  --weight-format fp16 \
  /path/to/ArcVoice/models/qwen3-asr-1.7b-int8-ov
```

#### Шаг 2Б. Выборочное weight-only квантование декодера в `INT8_ASYM`
Сохранить и запустить одноразовый скрипт (например, `/tmp/quantize_decoder_int8.py`):

```python
from pathlib import Path
import nncf
import openvino as ov

model_dir = Path("/path/to/ArcVoice/models/qwen3-asr-1.7b-int8-ov")
decoder_xml = model_dir / "openvino_decoder_model.xml"
decoder_tmp = model_dir / "openvino_decoder_model_int8.xml"

core = ov.Core()
print(f"Reading {decoder_xml}...")
decoder_model = core.read_model(decoder_xml)

print("Compressing decoder weights to INT8_ASYM (encoder stays FP16)...")
compressed_decoder = nncf.compress_weights(
    decoder_model,
    mode=nncf.CompressWeightsMode.INT8_ASYM,
)

ov.save_model(compressed_decoder, decoder_tmp, compress_to_fp16=True)

# Заменяем оригинальный FP16-декодер на INT8_ASYM
decoder_xml.unlink()
(model_dir / "openvino_decoder_model.bin").unlink()
decoder_tmp.rename(decoder_xml)
(model_dir / "openvino_decoder_model_int8.bin").rename(
    model_dir / "openvino_decoder_model.bin"
)
print("Done! Decoder quantized to INT8_ASYM.")
```

Запуск и очистка временных файлов:
```bash
/tmp/qwen3-asr-export/bin/python /tmp/quantize_decoder_int8.py
rm -rf /tmp/qwen3-asr-export /tmp/hf_cache /tmp/quantize_decoder_int8.py
```

### Шаг 3. Чеклист структуры готовой директории модели
После экспорта в `/path/to/ArcVoice/models/qwen3-asr-1.7b-int8-ov/` должны присутствовать:
- `openvino_encoder_model.xml` + `.bin` (~600 МБ, FP16)
- `openvino_decoder_model.xml` + `.bin` (~1.7–1.8 ГБ, INT8_ASYM)
- `openvino_tokenizer.xml` + `.bin`
- `openvino_detokenizer.xml` + `.bin`
- `config.json` — проверить наличие:
  - `"model_type": "qwen3_asr"` (именно по нему `ASRPipeline` выбирает C++ класс `Qwen3ASR`)
  - `"thinker_config": { "audio_config": { "n_window": 50, ... } }`
- `preprocessor_config.json` (параметры mel-экстрактора `WhisperFeatureExtractor`)
- Отсутствие `generation_config.json` не является ошибкой — как зафиксировано в `qwen3-asr/pipeline.cpp`, `openvino_genai` задаёт EOS-токены `151643` (`<|endoftext|>`) и `151645` (`<|im_end|>`) по умолчанию в коде.

---

## 5. Точные изменения в коде проекта (`arc_voice_linux.py` + заметки для Windows)

Ниже перечислены точечные правки для `/path/to/ArcVoice/arc_voice_linux.py` (рекомендуется развивать как V3 с сохранением совместимости и отката).

### 5.1. Конфигурация моделей и раздельный `CACHE_DIR` (строки 42–60)
Сейчас в `arc_voice_linux.py`:
```python
BASE_DIR = Path(__file__).resolve().parent
MODEL_PATH = BASE_DIR / "models" / "whisper-large-v3-turbo-fp16-ov"
CACHE_DIR = BASE_DIR / "cache_linux"
...
LANGUAGE = "<|ru|>"
TASK = "transcribe"
```

**Что изменить в V3:**
1. Ввести словарь поддерживаемых моделей `MODELS`, чтобы в один клик переключаться между новой и старой моделью:
   ```python
   MODELS = {
       "qwen3": {
           "label": "Qwen3-ASR 1.7B (INT8 Dec / FP16 Enc)",
           "path": BASE_DIR / "models" / "qwen3-asr-1.7b-int8-ov",
           "cache_dir": BASE_DIR / "cache_linux_qwen3_asr",
           "type": "qwen3_asr",
       },
       "whisper": {
           "label": "Whisper Large-v3 Turbo (FP16)",
           "path": BASE_DIR / "models" / "whisper-large-v3-turbo-fp16-ov",
           "cache_dir": BASE_DIR / "cache_linux",
           "type": "whisper",
       },
   }
   DEFAULT_MODEL_KEY = "qwen3"
   ```
2. **Обязательно раздельный `CACHE_DIR` для каждой модели (`cache_linux_qwen3_asr`):**
   Смешивание скомпилированных `.blob`/`.cl_cache` от Whisper и Qwen3-ASR нежелательно; изолированный кэш гарантирует чистое переключение без инвалидации старого кэша Whisper.
3. **Новые параметры генерации для Qwen3-ASR:**
   - `QWEN_LANGUAGE = "Russian"` (строго полное английское название языка, а **не** `"<|ru|>"` и **не** `"ru"`! Для мультиязычного автоопределения RU/EN — `None`).
   - `QWEN_CONTEXT = ""` (опциональный системный контекст/словарь терминов, например `"OpenVINO, Intel Arc B580, Wayland, KDE Plasma, Python, Git"`).
   - `QWEN_MAX_NEW_TOKENS = 512` (**критически важно:** проверено через Python API, что дефолт `ASRGenerationConfig.max_new_tokens` равен `18446744073709551615` (`UINT64_MAX`), поэтому без явного ограничения зацикленный декодер на шумной записи сможет генерировать токены слишком долго).

### 5.2. Загрузка модели через `ASRPipeline` (`_load_model_worker`, строки 529–555)
Сейчас в `arc_voice_linux.py` (строки 542–546):
```python
self.pipe = openvino_genai.WhisperPipeline(
    str(MODEL_PATH),
    device=dev,
    config={"CACHE_DIR": str(CACHE_DIR)},
)
```

**Что изменить в V3:**
1. Перейти на унифицированный класс `openvino_genai.ASRPipeline`:
   ```python
   cache_dir.mkdir(parents=True, exist_ok=True)
   self.pipe = openvino_genai.ASRPipeline(
       str(model_path),
       dev,
       CACHE_DIR=str(cache_dir),
   )
   ```
   *(Проверка выполнена на текущем железе: `ASRPipeline(..., 'GPU', CACHE_DIR=...)` поддерживается сигнатурой `__init__(models_path, device, **kwargs)` и на разогретом кэше загружает Whisper за 1.45 с).*
2. Определить `self.model_type` из `config.json` загружаемой директории (`"qwen3_asr"` или `"whisper"`), чтобы не гадать по имени папки.
3. Учесть время первой холодной компиляции: при самом первом запуске `Qwen3-ASR-1.7B` на Arc B580 OpenVINO скомпилирует OpenCL/Level-Zero ядра в `cache_linux_qwen3_asr` (ориентировочно ~30–90 с); последующие запуски из кэша будут занимать ~2–5 с. Желательно явно отобразить в UI при пустом `cache_dir` статус вроде `"● Первый прогрев/компиляция шейдеров на Arc B580..."`.

### 5.3. Вызов инференса (`stop_recording`, строки 711–723)
Сейчас в `arc_voice_linux.py` (строка 713):
```python
res = self.pipe.generate(audio, language=LANGUAGE, task=TASK)
text = "".join(getattr(res, "texts", [str(res)])).strip()
```

**Что изменить в V3:**
1. Настраивать `ASRGenerationConfig` раздельно для `qwen3_asr` и `whisper`:
   ```python
   gen_cfg = self.pipe.get_generation_config()
   if self.model_type == "qwen3_asr":
       # Язык: "Russian" или None (автоопределение). НЕ "<|ru|>" и НЕ task="transcribe"!
       gen_cfg.language = self.qwen_language
       if self.qwen_context:
           gen_cfg.context = self.qwen_context
       gen_cfg.max_new_tokens = 512
       gen_cfg.num_beams = 1  # Обязательно 1: beam search запрещён в Qwen3ASR::validate_generation_config
       gen_cfg.return_timestamps = False
   else:
       gen_cfg.language = "<|ru|>"
       gen_cfg.task = "transcribe"

   res = self.pipe.generate(audio, gen_cfg)
   text = "".join(getattr(res, "texts", [str(res)])).strip()
   ```
2. **Ключевые нюансы работы `Qwen3ASR` в `openvino_genai` (проверено по `qwen3-asr/pipeline.cpp`):**
   - **Не передавать `task="transcribe"`** для Qwen3-ASR (это параметр только для Whisper).
   - **Не включать `num_beams > 1`:** C++ валидатор бросит исключение `"Qwen3-ASR does not support beam search decoding"`.
   - **Парсинг ответа уже встроен:** `Qwen3ASR::parse_asr_output()` сам отрезает технический префикс `language Russian<asr_text>`, а если модель выдала `language None<asr_text>` (пустой/неразборчивый звук), возвращает пустой язык и текст после тега. Дополнительно можно логировать `res.languages` при автоопределении языка.
   - **Длинное аудио (>30 с):** `Qwen3ASR::generate` внутри себя вызывает `split_audio_into_chunks` и `merge_chunk_results` — ручная нарезка в Python не требуется.
   - **Тип `audio`:** `arc_voice_linux.py` передаёт 1D `np.ndarray` (`dtype=np.float32`, 16 кГц, диапазон `[-1, 1]`). `ASRPipeline.generate` принимает `Sequence[SupportsFloat]`; на smoke-тесте проверить, принимает ли pybind11 `np.ndarray` напрямую (как `WhisperPipeline`) или лучше `audio.tolist()` (если возникнет ошибка типа, использовать `audio.tolist()`).
   - **Метрики производительности:** из `res.perf_metrics` можно извлечь `get_encode_inference_duration().mean`, `get_decode_inference_duration().mean`, `get_ttft().mean`, `get_tpot().mean`, `get_num_generated_tokens()` для диагностики в логе/UI.

### 5.4. Изменения в UI (`_init_ui`, строки 283–442)
В текущее окно `ArcVoice Linux` (размер `500x440`) целесообразно аккуратно добавить (увеличив высоту до ~`540` px):
1. **Выбор модели (`QComboBox`):** `Qwen3-ASR 1.7B (INT8)` / `Whisper Large-v3 Turbo (FP16)` с безопасной перезагрузкой пайплайна в фоновом потоке (блокировка кнопки записи на время переключения).
2. **Выбор языка (`QComboBox`):**
   - `Русский ("Russian")` — быстрее и стабильнее для русской речи;
   - `Авто (RU / EN)` (`None`) — если нужно свободно диктовать английские фразы вперемешку.
3. **Поле `Контекст / термины` (`QLineEdit`):** короткая строка ключевых слов/имён для `cfg.context` (сохраняется в локальный `config_v3.json`, чтобы не сбрасывалась при перезапуске).
4. **Индикация в карточке статуса:** отображать активную модель, устройство, а в `lbl_transcript` при желании показывать `[0.68s | enc 90ms / dec 540ms] Текст...`.

### 5.5. Пометки для Windows (`arc_voice_v2.pyw` → будущий `arc_voice_v3.pyw`)
- **Правило безопасности (из `GEMINI.md`):** не трогать NTFS-раздел Windows из Linux и **не перезаписывать** `arc_voice.pyw` / `ArcVoice.exe` / `arc_voice_v2.pyw`.
- При последующем переносе изменений в Windows:
  1. Убедиться, что в `E:\Python` установлен `openvino-genai >= 2026.4.1.0` и `openvino >= 2026.4.1`.
  2. Скопировать готовую папку `qwen3-asr-1.7b-int8-ov` в `C:\Intel\whisper\models\qwen3-asr-1.7b-int8-ov` (заново экспортировать на Windows не нужно — OpenVINO IR кроссплатформенный).
  3. Выделить отдельный кэш шейдеров `C:\Intel\whisper\cache_qwen3_asr`.
  4. Создать `arc_voice_v3.pyw` (на базе `arc_voice_v2.pyw`), заменив `WhisperPipeline` (строки 252–256) на `ASRPipeline(..., DEVICE, CACHE_DIR=...)` и `pipe.generate(...)` (строка 412) на вызов с `ASRGenerationConfig` (`language="Russian"`, `max_new_tokens=512`, `num_beams=1`).

---

## 6. План тестирования, A/B-бенчмаркинга и отката

### 6.1. Автономный CLI smoke-тест и A/B-сравнение на `test_16k.wav`
Перед редактированием GUI-приложения провести сравнительный прогон через текущее `.venv/bin/python` на имеющемся файле `/path/to/ArcVoice/test_16k.wav` и 2–3 свежих записях с IT-терминами:

```python
import time, wave, numpy as np, openvino_genai as ovg
from pathlib import Path

with wave.open("/path/to/ArcVoice/test_16k.wav", "rb") as wf:
    assert wf.getframerate() == 16000 and wf.getnchannels() == 1
    audio = np.frombuffer(wf.readframes(wf.getnframes()), dtype=np.int16).astype(np.float32) / 32768.0

def read_vram_mb():
    for p in Path("/sys/class/drm").glob("card*/device/mem_info_vram_used"):
        return int(p.read_text().strip()) / (1024 ** 2)
    return -1.0

for name, mdir, cdir, is_qwen in [
    ("whisper-turbo-fp16", "/path/to/ArcVoice/models/whisper-large-v3-turbo-fp16-ov", "/path/to/ArcVoice/cache_linux", False),
    ("qwen3-asr-1.7b-int8", "/path/to/ArcVoice/models/qwen3-asr-1.7b-int8-ov", "/path/to/ArcVoice/cache_linux_qwen3_asr", True),
]:
    vram_before = read_vram_mb()
    t0 = time.time()
    pipe = ovg.ASRPipeline(mdir, "GPU", CACHE_DIR=cdir)
    load_s = time.time() - t0
    vram_after = read_vram_mb()

    cfg = pipe.get_generation_config()
    if is_qwen:
        cfg.language = "Russian"
        cfg.max_new_tokens = 512
        cfg.num_beams = 1
    else:
        cfg.language = "<|ru|>"
        cfg.task = "transcribe"

    # Прогрев + замер (2 прогона)
    for run in range(2):
        t1 = time.time()
        res = pipe.generate(audio, cfg)
        dt = time.time() - t1
        pm = res.perf_metrics
        txt = "".join(res.texts).strip()
        print(
            f"[{name} run={run}] load={load_s:.2f}s wall={dt:.3f}s "
            f"enc={pm.get_encode_inference_duration().mean:.1f}ms "
            f"dec={pm.get_decode_inference_duration().mean:.1f}ms "
            f"ttft={pm.get_ttft().mean:.1f}ms tpot={pm.get_tpot().mean:.2f}ms "
            f"toks={pm.get_num_generated_tokens()} vram_delta={vram_after - vram_before:.0f}MB"
        )
        print("  TEXT:", txt)
    del pipe
```

### 6.2. Приёмочный чеклист (Acceptance Criteria)
1. **Холодная и тёплая загрузка:** первый старт компилирует кэш без ошибок OpenCL/Level-Zero; повторный старт укладывается в ~2–5 с.
2. **VRAM:** прирост занятой видеопамяти на B580 не превышает ~3.0–3.5 ГБ.
3. **Задержка и качество на коротких фразах (2–8 с):** `wall` сопоставим с комфортной диктовкой (RTF < 0.3), качество русского текста, пунктуации и IT-терминов (с `context`) превосходит или не уступает Whisper Large-v3 Turbo.
4. **Проверка краевых случаев:**
   - Тишина / щелчок микрофона (RMS < 0.002 и короткий глухой шум): нет галлюцинаций и нет зависания генерации.
   - Длинная диктовка (>35 с): корректная склейка чанков без обрыва середины фразы.
   - Автоопределение языка (`language=None`) на смешанной RU+EN фразе.
5. **E2E интеграция в KDE Plasma 6 Wayland:** хоткей `Ctrl+Alt+S` (`arc_voice_toggle.py`) → `pw-record` → `ASRPipeline` → `wl-copy` + `/dev/uinput` (`Ctrl+V` в браузере/Telegram и `Ctrl+Shift+V` в терминале).

### 6.3. План отката (Rollback)
- Папки `models/whisper-large-v3-turbo-fp16-ov` и `cache_linux/` **не удаляются** до полного прохождения A/B-тестов.
- Откат в любой момент выполняется переключением модели в UI (или возвратом `DEFAULT_MODEL_KEY = "whisper"` в `arc_voice_linux.py`).
- Для полного отката на прежнюю версию достаточно `git` / резервной копии исходного `arc_voice_linux.py` до внесения правок.
