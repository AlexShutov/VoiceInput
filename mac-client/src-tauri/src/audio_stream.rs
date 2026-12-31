use std::collections::VecDeque;

use voiceinput_protocol::audio::{encode_frame, AudioFrameHeader};
use voiceinput_protocol::{SAMPLES_PER_FRAME, SAMPLE_RATE_HZ};

pub const FLAG_FIRST: u8 = 0x01;
pub const FLAG_DISCONTINUITY: u8 = 0x02;
pub const FLAG_PRE_ROLL: u8 = 0x04;
pub const FLAG_LAST: u8 = 0x08;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameInfo {
    pub seq: u32,
    pub first_sample: u64,
    pub flags: u8,
    pub samples: usize,
}

impl FrameInfo {
    pub fn pre_roll(&self) -> bool {
        self.flags & FLAG_PRE_ROLL != 0
    }

    pub fn first(&self) -> bool {
        self.flags & FLAG_FIRST != 0
    }

    pub fn last(&self) -> bool {
        self.flags & FLAG_LAST != 0
    }

    pub fn discontinuity(&self) -> bool {
        self.flags & FLAG_DISCONTINUITY != 0
    }
}

#[derive(Debug, Clone)]
pub struct EncodedFrame {
    pub info: FrameInfo,
    pub bytes: Vec<u8>,
}

/// Кольцо pre-roll: последние `pre_roll_ms` моно-сэмплов 16 кГц (i16).
#[derive(Debug, Clone)]
pub struct PreRollRing {
    buf: VecDeque<i16>,
    capacity: usize,
}

impl PreRollRing {
    pub fn new(pre_roll_ms: u32) -> Self {
        let capacity = (u64::from(pre_roll_ms) * u64::from(SAMPLE_RATE_HZ) / 1000) as usize;
        Self {
            buf: VecDeque::with_capacity(capacity),
            capacity,
        }
    }

    pub fn capacity(&self) -> usize {
        self.capacity
    }

    pub fn len(&self) -> usize {
        self.buf.len()
    }

    pub fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }

    pub fn clear(&mut self) {
        self.buf.clear();
    }

    pub fn push(&mut self, samples: &[i16]) {
        if self.capacity == 0 {
            return;
        }
        for &s in samples {
            if self.buf.len() == self.capacity {
                self.buf.pop_front();
            }
            self.buf.push_back(s);
        }
    }

    pub fn snapshot(&self) -> Vec<i16> {
        self.buf.iter().copied().collect()
    }

    /// Хвост кольца, выровненный по целым кадрам 320 сэмплов (старые сэмплы отбрасываются).
    pub fn tail_aligned(&self) -> Vec<i16> {
        let usable = (self.buf.len() / SAMPLES_PER_FRAME) * SAMPLES_PER_FRAME;
        if usable == 0 {
            return Vec::new();
        }
        let skip = self.buf.len() - usable;
        self.buf.iter().skip(skip).copied().collect()
    }
}

/// Собирает поток 16 кГц моно i16 в кадры по 320 сэмплов с заголовком протокола.
#[derive(Debug, Clone)]
pub struct FrameBuilder {
    seq: u32,
    pending: Vec<i16>,
    first_pending: bool,
    discontinuity_pending: bool,
    pre_roll_frames_left: u32,
    frames_emitted: u64,
}

impl FrameBuilder {
    pub fn new() -> Self {
        Self {
            seq: 0,
            pending: Vec::with_capacity(SAMPLES_PER_FRAME),
            first_pending: true,
            discontinuity_pending: false,
            pre_roll_frames_left: 0,
            frames_emitted: 0,
        }
    }

    pub fn frames_emitted(&self) -> u64 {
        self.frames_emitted
    }

    pub fn pending_len(&self) -> usize {
        self.pending.len()
    }

    pub fn note_discontinuity(&mut self) {
        self.discontinuity_pending = true;
    }

