# AGENTS.md — указатель компонента `protocol/`

Правила всего монорепозитория: корневой `AGENTS.md` (таблица «задача → знания/skill»), методология git — `знания/методология.md`, состояние — `HANDOFF.md`, история — `ПАМЯТЬ_СЕССИИ.md`.
Профильные знания: `знания/протокол.md`; навык: `voiceinput-protocol`.

## Локальные правила

- Планы компонента: `../план работы/protocol/PLAN.md` (обзор протокола и версионирование), `../план работы/protocol/01-transport-auth.md` (WS/HTTP, порт 8720, токены, discovery), `../план работы/protocol/02-audio-frames.md` (бинарные PCM-кадры), `../план работы/protocol/03-ws-messages.md` (`/ws/client`, `/ws/puck`), `../план работы/protocol/04-http-api.md`, `../план работы/protocol/05-errors-conventions.md`.
- Это общий контракт для сервера, клиентов и шайбы: меняешь поле/сообщение/формат — обновляй спеку и крейт `voiceinput-protocol` одновременно.
- Порт по умолчанию 8720; Bearer-токены по ролям (`puck`, `client`, `hermes`); без TLS в MVP; токены не печатать в логах и не класть в URL.
- Аудио — сырой PCM16 без lossy; время UTC, стабильные ID, идемпотентность и коды ошибок — по `../план работы/protocol/05-errors-conventions.md`.
- Рабочий статус на 2027-01-01: крейт `protocol/rust/voiceinput-protocol` реализован и покрыт тестами (**26 passed**: 17 unit + 6 proptest + 3 golden-фикстуры `tests/fixtures.rs`); golden-фикстуры `protocol/fixtures/v1/*.json` генерируются крейтом (`examples/gen_fixtures.rs`); добавлен `PuckToServer::Error`, покрыты `recording.started/finalized` для шайбы, финал шайбы — в `recording.finalized.text`; см. `знания/протокол.md`.
