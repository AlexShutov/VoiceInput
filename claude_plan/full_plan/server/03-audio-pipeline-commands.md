# Сервер 03 — Аудио-пайплайн, буферы, команды, запись и финализация

> **Редакция 2027-01-01 (Voice Lock):** в **B3** добавить сегментный биометрический гейт (окна 1500/1000 мс, ordered prefix-blocking words, prior/uncertain/3 с окно, финальный boundary remask) и exact-span командный гейт только владельца (start/stop/auto-enter; чужой стоп игнорируется; оговорка перекрытия); приоритет кнопки на USB (кнопочный промпт отключает фразы; кнопка останавливает ambient-промпт); enrollment-поток (`activation:"enrollment"`) исключён из команд/роутинга/текста/архива, `busy` во время промпта/финализации; `biometric.state/result/lock`. Дизайн — `Biometric log/02_plan.md` §5, §7; аудит `05_audit_2027-01-01.md`.

## 1. Общая модель потока источника

Каждое активное аудио-соединение (клиент или шайба) имеет **StreamPipe**:

```rust
pub struct StreamKey { pub source: SourceKey, pub stream_id: StreamId }

pub struct StreamPipe {
    pub key: StreamKey,
    pub activation: Activation,       // Commands | Button | Hotkey
    pub channels: u8,                 // 1 (клиент) | 2 (шайба)
    pub state: StreamState,           // Opening | Active | Draining | Closed
    pub timeline: Timeline,           // seq/first_sample ожидания, база, разрывы
    pub ring: PcmRing,                // последние pre_roll..15 c (stereo/моно) для обрезки/button override
    pub recording: Option<RecordingBuffer>, // текущая запись промпта (PCM mono для ASR + raw stereo для архива)
    pub live_asr: Option<LiveAsrHandle>,    // для Commands-режима (и для Button/Hotkey при желании)
    pub last_speech_at_ms: Option<u64>,
    pub created_at_ms: u64,
}
```

Последовательность обработки кадра (`SourceRegistry::ingest_frame`):
1. Валидировать `AudioFrameHeader` и длину payload (`protocol/02`), проверить `stream_id`/состояние (кадр без `audio.begin` → `error unexpected_message`, отбросить).
2. Обновить `Timeline` (seq, `first_sample`, `DISCONTINUITY`; при разрыве — пометить и перезапустить live-ASR-сегмент, если нужно).
3. Если в потоке активны команды или запись (recording):
   - для stereo: применить beamforming → получить моно float 16 кГц; сохранить сырой stereo PCM16 в `ring`/`recording.raw_stereo` (для архива);
   - для mono: использовать как есть (PCM16 → f32).
4. Положить моно-фрагмент в `recording.mono` (если запись активна) и/или в `ring` (всегда, ограниченный размер).
5. Если есть `live_asr` — положить моно-фрагмент в очередь потребителя ASR (`AsrFeed`, bounded `max_queued_audio_ms`); воркер ASR отправляет его в сессию (батч 20 мс), получает `AsrEvent`; события передаются в `CommandsDetector` и в накопление live-слов для fallback. При переполнении `AsrFeed` — пропустить старшее аудио, пометить `DISCONTINUITY` и перезапустить ASR-сегмент (архив/запись не затрагиваются).
6. Обновить `last_speech_at_ms` по `commit`/`partial`/`eou`.

Порядок обработки строго последовательный **на один поток** (актор `StreamActor` с mpsc-каналом), чтобы не гоняться за буферы/таймлайн. Сетевые задачи лишь отправляют кадр в канал актора. Канал «сетевая задача → актор» — без отбрасывания (ёмкость ≥ `max_prompt_ms + pre_roll_max_ms + 60 с resume-буфера + 10 с`, т.е. ~371 с аудио): валидные кадры всегда доходят до кольца/буфера записи. Отставание потребителя ASR обрабатывается отдельно: `AsrFeed` с ограниченной очередью (`max_queued_audio_ms`) пропускает старшее аудио и инициирует `DISCONTINUITY`-перезапуск ASR-сессии, не затрагивая архив.

## 2. Таймлайн и кольцевые буферы