    /// Вставить pre-roll перед началом потока. Длина выравнивается вниз до 320 сэмплов.
    pub fn prime_pre_roll(&mut self, samples: &[i16]) {
        let usable = (samples.len() / SAMPLES_PER_FRAME) * SAMPLES_PER_FRAME;
        if usable == 0 {
            return;
        }
        self.pre_roll_frames_left = (usable / SAMPLES_PER_FRAME) as u32;
        self.pending.clear();
        self.pending
            .extend_from_slice(&samples[samples.len() - usable..]);
    }

    pub fn push(&mut self, samples: &[i16]) -> Vec<EncodedFrame> {
        self.pending.extend_from_slice(samples);
        let mut out = Vec::new();
        while self.pending.len() >= SAMPLES_PER_FRAME {
            let frame_samples: Vec<i16> = self.pending.drain(..SAMPLES_PER_FRAME).collect();
            out.push(self.emit_frame(frame_samples, 0));
        }
        out
    }

    /// Завершить поток: неполный остаток дополнить тишиной и пометить LAST.
    /// Полный остаток не отправляется повторно (audio.end закрывает поток).
    pub fn finish(&mut self) -> Option<EncodedFrame> {
        self.first_pending = false;
        self.discontinuity_pending = false;
        self.pre_roll_frames_left = 0;
        if self.pending.is_empty() {
            return None;
        }
        self.pending.resize(SAMPLES_PER_FRAME, 0);
        let frame_samples = std::mem::take(&mut self.pending);
        Some(self.emit_frame(frame_samples, FLAG_LAST))
    }

    fn emit_frame(&mut self, frame_samples: Vec<i16>, extra_flags: u8) -> EncodedFrame {
        let mut flags = extra_flags;
        if self.first_pending {
            flags |= FLAG_FIRST;
            self.first_pending = false;
        }
        if self.discontinuity_pending {
            flags |= FLAG_DISCONTINUITY;
            self.discontinuity_pending = false;
        }
        if self.pre_roll_frames_left > 0 {
            flags |= FLAG_PRE_ROLL;
            self.pre_roll_frames_left -= 1;
        }
        let seq = self.seq;
        self.seq = self.seq.wrapping_add(1);
        let first_sample = u64::from(seq) * SAMPLES_PER_FRAME as u64;
        let header = AudioFrameHeader {
            version: 1,
            channels: 1,
            flags,
            seq,
            first_sample,
        };
        let bytes = encode_frame(&header, &frame_samples);
        let info = FrameInfo {
            seq,
            first_sample,
            flags,
            samples: SAMPLES_PER_FRAME,
        };
        self.frames_emitted += 1;
        EncodedFrame { info, bytes }
    }

    /// Сбросить состояние для нового потока (seq=0, first_sample=0, FIRST на первом кадре).
    pub fn reset(&mut self) {
        self.seq = 0;
        self.pending.clear();
        self.first_pending = true;
        self.discontinuity_pending = false;
        self.pre_roll_frames_left = 0;
        self.frames_emitted = 0;
    }
}

impl Default for FrameBuilder {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use voiceinput_protocol::audio::{decode_frame, f32_to_s16le};

    #[test]
    fn pre_roll_ring_keeps_last_samples() {
        let mut ring = PreRollRing::new(250); // 4000 сэмплов
        assert_eq!(ring.capacity(), 4000);
        let samples: Vec<i16> = (0..5000).map(|i| i as i16).collect();
        ring.push(&samples);
        assert_eq!(ring.len(), 4000);
        let snap = ring.snapshot();
        assert_eq!(snap[0], 1000);
        assert_eq!(*snap.last().expect("last"), 4999);
    }

    #[test]
    fn pre_roll_tail_aligned_to_frames() {
        let mut ring = PreRollRing::new(250);
        ring.push(&vec![7i16; 4000]);
        let tail = ring.tail_aligned();
        assert_eq!(tail.len(), 12 * 320);
        assert!(tail.iter().all(|&s| s == 7));
    }

