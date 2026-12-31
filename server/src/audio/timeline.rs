/// Audio stream timeline with gap/discontinuity rule:
/// `shift += g - min(g, max_gap_samples); position = first_sample - base_sample - shift`.
#[derive(Debug, Clone, Default)]
pub struct Timeline {
    base_sample: Option<u64>,
    shift: i64,
    last_frame_first_global: Option<u64>,
    last_frame_end_global: u64,
    last_pos_end: u64,
    prev_seq: Option<u32>,
    frame_count: u64,
    gaps: Vec<GapRecord>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GapRecord {
    pub global_first_sample: u64,
    pub pos: u64,
    pub gap_global: u64,
    pub silence_inserted: u64,
    pub discontinuity: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FramePos {
    pub pos: u64,
    pub end_pos: u64,
    /// whole frame overlapped previous timeline and should be skipped
    pub skip: bool,
    /// samples inserted before this frame (silence, capped by max gap)
    pub silence_before: u64,
    /// leading samples of the frame that overlap previous timeline (trim from payload)
    pub trimmed_lead: u64,
    pub discontinuity: bool,
    pub global_gap: u64,
    pub frame_len: u64,
}

impl Timeline {
    pub fn new() -> Self {
        Self::default()
    }

    /// Continue a timeline (resume after reconnect): keeps base/shift/positions and seq expectation.
    pub fn resumed_from(prev: &Timeline) -> Self {
        let mut t = prev.clone();
        // Keep discontinuity history bounded.
        if t.gaps.len() > 1024 {
            t.gaps.truncate(1024);
        }
        t
    }

    pub fn base_sample(&self) -> Option<u64> {
        self.base_sample
    }
    pub fn shift(&self) -> i64 {
        self.shift
    }
    pub fn last_pos_end(&self) -> u64 {
        self.last_pos_end
    }
    pub fn frame_count(&self) -> u64 {
        self.frame_count
    }
    pub fn gaps(&self) -> &[GapRecord] {
        &self.gaps
    }

    /// Process one frame's header/sample info and compute position in recording timeline.
    pub fn process(
        &mut self,
        first_sample: u64,
        seq: u32,
        flags: u8,
        samples_per_channel: usize,
        max_gap_samples: u64,
    ) -> FramePos {
        let len = samples_per_channel as u64;
        let discont_flag = flags & voiceinput_protocol::audio::FLAG_DISCONTINUITY != 0;
        let first = self.base_sample.is_none();
        if first {
            self.base_sample = Some(first_sample);
            self.shift = 0;
        }
        let seq_jump = self
            .prev_seq
            .map(|p| seq != p.wrapping_add(1))
            .unwrap_or(false);
        let discontinuity = !first && (discont_flag || seq_jump);

        let global_gap = if first {
            0
        } else {
            first_sample.saturating_sub(self.last_frame_end_global)
        };
        let s = global_gap.min(max_gap_samples);
        if !first {
            self.shift += (global_gap - s) as i64;
        }
        let base = self.base_sample.unwrap_or(first_sample);
        let pos_raw_i = first_sample as i128 - base as i128 - self.shift as i128;
        let pos_raw = if pos_raw_i < 0 { 0 } else { pos_raw_i as u64 };

        if first {
            let pos = 0u64;
            let end = pos + len;
            self.last_frame_first_global = Some(first_sample);
            self.last_frame_end_global = first_sample + len;
            self.last_pos_end = end;
            self.prev_seq = Some(seq);
            self.frame_count = 1;
            if discontinuity && self.gaps.len() < 1024 {
                self.gaps.push(GapRecord {
                    global_first_sample: first_sample,
                    pos,
                    gap_global: 0,
                    silence_inserted: 0,
                    discontinuity,
                });
            }
            return FramePos {
                pos,
                end_pos: end,
                skip: false,
                silence_before: 0,
                trimmed_lead: 0,
                discontinuity,
                global_gap: 0,
                frame_len: len,
            };
        }

        // Overlap (first_sample backward or gap negative): pos_raw may be behind last_pos_end.
        let overlap_lead = self.last_pos_end.saturating_sub(pos_raw);
        let (pos, trimmed_lead, skip) = if overlap_lead >= len {
            (self.last_pos_end, len, true)
        } else {
            (self.last_pos_end.max(pos_raw), overlap_lead, false)
        };
        let effective_len = len.saturating_sub(trimmed_lead);
        let end_pos = pos + effective_len;
        let silence_before = if overlap_lead > 0 { 0 } else { s };

        if !skip {
            self.last_frame_first_global = Some(first_sample);
            self.last_frame_end_global = self.last_frame_end_global.max(first_sample + len);
            self.last_pos_end = self.last_pos_end.max(end_pos);
            self.frame_count += 1;
        }
        self.prev_seq = Some(seq);
        if (discontinuity || global_gap > 0 || overlap_lead > 0) && !skip && self.gaps.len() < 1024
        {
            self.gaps.push(GapRecord {
                global_first_sample: first_sample,
                pos,
                gap_global: global_gap,
                silence_inserted: silence_before,
                discontinuity,
            });
        }
        FramePos {
            pos,
            end_pos,
            skip,
            silence_before,
            trimmed_lead,
            discontinuity,
            global_gap,
            frame_len: len,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use voiceinput_protocol::audio::{FLAG_DISCONTINUITY, FLAG_FIRST};

    const MAX_GAP: u64 = 32_000; // 2000 ms at 16 kHz

    #[test]
    fn continuous_timeline_no_shift() {
        let mut t = Timeline::new();
        let p1 = t.process(0, 0, FLAG_FIRST, 320, MAX_GAP);
        assert_eq!(p1.pos, 0);
        assert_eq!(p1.end_pos, 320);
        assert_eq!(p1.silence_before, 0);
        let p2 = t.process(320, 1, 0, 320, MAX_GAP);
        assert_eq!(p2.pos, 320);
        assert_eq!(p2.end_pos, 640);
        assert!(!p2.discontinuity);
        assert_eq!(t.shift(), 0);
    }

    #[test]
    fn gap_below_max_inserts_silence_without_shift() {
        let mut t = Timeline::new();
        t.process(0, 0, FLAG_FIRST, 320, MAX_GAP);
        // dropped frame: seq 2, gap 320 global samples
        let p = t.process(640, 2, FLAG_DISCONTINUITY, 320, MAX_GAP);
        assert_eq!(p.global_gap, 320);
        assert_eq!(p.silence_before, 320);
        assert_eq!(p.pos, 640);
        assert_eq!(t.shift(), 0);
        assert!(p.discontinuity);
    }

    #[test]
    fn gap_above_max_shifts_timeline() {
        let mut t = Timeline::new();
        t.process(0, 0, FLAG_FIRST, 320, MAX_GAP);
        // next frame starts at global 320 + 100_000
        let first = 320u64 + 100_000;
        let p = t.process(first, 1, 0, 320, MAX_GAP);
        assert_eq!(p.global_gap, 100_000);
        assert_eq!(p.silence_before, 32_000);
        // shift += 100000 - 32000 = 68000; pos = first - base - shift
        assert_eq!(t.shift(), 68_000);
        assert_eq!(p.pos, first - 68_000); // 32320
        assert_eq!(p.pos, 320 + 32_000);
        let p2 = t.process(first + 320, 2, 0, 320, MAX_GAP);
        assert_eq!(p2.pos, 320 + 32_000 + 320);
    }

    #[test]
    fn sequence_jump_marks_discontinuity() {
        let mut t = Timeline::new();
        t.process(0, 10, FLAG_FIRST, 320, MAX_GAP);
        let p = t.process(320, 12, 0, 320, MAX_GAP);
        assert!(p.discontinuity);
        assert_eq!(p.silence_before, 0);
        assert!(!p.skip);
    }

    #[test]
    fn backward_overlap_is_trimmed_or_skipped() {
        let mut t = Timeline::new();
        t.process(0, 0, FLAG_FIRST, 320, MAX_GAP);
        t.process(320, 1, 0, 320, MAX_GAP); // last_pos_end 640, global end 640
        // overlapping frame starting at 480 (160 samples overlap)
        let p = t.process(480, 2, 0, 320, MAX_GAP);
        assert!(!p.skip);
        assert_eq!(p.trimmed_lead, 160);
        assert_eq!(p.pos, 640);
        assert_eq!(p.end_pos, 640 + 160);
        // fully overlapped frame starting at 160
        let p_skip = t.process(160, 3, 0, 320, MAX_GAP);
        assert!(p_skip.skip);
    }

    #[test]
    fn resume_continues_positions() {
        let mut t = Timeline::new();
        t.process(0, 0, FLAG_FIRST, 320, MAX_GAP);
        t.process(320, 1, 0, 320, MAX_GAP);
        let mut r = Timeline::resumed_from(&t);
        let p = r.process(640, 2, FLAG_DISCONTINUITY, 320, MAX_GAP);
        assert_eq!(p.pos, 640);
        assert_eq!(r.last_pos_end(), 960);
    }
}