```rust
pub struct Timeline {
    pub base_sample: u64,          // first_sample первого кадра потока
    pub next_expected_seq: u32,    // для обнаружения потерь
    pub last_sample_end: u64,      // конец последнего принятого кадра (глобальный сэмпл)
    pub discontinuities: Vec<SampleRange>,
    pub stream_epoch_ms: u64,      // время приёма первого кадра
}
pub struct PcmRing {
    pub mono: VecDeque<f32>,       // ограничен: capacity = max(2 с, pre_roll + 15 с) * 16000
    pub raw_stereo: Option<VecDeque<i16>>, // только для шайбы (для архива/пересчёта BF)
    pub first_sample: u64,         // глобальный сэмпл первого элемента
}
```
- Кольцо: `ring_capacity_ms = 30000` (30 с моно 1.92 МБ f32 / stereo 3.84 МБ i16) — только для старта/override/реконнекта; обрезка старта команды ≤1–2 с. Запись — отдельный `RecordingBuffer` с `max_samples = (max_prompt_ms + pre_roll_max_ms) * 16000` (учтён pre-roll; при достижении — финализация `recording_too_long`, хвост обрезается).
- `RecordingBuffer`:
```rust
pub struct RecordingBuffer {
    pub prompt_id: PromptId,
    pub stream_start_global_sample: u64,
    pub record_start_global_sample: u64,
    pub record_end_global_sample: Option<u64>, // None пока идёт запись
    pub mono: Vec<f32>,            // обрезанный по началу кусок моно (push по мере поступления; хранится с global sample base)
    pub mono_base_sample: u64,
    pub raw_stereo: Option<Vec<i16>>, // только шайба, для архива
    pub raw_stereo_base_sample: u64,
    pub max_samples: usize,        // (max_prompt_ms + pre_roll_max_ms) * 16000
    pub discontinuities: Vec<SampleRange>,
    pub language: Language,
    pub activation: Activation,
    pub source: SourceKey,
}
```
- При достижении `max_samples` сервер принудительно финализирует запись (`recording_too_long`, `truncated=true`), хвост обрезает.
- При `DISCONTINUITY` в записи — детерминированное правило (одно для `mono` и `raw_stereo`): при пропуске `g` сэмплов вставляется ровно `min(g, max_stream_gap_ms*16)` тишины, позиция в буфере равна `first_sample − stream_base`; при `g > max_stream_gap_ms` последующий таймлайн сдвигается на `g − max_stream_gap_ms`, разрыв записывается в `discontinuities` (`gaps[]` метаданных промпта). ASR-сегмент закрывается и начинается новый (слова новой сессии маппятся от её `base_sample`).

## 3. Stereo → моно: лучеформирование шайбы

Только для источника с `channels=2` (шайба). Выполняется до кольца/записи/ASR; исходный stereo сохраняется отдельно для архива.

```rust
pub struct Beamformer {
    pub cfg: BeamformConfig,
    pub delay_samples: f64,     // положительная задержка, на которую нужно задержать MIC1 относительно MIC2 (или наоборот)
    pub frac_state: f64,        // состояние дробной интерполяции
    pub prev_l: f32, pub prev_r: f32, // последние сэмплы для интерполяции через границу кадра
}
impl Beamformer {
    pub fn process(&mut self, interleaved_lr: &[i16]) -> Vec<f32>; // → моно f32 той же длины (по кадрам 320 сэмплов)
}
```
Алгоритмы по `mode`:
- `L = MIC1`, `R = MIC2` (порядок зафиксирован в `protocol/02`; проверить на реальном экземпляре, что L/R не перепутаны в ES7210/I2S — тест с хлопком слева/справа).
- `mode="delay_and_sum"`: задержать один канал на `delay_samples` (дробно, линейная или кубическая интерполяция с сохранением последних сэмплов между кадрами; `delay_samples` в пределах ±8 сэмплов при 16 кГц), затем `mono = 0.5 * (L_aligned + R_aligned)`. Режим допустим только с откалиброванной задержкой (глобальной или per-device): суммирование без выравнивания даёт гребенчатый фильтр. Если для устройства задержка не задана (`0.0`) — сервер автоматически использует `select_mic1` для этого потока и один раз логирует предупреждение.
- `mode="select_mic1"` (конфиг-дефолт до калибровки): моно = MIC1.
- `mode="select_best"` (опция позже): по RMS за окно 0.5–1 с выбирать канал с большей энергией (переключение только на границах фраз/по гистерезису).
- Калибровка задержки (позже/вручную): записать хлопок/речь, оценить GCC-PHAT или перебором ±8 сэмплов по максимуму корреляции; сохранить значение в конфиг per-device (`[beamform.per_device."puck-01"] delay_samples = …`). В MVP допускается ручной замер через `doctor`/скрипт.
- Ограничения: амплитуда моно после суммы — не клиппировать (0.5*(L+R) лежит в диапазоне); фильтрация постоянной составляющей не требуется (ES7210 DC-offset обычно мал; при необходимости HPF 20 Гц позже).
- Двойная работа: BF на сервере не должна лагать (просто сумма с задержкой); бюджет ≤ 1–2% одного ядра при 1 потоке.

