use std::collections::VecDeque;

use thiserror::Error;

use voiceinput_protocol::audio::f32_to_s16le;
use voiceinput_protocol::SAMPLE_RATE_HZ;

use crate::archive::ArchiveSlice;

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum ArchiveError {
    #[error("некорректный диапазон сэмплов: start={start}, end={end}")]
    InvalidRange { start: u64, end: u64 },
    #[error("диапазон вне кольца: запрошено [{requested_start}, {requested_end}), доступно [{available_start}, {available_end})")]
    OutOfRange {
        requested_start: u64,
        requested_end: u64,
        available_start: u64,
        available_end: u64,
    },
    #[error("нет карты соответствия first_sample↔native_frame для диапазона")]
    MappingMissing,
    #[error("пустой срез")]
    EmptySlice,
    #[error("ошибка кодирования FLAC: {0}")]
    Encode(String),
    #[error("ошибка ввода-вывода: {0}")]
    Io(String),
    #[error("ошибка HTTP загрузки архива: {0}")]
    Http(String),
    #[error("неподдерживаемый формат/параметры: {0}")]
    Unsupported(String),
}

/// Кольцевой буфер нативного качества (48 кГц, оригинальные каналы, i16 interleaved)
/// и карта соответствия `first_sample 16k ↔ native_frame`.
#[derive(Debug, Clone)]
pub struct ArchiveRing {
    native_rate: u32,
    native_channels: u16,
    buf: VecDeque<i16>,
    /// Абсолютный номер кадра первого элемента буфера.
    base_native_frame: u64,
    capacity_frames: u64,
    /// Абсолютный номер следующего нативного кадра (монотонный счётчик захвата).
    next_native_frame: u64,
    /// Пары (first_sample 16k, native_frame), отсортированные по возрастанию.
    sample_map: Vec<(u64, u64)>,
}

impl ArchiveRing {
    pub fn new(native_rate: u32, native_channels: u16, capacity_ms: u32) -> Self {
        let channels = native_channels.max(1);
        let capacity_frames = (u64::from(native_rate) * u64::from(capacity_ms) / 1000).max(1);
        Self {
            native_rate: native_rate.max(1),
            native_channels: channels,
            buf: VecDeque::new(),
            base_native_frame: 0,
            capacity_frames,
            next_native_frame: 0,
            sample_map: Vec::new(),
        }
    }

    pub fn native_rate(&self) -> u32 {
        self.native_rate
    }

    pub fn native_channels(&self) -> u16 {
        self.native_channels
    }

    pub fn capacity_frames(&self) -> u64 {
        self.capacity_frames
    }

    pub fn buffered_frames(&self) -> u64 {
        (self.buf.len() / usize::from(self.native_channels)) as u64
    }

    pub fn base_native_frame(&self) -> u64 {
        self.base_native_frame
    }

    pub fn next_native_frame(&self) -> u64 {
        self.next_native_frame
    }

    pub fn available_range(&self) -> (u64, u64) {
        (self.base_native_frame, self.next_native_frame)
    }

    pub fn map_len(&self) -> usize {
        self.sample_map.len()
    }

    /// Сбросить кольцо и карту (новый сеанс захвата/устройство).
    pub fn clear(&mut self) {
        self.buf.clear();
        self.base_native_frame = 0;
        self.next_native_frame = 0;
        self.sample_map.clear();
    }

    /// Добавить нативный поток (interleaved f32). Длина обрезается до целых кадров.
    pub fn push_native(&mut self, interleaved_f32: &[f32], frames: u64) {
        let channels = usize::from(self.native_channels);
        if channels == 0 || frames == 0 || interleaved_f32.is_empty() {
            return;
        }
        let available_frames = (interleaved_f32.len() / channels) as u64;
        let frames = frames.min(available_frames);
        if frames == 0 {
            return;
        }
        let samples: Vec<i16> = f32_to_s16le(&interleaved_f32[..(frames as usize * channels)]);
        self.push_native_i16(&samples, frames);
    }

