use crate::util::atomic_write;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WavInfo {
    pub sample_rate: u32,
    pub channels: u8,
    pub bits: u8,
    pub data_offset: u64,
    pub data_size: u64,
    pub frames: u64,
    pub duration_ms: u64,
}

#[derive(Debug, Clone)]
pub enum WavError {
    BadHeader(String),
    Io(String),
}

impl std::fmt::Display for WavError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            WavError::BadHeader(s) => write!(f, "bad WAV: {s}"),
            WavError::Io(s) => write!(f, "WAV io: {s}"),
        }
    }
}

/// Build a minimal PCM16 WAV byte buffer (mono or stereo interleaved i16).
pub fn build_wav_pcm16(sample_rate: u32, channels: u8, pcm_i16: &[i16]) -> Vec<u8> {
    let data_len = (pcm_i16.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&(channels as u16).to_le_bytes());
    out.extend_from_slice(&sample_rate.to_le_bytes());
    let byte_rate = sample_rate * channels as u32 * 2;
    out.extend_from_slice(&byte_rate.to_le_bytes());
    let block_align = (channels as u16) * 2;
    out.extend_from_slice(&block_align.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for s in pcm_i16 {
        out.extend_from_slice(&s.to_le_bytes());
    }
    out
}

pub fn write_wav_pcm16_file(
    path: &Path,
    sample_rate: u32,
    channels: u8,
    pcm_i16: &[i16],
) -> Result<(), WavError> {
    let bytes = build_wav_pcm16(sample_rate, channels, pcm_i16);
    atomic_write(path, &bytes, 0o644).map_err(|e| WavError::Io(e.to_string()))
}

pub fn write_wav_f32_file(path: &Path, sample_rate: u32, mono_f32: &[f32]) -> Result<(), WavError> {
    let pcm = voiceinput_protocol::audio::f32_to_s16le(mono_f32);
    write_wav_pcm16_file(path, sample_rate, 1, &pcm)
}

/// Parse WAV header streaming (does not read audio data into memory).
/// Supports RIFF/WAVE PCM (format=1), channels 1..=2, bits 16/24, sample_rate 8000..=96000.
pub fn parse_wav_file(path: &Path) -> Result<WavInfo, WavError> {
    let mut f = File::open(path).map_err(|e| WavError::Io(e.to_string()))?;
    let file_len = f.metadata().map_err(|e| WavError::Io(e.to_string()))?.len();
    if file_len < 44 {
        return Err(WavError::BadHeader("file too short".into()));
    }
    let mut riff = [0u8; 12];
    f.read_exact(&mut riff)
        .map_err(|e| WavError::Io(e.to_string()))?;
    if &riff[0..4] != b"RIFF" || &riff[8..12] != b"WAVE" {
        return Err(WavError::BadHeader("not RIFF/WAVE".into()));
    }
    let mut fmt: Option<(u16, u16, u32, u16, u16)> = None; // format, channels, rate, block_align, bits
    let mut data: Option<(u64, u64)> = None;
    let mut pos: u64 = 12;
    loop {
        if pos + 8 > file_len {
            break;
        }
        f.seek(SeekFrom::Start(pos))
            .map_err(|e| WavError::Io(e.to_string()))?;
        let mut hdr = [0u8; 8];
        f.read_exact(&mut hdr)
            .map_err(|e| WavError::Io(e.to_string()))?;
        let id = &hdr[0..4];
        let size = u32::from_le_bytes([hdr[4], hdr[5], hdr[6], hdr[7]]) as u64;
        let body_pos = pos + 8;
        if id == b"fmt " {
            if size < 16 {
                return Err(WavError::BadHeader("fmt chunk too short".into()));
            }
            let mut buf = vec![0u8; size.min(64) as usize];
            f.read_exact(&mut buf)
                .map_err(|e| WavError::Io(e.to_string()))?;
            let format = u16::from_le_bytes([buf[0], buf[1]]);
            let channels = u16::from_le_bytes([buf[2], buf[3]]);
            let rate = u32::from_le_bytes([buf[4], buf[5], buf[6], buf[7]]);
            let block_align = u16::from_le_bytes([buf[12], buf[13]]);
            let bits = u16::from_le_bytes([buf[14], buf[15]]);
            fmt = Some((format, channels, rate, block_align, bits));
        } else if id == b"data" {
            let mut data_size = size;
            if data_size == 0 || data_size == 0xFFFF_FFFF || data_size == 0xFFFF_FFFE {
                data_size = file_len.saturating_sub(body_pos);
            }
            if body_pos + data_size > file_len {
                return Err(WavError::BadHeader(format!(
                    "truncated data chunk: declared {data_size}, available {}",
                    file_len - body_pos
                )));
            }
            data = Some((body_pos, data_size));
            // data may be followed by other chunks; stop once both found
            if fmt.is_some() {
                break;
            }
        }
        let next = body_pos + size + (size & 1);
        if next <= pos {
            break;
        }
        pos = next;
    }
    let (format, channels, rate, block_align, bits) =
        fmt.ok_or_else(|| WavError::BadHeader("missing fmt chunk".into()))?;
    let (data_offset, data_size) =
        data.ok_or_else(|| WavError::BadHeader("missing data chunk".into()))?;
    if format != 1 {
        return Err(WavError::BadHeader(format!(
            "unsupported audio format {format} (PCM required)"
        )));
    }
    if !matches!(channels, 1 | 2) {
        return Err(WavError::BadHeader(format!(
            "unsupported channels {channels}"
        )));
    }
    if !matches!(bits, 16 | 24) {
        return Err(WavError::BadHeader(format!(
            "unsupported bits per sample {bits}"
        )));
    }
    if !(8000..=96000).contains(&rate) {
        return Err(WavError::BadHeader(format!(
            "unsupported sample rate {rate}"
        )));
    }
    let expected_align = channels * (bits / 8);
    if block_align != expected_align {
        return Err(WavError::BadHeader("block_align mismatch".into()));
    }
    if data_size % expected_align as u64 != 0 {
        return Err(WavError::BadHeader(
            "data chunk not aligned to frame size".into(),
        ));
    }
    let frames = data_size / expected_align as u64;
    let duration_ms = frames * 1000 / rate as u64;
    Ok(WavInfo {
        sample_rate: rate,
        channels: channels as u8,
        bits: bits as u8,
        data_offset,
        data_size,
        frames,
        duration_ms,
    })
}

/// Read PCM16 data chunk from a validated WAV file into interleaved i16 (16-bit only).
pub fn read_wav_pcm16(path: &Path) -> Result<(WavInfo, Vec<i16>), WavError> {
    let info = parse_wav_file(path)?;
    if info.bits != 16 {
        return Err(WavError::BadHeader(
            "only 16-bit PCM supported for read_pcm16".into(),
        ));
    }
    let mut f = File::open(path).map_err(|e| WavError::Io(e.to_string()))?;
    f.seek(SeekFrom::Start(info.data_offset))
        .map_err(|e| WavError::Io(e.to_string()))?;
    let mut raw = vec![0u8; info.data_size as usize];
    f.read_exact(&mut raw)
        .map_err(|e| WavError::Io(e.to_string()))?;
    let pcm = raw
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| i16::from_le_bytes([c[0], c[1]]))
        .collect();
    Ok((info, pcm))
}