> Примечание: если позже включить esp-sr AFE на шайбе и она начнёт слать моно (`channels=1`), сервер обработает его как клиентский моно; поле `beamform` тогда не применяется.

## 4. Автомат голосовых команд

### 4.1 Нормализация и сопоставление

```rust
pub struct CommandMatcher {
    pub start_phrases: Vec<Vec<String>>, // нормализованные токены фраз
    pub stop_phrases: Vec<Vec<String>>,
    pub max_levenshtein: usize,          // command_fuzzy_max_distance=1
    pub window_tokens: usize,            // command_match_window_tokens=4
}
pub struct PhraseMatch {
    pub kind: PhraseKind,      // Start | Stop
    pub phrase_idx: usize,
    pub first_word: Word,      // start/end в секундах ASR-сессии
    pub last_word: Word,
    pub matched_text: String,
    pub in_commit: bool,
}
impl CommandMatcher {
    pub fn normalize(text: &str) -> Vec<String>; // lowercase, ё→е, пунктуация→пробел, схлопнуть пробелы
    pub fn find_in_words(&self, words: &[Word]) -> Option<PhraseMatch>; // скользящее окно по последним tokens
}
```
Правила:
- Нормализация: `to_lowercase`, `ё`→`е`, все не-буквенно-цифровые символы → пробел, разбить на токены, отбросить пустые; числа оставить. «Промпта»/«промта»/«промт» — покрываются списком фраз + Левенштейн ≤ 1 для токенов (сравнение токена фразы с токеном текста: расстояние ≤1 допускается для токенов длины ≥4; для коротких «начало»/«конец» — точное совпадение, чтобы не ловить ложные).
- Ищем последовательность токенов фразы (длина 2) в скользящем окне последних `window_tokens` слов «текущего хвоста» транскрипта. «Текущий хвост» = последние слова из `commit` (накопленные в сессии/сегменте) + слова `partial.open`/`partial.tail` (частичный черновик заменяет предыдущий, поэтому храним committed-слова отдельно и конкатенируем с текущим partial при каждом событии). Ограничиваем окно последними ~12 словами (достаточно для фразы и контекста); фраза не должна пересекать границу сессии/ротации (при ротации очищаем окно).
- Фраза может находиться в любом месте потока слов (не только в начале): для старта всё до конца фразы отбрасывается; для стопа всё после начала фразы отбрасывается.
- Подтверждение (анти-галлюцинация partial): совпадение в `partial` считается подтверждённым, если оно присутствует в двух последовательных обновлениях partial (или в `commit`, или в `finish`). При подтверждении берём последние доступные таймстампы слов (из commit, если есть, иначе из partial). Если совпадение пропало до подтверждения — сбрасываем кандидата.
- Приоритет: если одновременно найдены start и stop (например, «начало промпта … конец промпта» в одном partial) — обрабатываем по порядку позиций: сначала start (запись начинается), затем stop (запись заканчивается) в том же событии; итог — короткий/пустой промпт (может быть отброшен по `min_prompt_ms`).
- После старта записи (recording active) новые start-фразы игнорируются (но могут быть частью текста промпта; не обрезаем их из промпта — только стоп-фраза обрезается). Если пользователь произносит «начало промпта» внутри промпта — это просто слова промпта.
- Во время записи stop-фраза ищется в любом месте новых слов; при подтверждении запись завершается, слова после начала стоп-фразы и сама стоп-фраза в текст не входят (финальный проход получит обрезанное аудио, поэтому текст строится заново по нему).
- Кнопочный/хоткейный режим: команды не парсятся вообще (`activation != Commands` → матчер не используется для старта/стопа записи; кнопка/хоткей управляют записью напрямую).
- Область матчера: во время активной записи старт-/стоп-фразы ищутся **только в потоке, который начал эту запись** в режиме commands; события прочих потоков (например, commands-поток шайбы при hotkey-записи клиента) для старта/стопа игнорируются.

