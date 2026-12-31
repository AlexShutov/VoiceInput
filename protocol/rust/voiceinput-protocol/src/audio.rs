use crate::error::ProtocolError;
use crate::{
    AUDIO_HEADER_LEN, AUDIO_MAGIC, FRAME_MS, MAX_FRAME_BYTES, PROTOCOL_VERSION, SAMPLE_RATE_HZ,
    SAMPLES_PER_FRAME, Validate,
};

pub const FLAG_FIRST: u8 = 0x01;
pub const FLAG_DISCONTINUITY: u8 = 0x02;
pub const FLAG_PRE_ROLL: u8 = 0x04;
pub const FLAG_LAST: u8 = 0x08;
pub const KNOWN_FLAGS: u8 = FLAG_FIRST | FLAG_DISCONTINUITY | FLAG_PRE_ROLL | FLAG_LAST;

/// 20-byte binary audio frame header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AudioFrameHeader {
    pub version: u16,
    pub channels: u8,
    pub flags: u8,
    pub seq: u32,
    pub first_sample: u64,
}

impl AudioFrameHeader {
    pub const LEN: usize = AUDIO_HEADER_LEN;

    pub fn new(channels: u8, flags: u8, seq: u32, first_sample: u64) -> Self {
        Self {
            version: PROTOCOL_VERSION,
            channels,
            flags,
            seq,
            first_sample,
        }
    }

    pub fn encode(&self) -> [u8; AUDIO_HEADER_LEN] {
        let mut out = [0u8; AUDIO_HEADER_LEN];
        out[0..4].copy_from_slice(&AUDIO_MAGIC.to_le_bytes());
        out[4..6].copy_from_slice(&self.version.to_le_bytes());
        out[6] = self.channels;
        out[7] = self.flags;
        out[8..12].copy_from_slice(&self.seq.to_le_bytes());
        out[12..20].copy_from_slice(&self.first_sample.to_le_bytes());
        out
    }

    pub fn decode(buf: &[u8; AUDIO_HEADER_LEN]) -> Result<Self, ProtocolError> {
        let magic = u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]);
        if magic != AUDIO_MAGIC {
            return Err(ProtocolError::bad_frame(format!(
                "bad audio frame magic 0x{magic:08x}"
            )));
        }
        let version = u16::from_le_bytes([buf[4], buf[5]]);
        if version != PROTOCOL_VERSION {
            return Err(ProtocolError::bad_frame(format!(
                "unsupported audio frame version {version}"
            )));
        }
        let channels = buf[6];
        if !matches!(channels, 1 | 2) {
            return Err(ProtocolError::bad_frame(format!(
                "unsupported audio channels {channels}"
            )));
        }
        let flags = buf[7];
        let seq = u32::from_le_bytes([buf[8], buf[9], buf[10], buf[11]]);
        let first_sample = u64::from_le_bytes([
            buf[12], buf[13], buf[14], buf[15], buf[16], buf[17], buf[18], buf[19],
        ]);
        Ok(Self {
            version,
            channels,
            flags,
            seq,
            first_sample,
        })
    }

    pub fn has(&self, flag: u8) -> bool {
        self.flags & flag != 0
    }

    pub fn unknown_flags(&self) -> u8 {
        self.flags & !KNOWN_FLAGS
    }

    pub fn with_flag(mut self, flag: u8) -> Self {
        self.flags |= flag;
        self
    }
}

impl Validate for AudioFrameHeader {
    fn validate(&self) -> Result<(), ProtocolError> {
        if self.version != PROTOCOL_VERSION {
            return Err(ProtocolError::bad_frame(format!(
                "unsupported audio frame version {}",
                self.version
            )));
        }
        if !matches!(self.channels, 1 | 2) {
            return Err(ProtocolError::bad_frame(format!(
                "unsupported audio channels {}",
                self.channels
            )));
        }
        Ok(())
    }
}

/// Borrowed audio frame view (header + raw payload bytes).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AudioFrame<'a> {
    pub header: AudioFrameHeader,
    pub payload: &'a [u8],
}

impl<'a> AudioFrame<'a> {
    pub fn validate(&self) -> Result<(), ProtocolError> {
        self.header.validate()?;
        let ch = self.header.channels as usize;
        let bytes_per_sample_frame = ch * 2;
        if self.payload.is_empty() {
            return Err(ProtocolError::bad_frame("empty audio frame payload"));
        }
        if !self.payload.len().is_multiple_of(bytes_per_sample_frame) {
            return Err(ProtocolError::bad_frame(format!(
                "payload length {} is not a multiple of {} bytes (channels={ch})",
                self.payload.len(),
                bytes_per_sample_frame
            )));
        }
        let samples = self.payload.len() / bytes_per_sample_frame;
        if !samples.is_multiple_of(SAMPLES_PER_FRAME) {
            return Err(ProtocolError::bad_frame(format!(
                "frame samples {samples} is not a multiple of {SAMPLES_PER_FRAME}"
            )));
        }
        Ok(())
    }

