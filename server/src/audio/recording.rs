/// Recording buffer with capacity `max_samples = (max_prompt_ms + pre_roll_max_ms) * 16000`.
#[derive(Debug, Clone)]
pub struct RecordingBuffer {
    base_pos: u64,
    mono: Vec<f32>,
    stereo: Option<Vec<i16>>,
    stereo_channels: u8,
    max_samples: usize,
    discontinuities: Vec<u64>,
    truncated_tail: bool,
}

impl RecordingBuffer {
    pub fn new(base_pos: u64, max_samples: usize, stereo_channels: u8) -> Self {
        Self {
            base_pos,
            mono: Vec::with_capacity(max_samples.min(65_536)),
            stereo: if stereo_channels > 0 {
                Some(Vec::new())
            } else {
                None
            },
            stereo_channels,
            max_samples,
            discontinuities: Vec::new(),
            truncated_tail: false,
        }
    }

    /// Create from ring slice [start..ring.end], clamping to available and capacity.
    pub fn from_ring(
        ring: &crate::audio::ring::PcmRing,
        start: u64,
        max_samples: usize,
        stereo_channels: u8,
    ) -> (Self, u64, bool) {
        let slice = ring.copy_range(start, ring.end_pos());
        let mut buf = Self::new(slice.actual_start, max_samples, stereo_channels);
        let mut mono = slice.mono;
        let mut stereo = slice.stereo;
        if mono.len() > max_samples {
            mono.truncate(max_samples);
            if let Some(st) = stereo.as_mut() {
                st.truncate(max_samples * stereo_channels as usize);
            }
            buf.truncated_tail = true;
        }
        buf.mono = mono;
        buf.stereo = stereo.filter(|_| stereo_channels > 0);
        (buf, slice.actual_start, slice.truncated_start)
    }

    pub fn base_pos(&self) -> u64 {
        self.base_pos
    }

    pub fn len(&self) -> usize {
        self.mono.len()
    }

    pub fn is_empty(&self) -> bool {
        self.mono.is_empty()
    }

    pub fn end_pos(&self) -> u64 {
        self.base_pos + self.mono.len() as u64
    }

    pub fn is_full(&self) -> bool {
        self.mono.len() >= self.max_samples
    }

    pub fn max_samples(&self) -> usize {
        self.max_samples
    }

    pub fn truncated_tail(&self) -> bool {
        self.truncated_tail
    }

    pub fn discontinuities(&self) -> &[u64] {
        &self.discontinuities
    }

    pub fn mark_discontinuity(&mut self, pos: u64) {
        self.discontinuities.push(pos);
    }

    pub fn mark_truncated_tail(&mut self) {
        self.truncated_tail = true;
    }

    /// Append contiguous samples at pos (or silence fill if pos > end).
    pub fn append(&mut self, mono: &[f32], raw_stereo: Option<&[i16]>, pos: u64) {
        if self.mono.is_empty() && pos >= self.base_pos {
            // keep fixed base; fill gap if pos > base_pos
            let gap = (pos - self.base_pos) as usize;
            if gap > 0 && self.mono.len() + gap <= self.max_samples {
                self.append_silence(gap as u64);
            }
        }
        debug_assert_eq!(
            pos,
            self.end_pos(),
            "RecordingBuffer append must be contiguous"
        );
        let room = self.max_samples.saturating_sub(self.mono.len());
        if room == 0 {
            self.truncated_tail = true;
            return;
        }
        let take = mono.len().min(room);
        self.mono.extend_from_slice(&mono[..take]);
        if let (Some(st), Some(raw)) = (self.stereo.as_mut(), raw_stereo) {
            let st_take = (take * self.stereo_channels as usize).min(raw.len());
            st.extend_from_slice(&raw[..st_take]);
        } else if let Some(st) = self.stereo.as_mut() {
            st.extend(std::iter::repeat_n(
                0i16,
                take * self.stereo_channels as usize,
            ));
        }
        if take < mono.len() {
            self.truncated_tail = true;
        }
    }