Пример работы с событиями:
```rust
match ev {
  AsrEvent::Commit { words } => {
      self.committed.extend(words.clone());
      // слова также попадают в окно матчера (in_commit=true)
      if let Some(m) = matcher.confirm_from_commit(&self.committed_recent(), kind_expected) { ... }
  }
  AsrEvent::Partial { open, tail } => {
      let draft: Vec<Word> = open.into_iter().chain(tail).collect();
      if let Some(m) = matcher.candidate_from_partial(&draft, &self.committed_recent()) { ... }
  }
  AsrEvent::Eou { at_s, p } => { self.last_eou = Some((at_s, p)); }
  AsrEvent::Replace { words } => { /* при finish/параграфах: заменить committed на words */ }
}
```

### 4.2 Состояние диктовки

Серверный `DictationManager` (одна активная запись; финализации предыдущих промптов идут в фоне):

```rust
pub enum DictationState { Idle, Listening, Recording, Processing }

pub struct DictationManager {
    pub state: DictationState,
    pub current: Option<ActiveDictation>,      // активная запись (одна)
    pub finalizing: Vec<FinalizeJob>,           // фоновые финализации (≤ max_background_finalizations)
    pub recording_started_at_ms: u64,
    pub pending_tail_deadline: Option<Instant>, // для button override tail grace
}
pub struct ActiveDictation {
    pub prompt_id: PromptId,
    pub target: RecordingTarget,       // зафиксирован на старте (client_id, zone, source)
    pub source: SourceKey,
    pub stream_id: StreamId,
    pub activation: Activation,
    pub language: Language,
    pub record_start_sample: u64,
    pub record_end_sample: Option<u64>,
    pub commands: CommandTrimSpan,     // для режима commands: границы команды
    pub live_words: Vec<TimedWord>,    // для fallback
    pub started_by: TriggerKind,       // CommandPhrase | Button | Hotkey
}
```

Переходы:
- **Idle → Listening**: сервер выбрал источник с включённым режимом команд и запросил захват (только по `capture.start` клиенту или шайбе; самостоятельный commands-поток от шайбы не принимается — инвариант 1 протокола). `live_asr` создан; broadcast `state(listening)`.
- **Idle/Listening → Recording**:
  - команда «начало промпта» подтверждена в `Commands`-потоке (см. §4.3 для границ);
  - либо локальный триггер кнопки/хоткея: свежий поток `audio.begin activation=button|hotkey` (или `button` `tap`/`down` в активном commands-потоке). Цель такой записи — триггер (one-shot): `snapshot_for_recording(trigger)` (server/04 §3.5).
  Создаётся `ActiveDictation` (prompt_id, target snapshotted из `TargetManager::snapshot_for_recording()`), broadcast `state(recording)`, `recording.started` клиентам (с `archive_upload_requested` для клиентских источников? для всех клиентов — да, чтобы целевой клиент мог загрузить свой архив, если он был источником; в сообщении указаны target_client_id/source; целевой клиент загружает только если он же источник микширования? Контракт: клиент загружает архив, если он захватывал микрофон для этого промпта (source_kind=mac_mic/win_mic и source_id=этот клиент); шайба архив строит сервер).