    pub fn samples_per_channel(&self) -> usize {
        if self.header.channels == 0 {
            return 0;
        }
        self.payload.len() / (self.header.channels as usize * 2)
    }

    /// Decode payload bytes as interleaved i16 LE samples.
    pub fn pcm_i16(&self) -> Vec<i16> {
        self.payload
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| i16::from_le_bytes([c[0], c[1]]))
            .collect()
    }
}

/// Encode frame with interleaved PCM16 samples (LE).
pub fn encode_frame(header: &AudioFrameHeader, interleaved_s16le: &[i16]) -> Vec<u8> {
    let mut out = Vec::with_capacity(AUDIO_HEADER_LEN + interleaved_s16le.len() * 2);
    out.extend_from_slice(&header.encode());
    for s in interleaved_s16le {
        out.extend_from_slice(&s.to_le_bytes());
    }
    out
}

/// Decode full frame bytes into header and interleaved i16 samples.
pub fn decode_frame(bytes: &[u8]) -> Result<(AudioFrameHeader, Vec<i16>), ProtocolError> {
    if bytes.len() < AUDIO_HEADER_LEN {
        return Err(ProtocolError::bad_frame(format!(
            "audio frame too short: {} bytes",
            bytes.len()
        )));
    }
    let mut hbuf = [0u8; AUDIO_HEADER_LEN];
    hbuf.copy_from_slice(&bytes[..AUDIO_HEADER_LEN]);
    let header = AudioFrameHeader::decode(&hbuf)?;
    let frame = AudioFrame {
        header,
        payload: &bytes[AUDIO_HEADER_LEN..],
    };
    frame.validate()?;
    Ok((header, frame.pcm_i16()))
}

/// Validate raw frame bytes against header/payload rules and max frame size.
pub fn validate_frame_bytes(bytes: &[u8]) -> Result<(AudioFrameHeader, Vec<i16>), ProtocolError> {
    if bytes.len() > MAX_FRAME_BYTES {
        return Err(ProtocolError::new(
            crate::ErrorCode::PayloadTooLarge,
            format!(
                "audio frame {} bytes exceeds max {MAX_FRAME_BYTES}",
                bytes.len()
            ),
        ));
    }
    decode_frame(bytes)
}

/// Expected payload byte length for one 20 ms stereo/mono frame.
pub fn frame_payload_len(channels: u8) -> usize {
    SAMPLES_PER_FRAME * channels as usize * 2
}

/// Expected total frame byte size for one 20 ms frame.
pub fn frame_total_len(channels: u8) -> usize {
    AUDIO_HEADER_LEN + frame_payload_len(channels)
}

/// Convert interleaved PCM16 to f32 in [-1.0, 1.0) using `sample as f32 / 32768.0`.
pub fn s16le_to_f32(pcm: &[i16]) -> Vec<f32> {
    pcm.iter().map(|&s| s as f32 / 32768.0).collect()
}

/// Convert f32 to PCM16 with clamping and rounding.
pub fn f32_to_s16le(pcm: &[f32]) -> Vec<i16> {
    pcm.iter()
        .map(|&v| {
            let clamped = if v.is_nan() { 0.0 } else { v.clamp(-1.0, 1.0) };
            (clamped * 32768.0).round().clamp(-32768.0, 32767.0) as i16
        })
        .collect()
}

/// Convert stereo PCM16 interleaved to mono f32 by averaging channels.
pub fn stereo_to_mono_f32(stereo: &[i16]) -> Vec<f32> {
    stereo
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| (pair[0] as f32 + pair[1] as f32) / 65536.0)
        .collect()
}

/// Convert mono PCM16 to f32, or stereo average if stereo input (helper for tests).
pub fn mono_pcm16_to_f32(pcm: &[i16]) -> Vec<f32> {
    s16le_to_f32(pcm)
}

/// Encode mono/stereo f32 into interleaved PCM16.
pub fn encode_pcm16(samples: &[f32]) -> Vec<i16> {
    f32_to_s16le(samples)
}