    pub fn append_silence(&mut self, samples: u64) {
        let sample_usize = samples as usize;
        if sample_usize == 0 {
            return;
        }
        if self.mono.is_empty() {
            // leave base_pos fixed; silence from base
        }
        let room = self.max_samples.saturating_sub(self.mono.len());
        let take = sample_usize.min(room);
        self.mono.extend(std::iter::repeat_n(0.0f32, take));
        if let Some(st) = self.stereo.as_mut() {
            st.extend(std::iter::repeat_n(
                0i16,
                take * self.stereo_channels as usize,
            ));
        }
        if take < sample_usize {
            self.truncated_tail = true;
        }
    }

    /// Extract samples in absolute timeline range [start, end) clamped to buffer.
    /// Returns (mono, stereo, actual_start, actual_end, truncated_start).
    pub fn slice_range(&self, start: u64, end: u64) -> BufferSlice {
        let buf_start = self.base_pos;
        let buf_end = self.end_pos();
        let actual_start = start.max(buf_start);
        let actual_end = end.min(buf_end).max(actual_start);
        let from = (actual_start - buf_start) as usize;
        let to = (actual_end - buf_start) as usize;
        let mono = self.mono[from..to].to_vec();
        let stereo = self.stereo.as_ref().map(|st| {
            let ch = self.stereo_channels as usize;
            let a = (from * ch).min(st.len());
            let b = (to * ch).min(st.len());
            st[a..b].to_vec()
        });
        BufferSlice {
            mono,
            stereo: stereo.filter(|v| !v.is_empty()),
            actual_start,
            actual_end,
            truncated_start: actual_start > start,
        }
    }
}

#[derive(Debug, Clone)]
pub struct BufferSlice {
    pub mono: Vec<f32>,
    pub stereo: Option<Vec<i16>>,
    pub actual_start: u64,
    pub actual_end: u64,
    pub truncated_start: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::ring::PcmRing;

    #[test]
    fn buffer_from_ring_and_append() {
        let mut ring = PcmRing::new(480_000, 2);
        let mono: Vec<f32> = (0..320).map(|i| i as f32 / 320.0).collect();
        let stereo: Vec<i16> = (0..640).map(|i| i as i16).collect();
        ring.push(&mono, Some(&stereo), 0);
        ring.push(&mono, Some(&stereo), 320);
        let (mut buf, actual_start, trunc) = RecordingBuffer::from_ring(&ring, 100, 16000, 2);
        assert_eq!(actual_start, 100);
        assert!(!trunc);
        assert_eq!(buf.len(), 540);
        buf.append(&mono, Some(&stereo), 640);
        assert_eq!(buf.end_pos(), 960);
        assert!(!buf.truncated_tail());
        let s = buf.slice_range(320, 640);
        assert_eq!(s.mono.len(), 320);
        assert_eq!(s.actual_start, 320);
        assert_eq!(s.actual_end, 640);
    }

    #[test]
    fn buffer_capacity_marks_truncated() {
        let mut buf = RecordingBuffer::new(0, 640, 1);
        buf.append(&vec![0.1; 320], Some(&vec![0; 320]), 0);
        buf.append(&vec![0.2; 320], Some(&vec![0; 320]), 320);
        assert_eq!(buf.len(), 640);
        assert!(buf.is_full());
        assert!(!buf.truncated_tail());
        buf.append(&vec![0.3; 320], Some(&vec![0; 320]), 640);
        assert!(buf.truncated_tail());
        assert_eq!(buf.len(), 640);
    }

    #[test]
    fn buffer_truncates_start_when_ring_lost() {
        let mut ring = PcmRing::new(640, 1);
        for i in 0..5u64 {
            ring.push(
                &vec![(i as f32) * 0.1; 320],
                Some(&vec![1i16; 320]),
                i * 320,
            );
        }
        // ring holds last 640 samples: positions 960..1600
        let (buf, actual_start, trunc) = RecordingBuffer::from_ring(&ring, 100, 16000, 1);
        assert!(trunc);
        assert_eq!(actual_start, 960);
        assert_eq!(buf.len(), 640);
    }

    #[test]
    fn slice_clamps() {
        let mut buf = RecordingBuffer::new(100, 10000, 0);
        buf.append(&vec![1.0; 320], None, 100);
        let s = buf.slice_range(0, 1000);
        assert_eq!(s.actual_start, 100);
        assert_eq!(s.actual_end, 420);
        assert_eq!(s.mono.len(), 320);
        assert!(s.truncated_start);
    }
}