- **Recording → Processing**: стоп-триггер:
  - команда «конец промпта» подтверждена → `record_end_sample = start первого слова стоп-фразы - end_guard_ms*16`, обрезка;
  - повторный `button tap` / `button up` в активном потоке / `audio.end` для button/hotkey потока → конец записи по правилам tail grace (см. §4.4);
  - `cancel`/Esc → отмена (см. ниже; `cancel` с `prompt_id=null` отменяет текущий активный промпт хаба независимо от источника);
  - лимит `max_prompt_ms` или `auto_stop_on_silence_ms` → принудительный конец (truncated=true / warning);
  - пропажа источника: после `resume_grace_ms` без возобновления → `source_lost`, финализация с `truncated=true` (§4.5).
  Запись вырезается из `RecordingBuffer` по `[record_start, record_end]`; создаётся job финального прохода (высокий приоритет). Broadcast `state(processing)`.
- **Processing → Listening** (если commands-поток остаётся активным и сервер всё ещё хочет слушать) или **Idle**; после финализации — broadcast `state(...)`, `recording.finalized`, `text` (через Delivery), обновление БД/архива.
- **Новая запись во время финализации**: `DictationManager` держит `current` (одна активная запись) и `finalizing` (до `max_background_finalizations` = 2 фоновых финализаций). Триггер, пришедший пока предыдущий промпт финализируется, принимается: создаётся новый `ActiveDictation`/`RecordingBuffer` на своём потоке, состояние хаба снова `recording` (приоритет над `processing`; в `state` дополнительно `finalizing=N`); сверх лимита — `error conflict`.
- Отмена (`cancel`): запись прекращается, промпт помечается `cancelled`, аудио не доставляется и не сохраняется в архив по умолчанию (сохранять только метаданные запись в БД со статусом cancelled и пустым аудио; или вообще не создавать промпт — выбрать: создаём промпт со статусом `cancelled`, без транскрипта/аудио; Hermes по умолчанию видит только ready). В режиме commands поток продолжает слушаться (state=Listening); в button/hotkey — поток закрывается источником/сервером.

### 4.3 Обрезка аудио по командам

Дано: слово фразы в координатах ASR-сессии (`start_s`, `end_s`) → переводим в глобальный сэмпл потока: `sample = asr_session_base_sample + round(sec * 16000)` (`asr_session_base_sample` — `first_sample` первого кадра, отданного этой ASR-сессии; см. `server/02` §3.2).

- Старт записи (команда «начало промпта»):
  `raw_start = global_sample(last_word.end_s) + start_guard_ms*16`;
  `record_start = clamp(raw_start, stream_base, current_sample)`.
  Если `record_start` раньше начала кольца/буфера (отставание ASR > ring) → берём начало кольца, ставим `trim_truncated_start=true` (предупреждение), чтобы не потерять промпт.
  Всё, что было до `record_start`, в промпт не входит. Слова до команды в fallback-текст не входят (по таймлайну < record_start).
- Стоп записи (команда «конец промпта»):
  `raw_end = global_sample(first_word.start_s) - end_guard_ms*16`;
  `record_end = clamp(raw_end, record_start, current_sample)`.
  Слова стоп-фразы и после неё не входят; аудио после `record_end` отбрасывается (даже если поток продолжается).
- Если старт и стоп в одном событии и `record_end <= record_start` → промпт слишком короткий (< min_prompt_ms) → отмена без доставки.
- Guard-значения из конфига (`start_guard_ms=50`, `end_guard_ms=30`); при неточных partial-таймстампах допускается увеличить guard; проверить на реальных записях, что начало первого слова промпта не срезается.

### 4.4 Кнопочный / хоткейный режим и pre-roll

**Свежий поток (шайба проснулась кнопкой / клиент нажал хоткей при отсутствии commands-потока):**
- Источник шлёт `audio.begin activation="button"|"hotkey"` и сразу кадры; первые кадры могут быть pre-roll (флаг `PRE_ROLL`), таймлайн начинается с 0.
- Сервер создаёт запись с `record_start_sample = first_sample потока` (включая pre-roll); цель — триггер (one-shot). Стоп:
  - клиент: `audio.end reason=hotkey_released` (поток закончен) → `record_end = last_sample_end потока`.
  - шайба: `audio.end reason=button_released` (после второго `tap`/`up`) → аналогично; сервер может подождать 100 мс после последнего кадра (если кадры ещё в пути — `tail_grace_ms=150`, затем финализировать по последнему полученному сэмплу).
