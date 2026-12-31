use rubato::{
    Resampler, SincFixedIn, SincInterpolationParameters, SincInterpolationType, WindowFunction,
};

use voiceinput_protocol::SAMPLE_RATE_HZ;

#[derive(Debug, Clone)]
pub struct ResamplerConfig {
    pub input_rate: u32,
    pub output_rate: u32,
    pub sinc_len: usize,
    pub f_cutoff: f32,
    pub oversampling_factor: usize,
}

impl ResamplerConfig {
    pub fn for_input(input_rate: u32) -> Self {
        Self {
            input_rate,
            output_rate: SAMPLE_RATE_HZ,
            sinc_len: 128,
            f_cutoff: 0.95,
            oversampling_factor: 128,
        }
    }

    pub fn chunk_size(&self) -> usize {
        // ~20 мс входного сигнала
        ((u64::from(self.input_rate) / 50).max(64)) as usize
    }
}

/// Потоковый band-limited ресемплер (rubato SincFixedIn, anti-alias FIR).
pub struct StreamResampler {
    inner: SincFixedIn<f32>,
    input_buf: Vec<f32>,
    chunk_size: usize,
    output_rate: u32,
    output_accum: Vec<f32>,
}

impl std::fmt::Debug for StreamResampler {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StreamResampler")
            .field("chunk_size", &self.chunk_size)
            .field("output_rate", &self.output_rate)
            .field("buffered", &self.input_buf.len())
            .finish()
    }
}

impl StreamResampler {
    pub fn new(input_rate: u32) -> Result<Self, String> {
        Self::with_config(&ResamplerConfig::for_input(input_rate))
    }

    pub fn with_config(cfg: &ResamplerConfig) -> Result<Self, String> {
        if cfg.input_rate == 0 || cfg.output_rate == 0 {
            return Err("нулевая частота дискретизации".to_string());
        }
        let ratio = f64::from(cfg.output_rate) / f64::from(cfg.input_rate);
        let params = SincInterpolationParameters {
            sinc_len: cfg.sinc_len,
            f_cutoff: cfg.f_cutoff,
            oversampling_factor: cfg.oversampling_factor,
            interpolation: SincInterpolationType::Cubic,
            window: WindowFunction::BlackmanHarris,
        };
        let chunk_size = cfg.chunk_size();
        let inner = SincFixedIn::<f32>::new(ratio, 1.1, params, chunk_size, 1)
            .map_err(|e| format!("rubato init: {e}"))?;
        Ok(Self {
            inner,
            input_buf: Vec::with_capacity(chunk_size * 2),
            chunk_size,
            output_rate: cfg.output_rate,
            output_accum: Vec::with_capacity(chunk_size),
        })
    }

    pub fn input_rate_hint(&self) -> usize {
        self.chunk_size
    }

    pub fn output_rate(&self) -> u32 {
        self.output_rate
    }

    /// Добавить моно-сэмплы нативной частоты; вернуть готовые ресемплированные сэмплы 16 кГц.
    pub fn push(&mut self, samples: &[f32]) -> Result<Vec<f32>, String> {
        self.input_buf.extend_from_slice(samples);
        let mut produced = Vec::new();
        while self.input_buf.len() >= self.chunk_size {
            let chunk: Vec<f32> = self.input_buf.drain(..self.chunk_size).collect();
            let waves_in = [chunk];
            let out = self
                .inner
                .process(&waves_in, None)
                .map_err(|e| format!("rubato process: {e}"))?;
            if let Some(channel) = out.first() {
                produced.extend_from_slice(channel);
            }
        }
        Ok(produced)
    }

    /// Вытолкнуть остаток буфера (дополняя нулями) при завершении потока.
    pub fn flush(&mut self) -> Result<Vec<f32>, String> {
        if self.input_buf.is_empty() {
            return Ok(Vec::new());
        }
        let mut wave_in = self.input_buf.clone();
        wave_in.resize(self.chunk_size, 0.0);
        let waves_in = [wave_in];
        let out = self
            .inner
            .process(&waves_in, None)
            .map_err(|e| format!("rubato flush: {e}"))?;
        self.input_buf.clear();
        Ok(out.into_iter().next().unwrap_or_default())
    }