    #[test]
    fn pushes_exact_frames_and_headers() {
        let mut b = FrameBuilder::new();
        let first = b.push(&vec![1i16; 640]);
        assert_eq!(first.len(), 2);
        assert_eq!(first[0].info.seq, 0);
        assert_eq!(first[0].info.first_sample, 0);
        assert!(first[0].info.first());
        assert!(!first[0].info.discontinuity());
        assert_eq!(first[1].info.seq, 1);
        assert_eq!(first[1].info.first_sample, 320);
        assert!(!first[1].info.first());
        let decoded = decode_frame(&first[0].bytes).expect("decode");
        assert_eq!(decoded.0.seq, 0);
        assert_eq!(decoded.0.channels, 1);
        assert_eq!(decoded.0.first_sample, 0);
        assert_eq!(decoded.1.len(), 320);
        assert!(decoded.1.iter().all(|&s| s == 1));
    }

    #[test]
    fn partial_samples_accumulate_across_chunks() {
        let mut b = FrameBuilder::new();
        assert!(b.push(&[3i16; 100]).is_empty());
        assert_eq!(b.pending_len(), 100);
        let frames = b.push(&vec![3i16; 250]);
        assert_eq!(frames.len(), 1);
        assert_eq!(b.pending_len(), 30);
        assert_eq!(frames[0].info.seq, 0);
    }

    #[test]
    fn finish_pads_tail_with_silence_and_marks_last() {
        let mut b = FrameBuilder::new();
        b.push(&vec![9i16; 400]);
        let last = b.finish().expect("tail frame");
        assert!(last.info.last());
        assert_eq!(last.info.seq, 1);
        assert_eq!(last.info.first_sample, 320);
        let (_, pcm) = decode_frame(&last.bytes).expect("decode");
        assert_eq!(pcm.len(), 320);
        assert!(pcm[..80].iter().all(|&s| s == 9));
        assert!(pcm[80..].iter().all(|&s| s == 0));
        assert!(b.finish().is_none());
    }

    #[test]
    fn full_frames_finish_does_not_emit_extra() {
        let mut b = FrameBuilder::new();
        b.push(&vec![0i16; 320]);
        assert!(b.finish().is_none());
    }

    #[test]
    fn pre_roll_primed_frames_marked_and_timeline_continues() {
        let mut b = FrameBuilder::new();
        let pre = vec![5i16; 320 * 3 + 17]; // хвост выравнивается до 3 кадров
        b.prime_pre_roll(&pre);
        let frames = b.push(&vec![8i16; 320]);
        assert_eq!(frames.len(), 4);
        for f in &frames[..3] {
            assert!(f.info.pre_roll());
        }
        assert_eq!(frames[0].info.seq, 0);
        assert!(frames[0].info.first());
        assert_eq!(frames[2].info.first_sample, 640);
        assert!(!frames[3].info.pre_roll());
        assert_eq!(frames[3].info.seq, 3);
        assert_eq!(frames[3].info.first_sample, 960);
    }

    #[test]
    fn discontinuity_marks_next_frame() {
        let mut b = FrameBuilder::new();
        b.push(&vec![0i16; 320]);
        b.note_discontinuity();
        let frames = b.push(&vec![1i16; 320]);
        assert_eq!(frames.len(), 1);
        assert!(frames[0].info.discontinuity());
        let frames = b.push(&vec![1i16; 320]);
        assert!(!frames[0].info.discontinuity());
    }

    #[test]
    fn reset_restarts_timeline() {
        let mut b = FrameBuilder::new();
        b.push(&vec![0i16; 640]);
        b.reset();
        let frames = b.push(&vec![0i16; 320]);
        assert_eq!(frames[0].info.seq, 0);
        assert_eq!(frames[0].info.first_sample, 0);
        assert!(frames[0].info.first());
    }

    #[test]
    fn f32_to_i16_conversion_is_protocol_consistent() {
        let pcm = f32_to_s16le(&[0.0, 0.5, -0.5, 1.5, -1.5]);
        assert_eq!(pcm, vec![0, 16384, -16384, 32767, -32768]);
    }
}