- В этом режиме команды не парсятся; если пользователь произнёс «конец промпта» — это просто текст промпта.

**Override в активном commands-потоке (кнопка на шайбе или хоткей клиента при уже идущем `capture.start`):**
- Старт: `button {action:"tap"}` (toggle: записи нет) или `button {action:"down"}` (hold) — см. `protocol/03` §1.6a; клиент шлёт тот же тип сообщения. Сервер запоминает `trigger_sample = timeline.last_sample_end` (последний полученный сэмпл; фактическое нажатие было чуть раньше, но pre-roll покрывает) и `press_id`.
- `record_start = max(0, trigger_sample - pre_roll_ms_puck_or_client*16)`; аудио берётся из кольца потока (последние pre_roll мс) и далее из новых кадров; запись идёт в `RecordingBuffer` параллельно с продолжением commands-потока. Команды во время override-записи не парсятся.
- Стоп: повторный `tap` либо `up` с тем же `press_id` (для клиента в `both` — двойной тап шлёт `tap`; у шайбы на USB кнопка запись не запускает, на батарее toggle): `trigger_up_sample = timeline.last_sample_end`; `record_end = trigger_up_sample + tail_grace_ms*16` — сервер ждёт, пока таймлайн потока дойдёт до этой отметки (продолжая принимать кадры), затем обрезает и финализирует. Если поток оборвался раньше — `source_lost` с grace (§4.5), затем финализация по последнему сэмплу (`truncated=true`).
- После финализации override сервер возвращается в Listening на том же потоке (если источник всё ещё выбран активным и commands включены).
- Если в момент override пришёл `audio.end`/сон шайбы — запись финализируется по последнему сэмплу; поток закрывается.

**Pre-roll для свежего потока шайбы:** шайба кладёт в начало потока до `pre_roll_ms_puck` (1000 мс) из PSRAM-кольца; сервер включает их в запись (флаги `PRE_ROLL` информативны). Для клиентов pre-roll 250 мс из локального кольца клиента (клиент буферизует постоянно последние 250 мс микрофона в памяти, даже когда не стримит; при хоткее отправляет их первыми кадрами с флагом `PRE_ROLL`). Начало промпта при PTT = pre-roll + речь; лишняя тишина в начале допустима (TinyASR/VAD игнорирует; при желании позже авто-тримминг тишины по VAD, но не в MVP — кроме случая `min_prompt_ms`/пустая речь).

### 4.5 Автостоп и защита

- `max_prompt_ms` (5 мин): при достижении — принудительный стоп (`recording_too_long`, статус ready если есть текст, `truncated=true`), запись обрезается до лимита; поток commands продолжает слушаться.
- `auto_stop_on_silence_ms` (30 с) в режиме команд: если запись активна и после последнего речевого события (`commit`/`partial` с словами или `eou`) прошло > 30 с без новых слов → стоп; `record_end` = последний речевой сэмпл + 500 мс (хвост), статус ready без ошибки (warning `auto_stop_silence`), затем возврат в Listening. В кнопочном/хоткейном режиме молчание не останавливает запись (пользователь сам отпускает кнопку/хоткей).
- Пропажа источника во время записи (WS оборван, `audio.end` не пришёл): запись переходит в `source_lost` (промпт остаётся `recording`, `state.source_lost=true`) и сервер ждёт возобновления `resume_grace_ms` (шайба `source_lost_grace_ms_puck` = 90 с — буфер дозагрузки 60 с + реконнект; клиенты `source_lost_grace_ms_client` = 10 с). При `audio.begin {resume_of_stream_id}` запись продолжается (кадры приклеиваются по таймлайну, вставка тишины по §2); по истечении grace — финализация по последнему сэмплу с `truncated=true`, `error_code="source_lost"` (текст всё равно пытаемся получить).
- Пустая/слишком короткая запись: если длительность < `min_prompt_ms` (150 мс) или нет речи по VAD/пику (`silence_peak_dbfs=-55` в audio) и нет слов live — промпт (строка уже создана при старте записи) помечается `cancelled` с `error_code="empty_audio"`, аудио не сохраняется, текст не доставляется; `recording.finalized {status:"cancelled"}` шлётся всем клиентам и шайбе обязательно (клиент-источник по нему освобождает временный архив). Hermes видит только ready.

