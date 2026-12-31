use std::collections::VecDeque;

/// Pre-roll / rolling ring buffer in timeline coordinates.
#[derive(Debug, Clone)]
pub struct PcmRing {
    mono: VecDeque<f32>,
    stereo: Option<VecDeque<i16>>,
    stereo_channels: u8,
    first_pos: u64,
    capacity_mono_samples: usize,
}

impl PcmRing {
    pub fn new(capacity_mono_samples: usize, stereo_channels: u8) -> Self {
        Self {
            mono: VecDeque::with_capacity(capacity_mono_samples.min(65_536)),
            stereo: if stereo_channels > 0 {
                Some(VecDeque::new())
            } else {
                None
            },
            stereo_channels,
            first_pos: 0,
            capacity_mono_samples,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.mono.is_empty()
    }

    pub fn len(&self) -> usize {
        self.mono.len()
    }

    pub fn first_pos(&self) -> u64 {
        self.first_pos
    }

    pub fn end_pos(&self) -> u64 {
        self.first_pos + self.mono.len() as u64
    }

    fn evict(&mut self) {
        let cap = self.capacity_mono_samples;
        if self.mono.len() > cap {
            let drop = self.mono.len() - cap;
            self.mono.drain(..drop);
            self.first_pos += drop as u64;
            if let Some(st) = self.stereo.as_mut() {
                let ch = self.stereo_channels as usize;
                let drop_st = drop * ch;
                if st.len() > cap * ch {
                    st.drain(..drop_st.min(st.len()));
                }
            }
        }
    }

    /// Append contiguous samples at `pos` (must equal current end_pos when non-empty).
    pub fn push(&mut self, mono: &[f32], raw_stereo: Option<&[i16]>, pos: u64) {
        if self.mono.is_empty() {
            self.first_pos = pos;
        } else {
            debug_assert_eq!(pos, self.end_pos(), "PcmRing push must be contiguous");
        }
        self.mono.extend(mono.iter().copied());
        if let (Some(st), Some(raw)) = (self.stereo.as_mut(), raw_stereo) {
            st.extend(raw.iter().copied());
        } else if let Some(st) = self.stereo.as_mut() {
            // stereo ring requested but mono frame: fill silence for stereo ring sync
            st.extend(std::iter::repeat_n(
                0i16,
                mono.len() * self.stereo_channels as usize,
            ));
        }
        self.evict();
    }

    pub fn insert_silence(&mut self, samples: u64) {
        if samples == 0 || self.mono.is_empty() {
            return;
        }
        let pos = self.end_pos();
        let zeros = vec![0.0f32; samples as usize];
        let raw = if self.stereo.is_some() {
            Some(vec![0i16; samples as usize * self.stereo_channels as usize])
        } else {
            None
        };
        self.push(&zeros, raw.as_deref(), pos);
    }

    /// Copy samples in timeline range [start, end); clamps to available ring range.
    pub fn copy_range(&self, start: u64, end: u64) -> RingSlice {
        let first = self.first_pos;
        let last = self.end_pos().max(first);
        let req_start = start;
        let start_clamped = start.clamp(first, last);
        let end_clamped = end.clamp(start_clamped, last);
        let end_clamped = end_clamped.max(start_clamped);
        let from = (start_clamped - first) as usize;
        let to = (end_clamped - first) as usize;
        let mono: Vec<f32> = self.mono.range(from..to).copied().collect();
        let stereo = self.stereo.as_ref().map(|st| {
            let ch = self.stereo_channels as usize;
            let a = from * ch;
            let b = (to * ch).min(st.len());
            st.range(a..b).copied().collect::<Vec<i16>>()
        });
        RingSlice {
            mono,
            stereo,
            actual_start: if to > from {
                start_clamped
            } else {
                end_clamped
            },
            requested_start: req_start,
            truncated_start: start_clamped > req_start,
        }
    }
}

#[derive(Debug, Clone)]
pub struct RingSlice {
    pub mono: Vec<f32>,
    pub stereo: Option<Vec<i16>>,
    pub actual_start: u64,
    pub requested_start: u64,
    pub truncated_start: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_push_evict_and_copy() {
        let mut r = PcmRing::new(1000, 2);
        let mono = vec![0.5f32; 320];
        let stereo = vec![10i16; 640];
        r.push(&mono, Some(&stereo), 0);
        r.push(&mono, Some(&stereo), 320);
        assert_eq!(r.first_pos(), 0);
        assert_eq!(r.end_pos(), 640);
        let s = r.copy_range(320, 640);
        assert_eq!(s.mono.len(), 320);
        assert_eq!(s.stereo.as_ref().unwrap().len(), 640);
        assert!(!s.truncated_start);
        // push 5000 samples -> capacity 1000 evicts oldest
        for i in 0..5 {
            r.push(&vec![0.25; 1000], Some(&vec![3; 2000]), 640 + i * 1000);
        }
        assert_eq!(r.len(), 1000);
        assert_eq!(r.first_pos(), 640 + 5000 - 1000);
        let t = r.copy_range(0, 640);
        // requested start before ring -> truncated to ring first
        assert!(t.truncated_start);
        assert_eq!(t.actual_start, r.first_pos());
    }

    #[test]
    fn ring_insert_silence() {
        let mut r = PcmRing::new(1000, 0);
        r.push(&[1.0; 320], None, 0);
        r.insert_silence(320);
        assert_eq!(r.end_pos(), 640);
        let s = r.copy_range(320, 640);
        assert!(s.mono.iter().all(|v| *v == 0.0));
    }
}