/// Fixed stream parameters (validation helpers).
pub fn validate_stream_params(sample_rate: u32, frame_ms: u16) -> Result<(), ProtocolError> {
    if sample_rate != SAMPLE_RATE_HZ {
        return Err(ProtocolError::bad_message(
            "sample_rate",
            format!("sample_rate must be {SAMPLE_RATE_HZ}"),
        ));
    }
    if frame_ms != FRAME_MS {
        return Err(ProtocolError::bad_message(
            "frame_ms",
            format!("frame_ms must be {FRAME_MS}"),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_roundtrip_and_wire_bytes() {
        let h = AudioFrameHeader::new(2, FLAG_FIRST | FLAG_PRE_ROLL, 7, 0x0102_0304_0506_0708);
        let enc = h.encode();
        assert_eq!(&enc[0..4], b"VIA1");
        assert_eq!(enc[4], 1);
        assert_eq!(enc[5], 0);
        assert_eq!(enc[6], 2);
        assert_eq!(enc[7], 0x05);
        assert_eq!(u32::from_le_bytes([enc[8], enc[9], enc[10], enc[11]]), 7);
        let dec = AudioFrameHeader::decode(&enc).expect("decode");
        assert_eq!(dec, h);
    }

    #[test]
    fn bad_magic_version_channels() {
        let h = AudioFrameHeader::new(1, 0, 0, 0);
        let mut enc = h.encode();
        enc[0] ^= 1;
        assert_eq!(
            AudioFrameHeader::decode(&enc).unwrap_err().code,
            crate::ErrorCode::BadFrame
        );
        let mut enc = h.encode();
        enc[4] = 2;
        assert_eq!(
            AudioFrameHeader::decode(&enc).unwrap_err().code,
            crate::ErrorCode::BadFrame
        );
        let mut enc = h.encode();
        enc[6] = 3;
        assert_eq!(
            AudioFrameHeader::decode(&enc).unwrap_err().code,
            crate::ErrorCode::BadFrame
        );
    }

    #[test]
    fn frame_encode_decode_roundtrip() {
        let h = AudioFrameHeader::new(1, FLAG_FIRST, 0, 0);
        let pcm: Vec<i16> = (0..SAMPLES_PER_FRAME)
            .map(|i| (i as i16) * 31 - 5000)
            .collect();
        let bytes = encode_frame(&h, &pcm);
        assert_eq!(bytes.len(), AUDIO_HEADER_LEN + SAMPLES_PER_FRAME * 2);
        let (dh, dpcm) = decode_frame(&bytes).expect("decode");
        assert_eq!(dh, h);
        assert_eq!(dpcm, pcm);
    }

    #[test]
    fn stereo_frame_len_and_validation() {
        let h = AudioFrameHeader::new(2, 0, 1, 320);
        let pcm: Vec<i16> = (0..SAMPLES_PER_FRAME * 2).map(|i| i as i16).collect();
        let bytes = encode_frame(&h, &pcm);
        assert_eq!(bytes.len(), 1300);
        let (dh, dpcm) = decode_frame(&bytes).expect("decode");
        assert_eq!(dh.channels, 2);
        assert_eq!(dpcm.len(), 640);
        // bad payload length
        let mut bad = bytes.clone();
        bad.pop();
        assert_eq!(
            decode_frame(&bad).unwrap_err().code,
            crate::ErrorCode::BadFrame
        );
        // bad channel mismatch payload length
        let h2 = AudioFrameHeader::new(2, 0, 0, 0);
        let wrong = encode_frame(&h2, &pcm[..320]);
        assert_eq!(
            decode_frame(&wrong).unwrap_err().code,
            crate::ErrorCode::BadFrame
        );
    }

    #[test]
    fn f32_s16_conversion() {
        let pcm = vec![-32768i16, -16384, 0, 16384, 32767];
        let f = s16le_to_f32(&pcm);
        assert!((f[0] + 1.0).abs() < 1e-6);
        assert!((f[2]).abs() < 1e-6);
        let back = f32_to_s16le(&[0.0, 0.5, -0.5, 1.0, -1.0, 2.0, -2.0]);
        assert_eq!(back, vec![0, 16384, -16384, 32767, -32768, 32767, -32768]);
        assert_eq!(f32_to_s16le(&[f32::NAN]), vec![0]);
    }

    #[test]
    fn unknown_flags_kept() {
        let h = AudioFrameHeader::new(1, 0x80 | FLAG_FIRST, 0, 0);
        assert_eq!(h.unknown_flags(), 0x80);
        assert!(h.has(FLAG_FIRST));
    }
}