## 5. Live ASR в потоке

- Для `activation=commands` сервер создаёт `LiveAsrHandle` сразу после `audio.begin` (или после `capture.start`): `AsrEngine::open_stream(StreamOptions { language, beam: cfg.asr.stream_beam (0), low_cpu, context })`.
- Каждый моно-фрагмент (20 мс) отправляется в сессию; события парсятся и обрабатываются (`CommandsDetector`, `live_words`). Не отправлять в ASR тишину? Можно отправлять всё — движок имеет VAD; CPU при continuous ~единицы % ядра. (Оптимизация позже: gate по уровню/RMS с pre-roll, но контекст команд требует слышать речь с начала — проще стримить всё.)
- Для `activation=button|hotkey` live-сессию можно не создавать (финальный проход даст текст после стопа; превью не нужно) — меньше CPU. Но для живого превью на экране шайбы/клиента (опция) можно создавать live-сессию и с PTT-потоком, передавая те же события; решение MVP: создавать live-сессию только если включён `preview_enabled=true` (по умолчанию для шайбы/клиентов — показывать `preview` по возможности; CPU позволяет). Чтобы упростить MVP: создавать live-сессию и для PTT тоже (единый пайплайн), а финальный текст всегда из второго прохода. Тогда `partial`/`preview` доступны во всех режимах и fallback-текст есть всегда. CPU: 1 поток на запись + 1 commands-поток максимум (2 сессии) укладывается в бюджет. Принять это решение.
- При ротации сессии (`server/02` §3.2) `LiveAsrHandle` пересоздаётся прозрачно; окно командного матчера очищается; `live_words` сохраняются с глобальными сэмплами.
- Превью: сервер собирает `committed_words` (в записи — только слова с таймстампом ≥ record_start, за вычетом командных фраз) + `partial` и шлёт `preview` целевым клиентам/шайбе ≤ 5 Гц (для шайбы ≤ 2 Гц). Для `activation=commands` до старта записи превью не нужно (или показывать «Слушаю…»).

## 6. Финализация промпта

```rust
pub struct PromptFinalizer {
    pub db: Arc<Db>, pub archive: Arc<ArchiveManager>, pub asr: Arc<AsrService>,
    pub delivery: Arc<Delivery>, pub hub: Arc<Hub>, pub cfg: Arc<Config>,
}
impl PromptFinalizer {
    pub async fn finalize(&self, active: ActiveDictation, audio: FinalAudio) -> Result<FinalizedPrompt>;
}
pub struct FinalAudio {
    pub mono_16k: Vec<f32>,            // обрезанный промпт (для второго прохода)
    pub raw_stereo_16k: Option<Vec<i16>>, // шайба: исходный stereo обрезанного диапазона
    pub duration_ms: u64,
    pub discontinuities: Vec<SampleRange>,
    pub trim_warnings: Vec<String>,
}
```
Шаги `finalize` (асинхронно, с таймаутами):
1. Проверить длительность/тишину (см. §4.5). Если пусто — пометить промпт `cancelled` (`empty_audio`) и отправить `recording.finalized {status:"cancelled"}` всем.
2. Сохранить аудио:
   - создать папку `audio/prompts/<prompt_id>/`;
   - `asr_mono.wav` (16 кГц моно PCM16) если `keep_asr_audio`;
    - канонический архив из потока: шайба — `archive.flac` stereo 16 кГц PCM16 из `raw_stereo_16k`; клиент — `archive.flac` mono 16 кГц из моно (fallback; будет заменён, когда клиент после `recording.finalized` загрузит оригинал через PUT — upload принимается только для `ready`).
   - Запись файлов атомарная (`tmp` + rename), `sha256` считать при записи.