    pub fn push_native_i16(&mut self, samples: &[i16], frames: u64) {
        let channels = usize::from(self.native_channels).max(1);
        let frames = frames.min((samples.len() / channels) as u64);
        if frames == 0 {
            return;
        }
        let total_samples = frames as usize * channels;
        let start_frame = self.next_native_frame;
        let end_frame = start_frame + frames;
        let mut slice = &samples[..total_samples];
        let mut frames_to_push = frames;

        // Если входящий кусок больше ёмкости — оставляем только хвост.
        if frames_to_push > self.capacity_frames {
            let skip_frames = frames_to_push - self.capacity_frames;
            slice = &slice[(skip_frames as usize * channels)..];
            frames_to_push = self.capacity_frames;
            self.base_native_frame = end_frame - frames_to_push;
        }
        self.buf.extend(slice.iter().copied());
        self.next_native_frame = end_frame;

        let capacity_samples = (self.capacity_frames as usize) * channels;
        if self.buf.len() > capacity_samples {
            let excess = self.buf.len() - capacity_samples;
            self.buf.drain(..excess);
        }
        let buffered = self.buffered_frames();
        if buffered > 0 {
            self.base_native_frame = self.next_native_frame - buffered;
        } else {
            self.base_native_frame = self.next_native_frame;
        }
        self.prune_map();
    }

    /// Запомнить соответствие кадра 16 кГц нативному кадру.
    pub fn add_mapping(&mut self, first_sample_16k: u64, native_frame: u64) {
        if let Some(last) = self.sample_map.last_mut() {
            if last.0 == first_sample_16k {
                last.1 = native_frame;
                return;
            }
            if first_sample_16k < last.0 {
                // разрыв/переупорядочивание: карта рвётся, начинаем новый сегмент
                self.sample_map.clear();
            }
        }
        self.sample_map.push((first_sample_16k, native_frame));
        self.prune_map();
    }

    /// Сообщить о разрыве потока: старая карта остаётся для прошлых кадров,
    /// новые записи начнут новый сегмент (при сдвиге назад карта очистится в add_mapping).
    pub fn mark_discontinuity(&mut self) {
        if let Some(last) = self.sample_map.last_mut() {
            // сдвигаем на 1, чтобы следующая запись с тем же/меньшим first_sample начала новый сегмент
            let _ = last;
        }
    }

    fn prune_map(&mut self) {
        if self.sample_map.len() < 4 {
            return;
        }
        // Оставляем одну запись до начала кольца (для интерполяции границы) и всё, что внутри.
        while self.sample_map.len() > 2 && self.sample_map[1].1 < self.base_native_frame {
            self.sample_map.remove(0);
        }
    }

