# Источники примеров и команды клонирования

Папка `device_s3_samples/` в корне репозитория — локальная (в git не коммитится, в `.gitignore`), содержит эталонные исходники Waveshare и ESP-Brookesia для разработки шайбы. Инструкции и выводы живут в `device_s3/`, а не в `samples` — обновление/удаление samples не теряет knowledge.

## Зафиксированные ревизии

| Репозиторий | URL | Commit SHA | Что взято |
|---|---|---|---|
| Waveshare ESP32-S3-Touch-LCD-1.85B | https://github.com/waveshareteam/ESP32-S3-Touch-LCD-1.85B.git | `5a98b8da1948340c07032a408ac0d93c47ca558f` | `examples/` (factory, ESP-IDF 01–06, Arduino-V3.2.0), `docs/`, `hardware/`, `README.md`, `README_ZH.md`, `LICENSE`, `firmware/README*.md`; бинарники прошивки не нужны |
| Espressif ESP-Brookesia | https://github.com/espressif/esp-brookesia.git | `b9f415fd79eb462a2230c3635e4fdfd5f7e4f3e2` | `AGENTS.md`, `README*`, `docs/` (service/agent и др.), `examples/agent/chatbot`, `examples/gui/squareline_launcher` |

## Waveshare

```bash
git clone --depth 1 --filter=blob:none --sparse \
  https://github.com/waveshareteam/ESP32-S3-Touch-LCD-1.85B.git \
  device_s3_samples/ESP32-S3-Touch-LCD-1.85B
git -C device_s3_samples/ESP32-S3-Touch-LCD-1.85B sparse-checkout set --no-cone \
  '/examples/' '/docs/' '/hardware/' '/README.md' '/README_ZH.md' '/LICENSE' \
  '/firmware/README.md' '/firmware/README_ZH.md'
git -C device_s3_samples/ESP32-S3-Touch-LCD-1.85B rev-parse HEAD
```

Примечание: `examples/` занимает ~280 МБ (в `APP_chipmunk2d` остались артефакты сборки `.so/.o.d`). Бинарники `firmware/*.bin` исключены из рабочего дерева (их можно скачать отдельно из raw.githubusercontent по SHA).

## ESP-Brookesia

```bash
git clone --depth 1 --filter=blob:none --no-checkout \
  https://github.com/espressif/esp-brookesia.git \
  device_s3_samples/esp-brookesia
git -C device_s3_samples/esp-brookesia sparse-checkout init --no-cone
git -C device_s3_samples/esp-brookesia sparse-checkout set --no-cone \
  '/AGENTS.md' '/README.md' '/README_CN.md' '/license.txt' '/docs/' \
  '/examples/agent/chatbot/' '/examples/gui/squareline_launcher/'
git -C device_s3_samples/esp-brookesia checkout -f HEAD
git -C device_s3_samples/esp-brookesia rev-parse HEAD
```

Примечание: репозиторий большой (hal/service/runtime/app), поэтому скачаны только нужные пути; `examples/gui/squareline_launcher` содержит исходный проект SquareLine (`.spj`, LVGL 9.5, 240×320), а не готовый C-код — он генерируется `squareline.sh`/`tools/gui_import`.

## Обновление samples

1. Переклонировать по командам выше (или `git fetch` внутри samples).
2. Зафиксировать новые commit SHA здесь и в `SAMPLES_ANALYSIS.md`.
3. Перепроверить затронутые факты в `SAMPLES_ANALYSIS.md`, `GOLDEN_FEATURE.md`, `knowledge/puck.md` и планах.
4. Убедиться, что `device_s3_samples/` остаётся в `.gitignore` и не попал в коммит.
