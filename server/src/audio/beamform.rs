use crate::config::BeamformConfig;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BeamformMode {
    SelectMic1,
    DelayAndSum,
    SelectBest,
}

/// Beamformer stereo (mic1=left, mic2=right) PCM16 -> mono f32.
#[derive(Debug, Clone)]
pub struct Beamformer {
    mode: BeamformMode,
    delay: f64,
}

impl Beamformer {
    pub fn from_config(cfg: &BeamformConfig) -> Self {
        let mode = match cfg.mode.as_str() {
            "delay_and_sum" => BeamformMode::DelayAndSum,
            "select_best" => BeamformMode::SelectBest,
            _ => BeamformMode::SelectMic1,
        };
        Self {
            mode,
            delay: cfg
                .delay_samples_mic1_to_mic2
                .clamp(-cfg.max_abs_delay_samples, cfg.max_abs_delay_samples),
        }
    }

    pub fn default_select_mic1() -> Self {
        Self {
            mode: BeamformMode::SelectMic1,
            delay: 0.0,
        }
    }

    pub fn mode(&self) -> BeamformMode {
        self.mode
    }

    /// Process interleaved stereo i16 frame into mono f32 samples (length = samples per channel).
    pub fn process_stereo_i16(&self, stereo: &[i16]) -> Vec<f32> {
        let frames = stereo.len() / 2;
        let mut out = Vec::with_capacity(frames);
        let m1 = |i: usize| stereo[i * 2] as f32 / 32768.0;
        let m2 = |i: usize| stereo[i * 2 + 1] as f32 / 32768.0;
        match self.mode {
            BeamformMode::SelectMic1 => {
                for i in 0..frames {
                    out.push(m1(i));
                }
            }
            BeamformMode::DelayAndSum => {
                let d = self.delay;
                for n in 0..frames {
                    // align mic2 which lags mic1 by d samples: x2[n + d]
                    let pos = n as f64 + d;
                    let i0 = pos.floor();
                    let frac = pos - i0;
                    let idx0 = i0.round() as isize;
                    let idx1 = idx0 + 1;
                    let sample_at = |idx: isize| -> f32 {
                        let i = idx.clamp(0, frames as isize - 1) as usize;
                        m2(i)
                    };
                    let x2 = sample_at(idx0) * (1.0 - frac as f32) + sample_at(idx1) * frac as f32;
                    out.push(0.5 * (m1(n) + x2));
                }
            }
            BeamformMode::SelectBest => {
                let energy = |mic: usize| -> f32 {
                    (0..frames)
                        .map(|i| {
                            let v = if mic == 0 { m1(i) } else { m2(i) };
                            v * v
                        })
                        .sum()
                };
                let use_mic2 = energy(1) > energy(0);
                for i in 0..frames {
                    out.push(if use_mic2 { m2(i) } else { m1(i) });
                }
            }
        }
        out
    }

    /// Convert mono PCM16 frame to f32.
    pub fn process_mono_i16(&self, mono: &[i16]) -> Vec<f32> {
        mono.iter().map(|&s| s as f32 / 32768.0).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn select_mic1_takes_left_channel() {
        let bf = Beamformer::default_select_mic1();
        let stereo: Vec<i16> = (0..640)
            .map(|i| if i % 2 == 0 { 16384 } else { -16384 })
            .collect();
        let mono = bf.process_stereo_i16(&stereo);
        assert_eq!(mono.len(), 320);
        assert!(mono.iter().all(|v| (*v - 0.5).abs() < 1e-4));
    }

    #[test]
    fn select_best_picks_louder_channel() {
        let cfg = BeamformConfig {
            mode: "select_best".into(),
            ..Default::default()
        };
        let bf = Beamformer::from_config(&cfg);
        let stereo: Vec<i16> = (0..640)
            .map(|i| if i % 2 == 0 { 100 } else { 10000 })
            .collect();
        let mono = bf.process_stereo_i16(&stereo);
        assert!(mono.iter().all(|v| (*v - 10000.0 / 32768.0).abs() < 1e-3));
    }

    #[test]
    fn delay_and_sum_averages() {
        let cfg = BeamformConfig {
            mode: "delay_and_sum".into(),
            delay_samples_mic1_to_mic2: 0.0,
            ..Default::default()
        };
        let bf = Beamformer::from_config(&cfg);
        let stereo: Vec<i16> = (0..640)
            .map(|i| if i % 2 == 0 { 10000 } else { 20000 })
            .collect();
        let mono = bf.process_stereo_i16(&stereo);
        assert!(mono.iter().all(|v| (*v - 15000.0 / 32768.0).abs() < 1e-3));
    }
}