3. Запустить второй проход TinyASR: `asr.transcribe_file(mono_16k, FileOptions { language, beam: max(1, cfg.asr.final_beam=4), context })`. Ожидать с таймаутом; при ошибке/таймауте — fallback на live-текст (`extract_live_text` по `live_words` в диапазоне `[record_start, record_end]`, исключая слова командных фраз). Если и его нет — промпт `failed` (аудио сохранено).
4. Записать в БД одной транзакцией: `prompts` (status ready, duration, source, target, activation, language, archive meta, asr meta, delivery_status pending) и `transcripts` (text, words_json, model, language, source final_pass|live_fallback) + FTS-индекс.
5. Отправить `recording.finalized` всем клиентам и шайбе (всегда, включая `cancelled`/`failed`), затем `text` целевому клиенту (если онлайн); доставка/ack обрабатывается `Delivery`. Для офлайн цели: `text` не доставляется, `delivery_status="failed"`, `delivery_error="target_offline"`; промпт остаётся доступен через API. Повторная доставка после реконнекта не выполняется (D20): старые `text` не пересылаются, при офлайне цели — `failed target_offline`; промпт доступен через API/архив. См. `server/04` §4.
6. Broadcast `state` (Listening если поток команд активен, иначе Idle).
7. Освободить буферы записи, закрыть/оставить live-сессию по состоянию потока.

**Fallback `extract_live_text`:** собрать `live_words` (из `Commit` + финальный `Partial` на момент стопа) с глобальными сэмплами в диапазоне `[record_start, record_end]`, исключить слова, чьи интервалы попадают в командные фразы (старт/стоп), склеить в текст с пробелами/пунктуацией как в движке. Используется только при сбое финального прохода.

## 7. Ошибки пайплайна и граничные случаи

- `bad_frame`: кадр отброшен, счётчик; ≥3 подряд в потоке → закрыть поток с error `bad_frame` (источник получит `error`), финализировать запись если была.
- Кадр без `audio.begin` или второй `audio.begin` при активном потоке → `unexpected_message`; игнор кадра/сообщения.
- Смена языка во время активного commands-потока: сервер применяет к следующей ротации сессии (или пересоздаёт сессию в тишине), не сбрасывая поток; во время записи язык промпта не меняется.
- Смена цели во время записи: `target` зафиксирован в `ActiveDictation`; после финализации текст уходит зафиксированной цели, даже если текущая цель уже другая. UI показывает состояние записи с целью из `state`.
- Смена цели в Listening (без записи): сервер останавливает захват старого источника (`capture.stop`/ожидание) и запускает захват нового по правилам `routing/sources`; возможен короткий разрыв listening (≤ 1 с) — нормально. `capture.stop` никогда не шлётся потоку с активной записью — остановка откладывается до `recording.finalized`.
- Триггер во время финализации предыдущего промпта: принимается сразу (новый `ActiveDictation`/`RecordingBuffer`), финальный проход предыдущего идёт параллельно (≤ `max_background_finalizations` = 2; сверх — `error conflict`, источник показывает «занято»). Снимок состояния: `recording` имеет приоритет над `processing` (в `state` дополнительно `finalizing=true`).
- Отмена во время processing невозможна (промпт уже сохранён) → `cancel` игнорируется/`conflict`.
- Разрыв потока во время записи: `source_lost` с ожиданием resume до `resume_grace_ms`, затем финализация с `truncated=true`/`source_lost`.
- Переполнение `RecordingBuffer`: стоп по лимиту; не паниковать.
- Проверка задержек: измерять `record_end` → `text` для типичных промптов; логировать p50/p95 в статусе (rolling).

## 8. Тесты пайплайна

- Юнит: CommandMatcher (варианты фраз, пунктуация, регистр, ё/е, Левенштейн, фраза в середине, фраза в partial двумя обновлениями, ложное «промпт» без «начало»); обрезка по таймстемпам/guard; кольцо/таймлайн; BF (сумма, задержки, границы кадров); RecordingBuffer лимиты.
- Интеграция с MockAsrStream: сценарии «команды старт/стоп в partial/commit», «кнопка в commands-потоке», «hotkey свежий поток», «cancel», «auto_stop_silence», «max_prompt», «discontinuity», «source_lost → resume в пределах grace / финализация после grace», «триггер во время фоновой финализации», «стоп-фраза из параллельного commands-потока не обрывает hotkey-запись».
- Интеграция с реальной моделью: WAV-фикстуры → полный цикл до текста; проверить обрезку так, чтобы слова команд не попадали в финальный текст.