    pub fn reset(&mut self) -> Result<(), String> {
        self.input_buf.clear();
        self.output_accum.clear();
        self.inner.reset();
        Ok(())
    }
}

/// Даунмикс интерливнутого стерео/многоканального потока в моно: усреднение каналов.
pub fn downmix_to_mono(interleaved: &[f32], channels: u16) -> Vec<f32> {
    let channels = usize::from(channels.max(1));
    if channels == 1 {
        return interleaved.to_vec();
    }
    let frames = interleaved.len() / channels;
    let mut out = Vec::with_capacity(frames);
    let inv = 1.0 / channels as f32;
    for frame in 0..frames {
        let base = frame * channels;
        let sum: f32 = interleaved[base..base + channels].iter().sum();
        out.push(sum * inv);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(rate: u32, freq: f32, seconds: f32, amp: f32) -> Vec<f32> {
        let n = (rate as f32 * seconds) as usize;
        (0..n)
            .map(|i| {
                let t = i as f32 / rate as f32;
                amp * (2.0 * std::f32::consts::PI * freq * t).sin()
            })
            .collect()
    }

    fn rms(samples: &[f32]) -> f32 {
        if samples.is_empty() {
            return 0.0;
        }
        let sum: f32 = samples.iter().map(|s| s * s).sum();
        (sum / samples.len() as f32).sqrt()
    }

    fn resample_all(input_rate: u32, input: &[f32]) -> Vec<f32> {
        let mut r = StreamResampler::new(input_rate).expect("resampler");
        r.push(input).expect("push")
    }

    #[test]
    fn sine_1k_preserved_at_16k() {
        let out = resample_all(48_000, &sine(48_000, 1000.0, 1.0, 0.8));
        assert!(
            out.len() > 15_000 && out.len() < 17_000,
            "len={}",
            out.len()
        );
        let steady = &out[2000..12_000];
        let amplitude = rms(steady) * std::f32::consts::SQRT_2;
        assert!((amplitude - 0.8).abs() < 0.08, "amp={amplitude}");
        // частота по числу переходов через ноль
        let crossings = steady
            .windows(2)
            .filter(|w| (w[0] >= 0.0) != (w[1] >= 0.0))
            .count();
        let freq = crossings as f32 / 2.0 / (steady.len() as f32 / 16_000.0);
        assert!((freq - 1000.0).abs() < 40.0, "freq={freq}");
        assert!(out.iter().all(|s| s.abs() <= 1.0));
    }

    #[test]
    fn sine_4k_and_7k_preserved() {
        for freq in [4000.0f32, 7000.0] {
            let out = resample_all(48_000, &sine(48_000, freq, 1.0, 0.7));
            let steady = &out[2000..12_000];
            let amplitude = rms(steady) * std::f32::consts::SQRT_2;
            assert!(amplitude > 0.45, "freq={freq} amp={amplitude}");
        }
    }

    #[test]
    fn alias_12k_is_suppressed() {
        // 12 кГц выше Найквиста 16 кГц (8 кГц): без антиалиасинга превратилась бы в 4 кГц.
        let out = resample_all(48_000, &sine(48_000, 12_000.0, 1.0, 0.8));
        let steady = &out[2000..12_000];
        let amplitude = rms(steady) * std::f32::consts::SQRT_2;
        assert!(amplitude < 0.12, "alias amp={amplitude}");
    }

    #[test]
    fn mono_downmix_averages_channels() {
        let st = [1.0f32, 0.0, 0.5, 0.5, -1.0, 1.0];
        assert_eq!(downmix_to_mono(&st, 2), vec![0.5, 0.5, 0.0]);
        assert_eq!(downmix_to_mono(&[1.0, 2.0], 1), vec![1.0, 2.0]);
    }

    #[test]
    fn resampler_handles_odd_chunk_sizes() {
        let mut r = StreamResampler::new(48_000).expect("resampler");
        let mut out = Vec::new();
        for block in sine(48_000, 1000.0, 0.5, 0.6).chunks(333) {
            out.extend(r.push(block).expect("push"));
        }
        assert!(out.len() > 7_000 && out.len() < 9_000);
    }
}