/// Read PCM24 data chunk into interleaved i32 (sign-extended 24-bit values).
pub fn read_wav_pcm24(path: &Path) -> Result<(WavInfo, Vec<i32>), WavError> {
    let info = parse_wav_file(path)?;
    if info.bits != 24 {
        return Err(WavError::BadHeader("not 24-bit PCM".into()));
    }
    let mut f = File::open(path).map_err(|e| WavError::Io(e.to_string()))?;
    f.seek(SeekFrom::Start(info.data_offset))
        .map_err(|e| WavError::Io(e.to_string()))?;
    let mut raw = vec![0u8; info.data_size as usize];
    f.read_exact(&mut raw)
        .map_err(|e| WavError::Io(e.to_string()))?;
    let pcm = raw
        .as_chunks::<3>()
        .0
        .iter()
        .map(|c| {
            let v = (c[0] as i32) | ((c[1] as i32) << 8) | ((c[2] as i32) << 16);
            if v & 0x80_0000 != 0 {
                v | !0xFF_FFFF
            } else {
                v
            }
        })
        .collect();
    Ok((info, pcm))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn tmp(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("vi-wav-{}-{name}", std::process::id()))
    }

    #[test]
    fn wav_roundtrip() {
        let p = tmp("ok.wav");
        let pcm: Vec<i16> = (0..1600)
            .map(|i| ((i * 37) % 30000) as i16 - 15000)
            .collect();
        write_wav_pcm16_file(&p, 16000, 1, &pcm).unwrap();
        let info = parse_wav_file(&p).unwrap();
        assert_eq!(info.sample_rate, 16000);
        assert_eq!(info.channels, 1);
        assert_eq!(info.bits, 16);
        assert_eq!(info.frames, 1600);
        assert_eq!(info.duration_ms, 100);
        let (_i, back) = read_wav_pcm16(&p).unwrap();
        assert_eq!(back, pcm);
        let _ = fs::remove_file(&p);
    }

    #[test]
    fn wav_stereo_and_bad_headers() {
        let p = tmp("st.wav");
        let pcm = vec![0i16; 3200]; // 1600 stereo frames = 33 ms at 48 kHz
        write_wav_pcm16_file(&p, 48000, 2, &pcm).unwrap();
        let info = parse_wav_file(&p).unwrap();
        assert_eq!(info.channels, 2);
        assert_eq!(info.frames, 1600);
        assert_eq!(info.duration_ms, 33);
        let _ = fs::remove_file(&p);

        let p2 = tmp("bad.wav");
        fs::write(&p2, b"RIFF\x00\x00\x00\x00WAVEjunk").unwrap();
        assert!(parse_wav_file(&p2).is_err());
        // truncated data
        let p3 = tmp("trunc.wav");
        let mut bytes = build_wav_pcm16(16000, 1, &vec![0i16; 320]);
        bytes.truncate(bytes.len() - 10);
        fs::write(&p3, &bytes).unwrap();
        assert!(parse_wav_file(&p3).is_err());
        // compressed PCM float format
        let p4 = tmp("float.wav");
        let mut bytes = build_wav_pcm16(16000, 1, &vec![0i16; 320]);
        bytes[20] = 3; // IEEE float
        fs::write(&p4, &bytes).unwrap();
        assert!(parse_wav_file(&p4).is_err());
        let _ = fs::remove_file(&p2);
        let _ = fs::remove_file(&p3);
        let _ = fs::remove_file(&p4);
    }
}