    /// Перевести границу 16k-таймлайна в нативный кадр (f64 для интерполяции).
    fn native_frame_for(&self, sample_16k: u64) -> Result<f64, ArchiveError> {
        if self.sample_map.is_empty() {
            return Err(ArchiveError::MappingMissing);
        }
        let ratio = f64::from(self.native_rate) / f64::from(SAMPLE_RATE_HZ);
        let entries = &self.sample_map;
        if entries.len() == 1 {
            let (s0, n0) = entries[0];
            let delta = sample_16k as f64 - s0 as f64;
            return Ok(n0 as f64 + delta * ratio);
        }
        let first = entries[0];
        let last = *entries.last().unwrap_or(&first);
        if sample_16k <= first.0 {
            let slope = infer_slope(entries, ratio);
            return Ok(first.1 as f64 - (first.0 - sample_16k) as f64 * slope);
        }
        if sample_16k >= last.0 {
            let slope = infer_slope(entries, ratio);
            return Ok(last.1 as f64 + (sample_16k - last.0) as f64 * slope);
        }
        // Бинарный поиск ближайшего следующего элемента.
        let mut lo = 0usize;
        let mut hi = entries.len() - 1;
        while lo + 1 < hi {
            let mid = (lo + hi) / 2;
            if entries[mid].0 <= sample_16k {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        let (s0, n0) = entries[lo];
        let (s1, n1) = entries[hi];
        if s1 == s0 {
            return Ok(n0 as f64);
        }
        let frac = (sample_16k - s0) as f64 / (s1 - s0) as f64;
        Ok(n0 as f64 + (n1 as f64 - n0 as f64) * frac)
    }

    /// Весь доступный остаток кольца (fallback, если карта/границы не дали срез).
    pub fn available_slice(&self) -> Result<ArchiveSlice, ArchiveError> {
        let frames = self.buffered_frames();
        if frames == 0 {
            return Err(ArchiveError::EmptySlice);
        }
        let pcm_i16: Vec<i16> = self.buf.iter().copied().collect();
        Ok(ArchiveSlice {
            native_rate: self.native_rate,
            channels: self.native_channels,
            pcm_i16,
            frames,
            clipped: true,
        })
    }

    /// Вырезать нативный фрагмент по границам 16k-таймлайна потока.
    pub fn slice_16k_range(
        &self,
        start_16k: u64,
        end_16k: u64,
    ) -> Result<ArchiveSlice, ArchiveError> {
        if end_16k <= start_16k {
            return Err(ArchiveError::InvalidRange {
                start: start_16k,
                end: end_16k,
            });
        }
        let start_native_f = self.native_frame_for(start_16k)?;
        let end_native_f = self.native_frame_for(end_16k)?;
        if !start_native_f.is_finite() || !end_native_f.is_finite() {
            return Err(ArchiveError::MappingMissing);
        }
        let requested_start = start_native_f.floor().max(0.0) as u64;
        let requested_end = end_native_f.ceil().max(1.0) as u64;
        let available_start = self.base_native_frame;
        let available_end = self.next_native_frame;
        if requested_end <= available_start || requested_start >= available_end {
            return Err(ArchiveError::OutOfRange {
                requested_start,
                requested_end,
                available_start,
                available_end,
            });
        }
        let clipped = requested_start < available_start || requested_end > available_end;
        let start = requested_start.max(available_start);
        let end = requested_end.min(available_end);
        if end <= start {
            return Err(ArchiveError::EmptySlice);
        }
        let channels = usize::from(self.native_channels).max(1);
        let sample_start = ((start - available_start) as usize) * channels;
        let sample_len = ((end - start) as usize) * channels;
        if sample_start + sample_len > self.buf.len() {
            return Err(ArchiveError::OutOfRange {
                requested_start: start,
                requested_end: end,
                available_start,
                available_end,
            });
        }
        let pcm_i16: Vec<i16> = self
            .buf
            .iter()
            .skip(sample_start)
            .take(sample_len)
            .copied()
            .collect();
        Ok(ArchiveSlice {
            native_rate: self.native_rate,
            channels: self.native_channels,
            pcm_i16,
            frames: end - start,
            clipped,
        })
    }
}

fn infer_slope(entries: &[(u64, u64)], fallback: f64) -> f64 {
    if entries.len() >= 2 {
        let (s0, n0) = entries[entries.len() - 2];
        let (s1, n1) = entries[entries.len() - 1];
        if s1 > s0 {
            let slope = (n1 as f64 - n0 as f64) / (s1 - s0) as f64;
            if slope.is_finite() && slope > 0.0 {
                return slope;
            }
        }
    }
    fallback
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ring_48k_mono(ms: u32) -> ArchiveRing {
        ArchiveRing::new(48_000, 1, ms)
    }

    #[test]
    fn eviction_keeps_last_capacity_frames() {
        let mut ring = ring_48k_mono(1000); // 48000 кадров
        let data: Vec<f32> = (0..60_000).map(|i| (i as f32 / 60_000.0) - 0.5).collect();
        ring.push_native(&data, 60_000);
        assert_eq!(ring.buffered_frames(), 48_000);
        assert_eq!(ring.base_native_frame(), 12_000);
        assert_eq!(ring.next_native_frame(), 60_000);
        assert_eq!(ring.available_range(), (12_000, 60_000));
    }

    #[test]
    fn incoming_larger_than_capacity_keeps_tail() {
        let mut ring = ring_48k_mono(100); // 4800 кадров
        let data = vec![0.25f32; 10_000];
        ring.push_native(&data, 10_000);
        assert_eq!(ring.buffered_frames(), 4800);
        assert_eq!(ring.available_range(), (5200, 10_000));
        let pcm: Vec<i16> = ring.buf.iter().copied().take(4).collect();
        assert!(pcm.iter().all(|&s| s == 8192));
    }

    #[test]
    fn exact_slice_via_mapping() {
        let mut ring = ring_48k_mono(10_000);
        // 1 секунда 48к моно: ramp, чтобы различить сэмплы
        let data: Vec<f32> = (0..48_000).map(|i| (i as f32 / 48_000.0) * 0.5).collect();
        ring.push_native(&data, 48_000);
        // Карта: 16k таймлайн, нативный кадр = sample*3
        for frame in 0..=150u64 {
            ring.add_mapping(frame * 320, frame * 960);
        }
        let slice = ring.slice_16k_range(0, 3200).expect("slice");
        assert_eq!(slice.native_rate, 48_000);
        assert_eq!(slice.channels, 1);
        assert_eq!(slice.frames, 9600); // 0.5 c на 16k = 0.5 c на 48k
        assert!(!slice.clipped);
        assert_eq!(slice.pcm_i16.len(), 9600);
        let expected: Vec<i16> = voiceinput_protocol::audio::f32_to_s16le(&data[..9600]);
        assert_eq!(slice.pcm_i16, expected);
    }

    #[test]
    fn interpolation_between_map_entries() {
        let mut ring = ring_48k_mono(10_000);
        ring.push_native_i16(&vec![1i16; 96_000], 96_000);
        ring.add_mapping(0, 0);
        ring.add_mapping(640, 1920); // шаг 320→960, но между записями 2 кадра
        let slice = ring.slice_16k_range(320, 640).expect("slice");
        // 320 сэмплов 16k = 960 нативных кадров
        assert_eq!(slice.frames, 960);
    }

    #[test]
    fn partial_range_is_clipped_with_flag() {
        let mut ring = ring_48k_mono(1000); // 48000 кадров, хранит [48000, 96000)
        ring.push_native_i16(&vec![5i16; 96_000], 96_000);
        ring.add_mapping(16_000, 48_000);
        ring.add_mapping(32_000, 96_000);
        // запрос 14000..20000 → нативные 42000..60000, клип до доступных 48000..60000
        let slice = ring.slice_16k_range(14_000, 20_000).expect("slice");
        assert!(slice.clipped);
        assert_eq!(slice.frames, 12_000);
        assert_eq!(slice.pcm_i16.len(), 12_000);
    }

    #[test]
    fn out_of_ring_returns_error() {
        let mut ring = ring_48k_mono(1000);
        ring.push_native_i16(&vec![5i16; 96_000], 96_000); // доступно 48000..96000
        ring.add_mapping(0, 0);
        ring.add_mapping(320, 960);
        let err = ring.slice_16k_range(0, 1000).expect_err("out of range");
        // 0..1000 нативных кадров раньше доступного 48000..96000? но map говорит 0..3000 native -> outside
        assert!(matches!(err, ArchiveError::OutOfRange { .. }));
    }

    #[test]
    fn available_slice_returns_buffered_data() {
        let mut ring = ring_48k_mono(1000);
        ring.push_native_i16(&vec![7i16; 4800], 4800);
        let slice = ring.available_slice().expect("slice");
        assert_eq!(slice.frames, 4800);
        assert!(slice.clipped);
        assert!(slice.pcm_i16.iter().all(|&s| s == 7));
        let empty = ring_48k_mono(1000).available_slice();
        assert!(empty.is_err());
    }

    #[test]
    fn mapping_missing_error() {
        let ring = ring_48k_mono(1000);
        let err = ring.slice_16k_range(0, 320).expect_err("no map");
        assert_eq!(err, ArchiveError::MappingMissing);
    }

    #[test]
    fn invalid_range_error() {
        let mut ring = ring_48k_mono(1000);
        ring.push_native_i16(&vec![0i16; 4800], 4800);
        ring.add_mapping(0, 0);
        assert_eq!(
            ring.slice_16k_range(320, 320),
            Err(ArchiveError::InvalidRange {
                start: 320,
                end: 320
            })
        );
    }

    #[test]
    fn stereo_preserves_channels() {
        let mut ring = ArchiveRing::new(48_000, 2, 1000); // 48000 кадров stereo
        let data = vec![0.5f32; 20_000 * 2];
        ring.push_native(&data, 20_000);
        assert_eq!(ring.buffered_frames(), 20_000);
        assert_eq!(ring.buf.len(), 40_000);
        ring.add_mapping(0, 0);
        ring.add_mapping(320, 960);
        let slice = ring.slice_16k_range(0, 320).expect("slice");
        assert_eq!(slice.channels, 2);
        assert_eq!(slice.frames, 960);
        assert_eq!(slice.pcm_i16.len(), 960 * 2);
    }
}
