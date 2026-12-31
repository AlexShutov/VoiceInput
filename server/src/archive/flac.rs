use crate::util::{atomic_write, sha256_file};
use flacenc::bitsink::ByteSink;
use flacenc::component::BitRepr;
use flacenc::error::Verify;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlacEncodeSpec {
    pub sample_rate: u32,
    pub channels: u8,
    pub bits_per_sample: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlacInfo {
    pub sample_rate: u32,
    pub channels: u8,
    pub bits: u8,
    pub total_samples: u64,
    pub duration_ms: u64,
    pub size_bytes: u64,
    pub sha256: String,
}

#[derive(Debug, Clone)]
pub enum FlacError {
    Encode(String),
    Parse(String),
    Io(String),
}

impl std::fmt::Display for FlacError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FlacError::Encode(s) => write!(f, "FLAC encode: {s}"),
            FlacError::Parse(s) => write!(f, "FLAC parse: {s}"),
            FlacError::Io(s) => write!(f, "FLAC io: {s}"),
        }
    }
}

/// Encode interleaved i16 PCM to a lossless FLAC file (atomic tmp+rename).
pub fn encode_pcm16_to_flac_file(
    spec: &FlacEncodeSpec,
    pcm_interleaved: &[i16],
    out_path: &Path,
    _compression_level: u8,
) -> Result<FlacInfo, FlacError> {
    let samples: Vec<i32> = pcm_interleaved.iter().map(|&s| s as i32).collect();
    encode_pcm_i32_to_flac_file(spec, &samples, out_path)
}

/// Encode interleaved i32 PCM (bits 16 or 24) to FLAC (atomic tmp+rename).
pub fn encode_pcm_i32_to_flac_file(
    spec: &FlacEncodeSpec,
    samples_interleaved: &[i32],
    out_path: &Path,
) -> Result<FlacInfo, FlacError> {
    if !matches!(spec.bits_per_sample, 16 | 24) {
        return Err(FlacError::Encode(format!(
            "unsupported bits {}",
            spec.bits_per_sample
        )));
    }
    if !matches!(spec.channels, 1 | 2) {
        return Err(FlacError::Encode(format!(
            "unsupported channels {}",
            spec.channels
        )));
    }
    let config = flacenc::config::Encoder::default()
        .into_verified()
        .map_err(|e| FlacError::Encode(format!("{e:?}")))?;
    let source = flacenc::source::MemSource::from_samples(
        samples_interleaved,
        spec.channels as usize,
        spec.bits_per_sample as usize,
        spec.sample_rate as usize,
    );
    let flac_stream = flacenc::encode_with_fixed_block_size(&config, source, config.block_size)
        .map_err(|e| FlacError::Encode(format!("{e:?}")))?;
    let mut sink = ByteSink::new();
    flac_stream
        .write(&mut sink)
        .map_err(|e| FlacError::Encode(format!("{e:?}")))?;
    let bytes = sink.as_slice();
    atomic_write(out_path, bytes, 0o644).map_err(|e| FlacError::Io(e.to_string()))?;
    let (sha256, size_bytes) = sha256_file(out_path).map_err(|e| FlacError::Io(e.to_string()))?;
    let total_samples = (samples_interleaved.len() / spec.channels as usize) as u64;
    let duration_ms = total_samples * 1000 / spec.sample_rate as u64;
    Ok(FlacInfo {
        sample_rate: spec.sample_rate,
        channels: spec.channels,
        bits: spec.bits_per_sample,
        total_samples,
        duration_ms,
        size_bytes,
        sha256,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlacMeta {
    pub sample_rate: u32,
    pub channels: u8,
    pub bits: u8,
    pub total_samples: Option<u64>,
}

/// Parse FLAC STREAMINFO metadata without decoding audio.
pub fn parse_flac_file(path: &Path) -> Result<FlacMeta, FlacError> {
    let reader = claxon::FlacReader::open(path).map_err(|e| FlacError::Parse(e.to_string()))?;
    let info = reader.streaminfo();
    if info.channels == 0 || info.channels > 2 {
        return Err(FlacError::Parse(format!(
            "unsupported channels {}",
            info.channels
        )));
    }
    if !matches!(info.bits_per_sample, 16 | 24) {
        return Err(FlacError::Parse(format!(
            "unsupported bits {}",
            info.bits_per_sample
        )));
    }
    if !(8000..=96000).contains(&info.sample_rate) {
        return Err(FlacError::Parse(format!(
            "unsupported sample rate {}",
            info.sample_rate
        )));
    }
    Ok(FlacMeta {
        sample_rate: info.sample_rate,
        channels: info.channels as u8,
        bits: info.bits_per_sample as u8,
        total_samples: info.samples,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::archive::wav::{
        parse_wav_file, read_wav_pcm16, read_wav_pcm24, write_wav_pcm16_file,
    };
    use std::fs;

    fn tmp(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("vi-flac-{}-{name}", std::process::id()))
    }

    #[test]
    fn flac_roundtrip_16bit_mono_stereo() {
        for (channels, rate) in [(1u8, 16000u32), (2, 16000), (1, 48000), (2, 96000)] {
            let frames = 960usize;
            let pcm: Vec<i16> = (0..frames * channels as usize)
                .map(|i| (((i * 131) % 40000) as i32 - 20000) as i16)
                .collect();
            let out = tmp(&format!("rt-{channels}-{rate}.flac"));
            let info = encode_pcm16_to_flac_file(
                &FlacEncodeSpec {
                    sample_rate: rate,
                    channels,
                    bits_per_sample: 16,
                },
                &pcm,
                &out,
                5,
            )
            .unwrap();
            assert_eq!(info.total_samples, frames as u64);
            assert_eq!(info.sample_rate, rate);
            assert_eq!(info.channels, channels);
            let meta = parse_flac_file(&out).unwrap();
            assert_eq!(meta.sample_rate, rate);
            assert_eq!(meta.channels, channels);
            assert_eq!(meta.bits, 16);
            assert_eq!(meta.total_samples, Some(frames as u64));
            assert!(info.size_bytes > 0);
            assert_eq!(info.sha256.len(), 64);
            // decode via claxon to verify bit-exact lossless roundtrip
            let mut reader = claxon::FlacReader::open(&out).unwrap();
            let decoded: Vec<i32> = reader.samples().collect::<Result<Vec<_>, _>>().unwrap();
            let expected: Vec<i32> = pcm.iter().map(|&v| v as i32).collect();
            assert_eq!(decoded, expected);
            let _ = fs::remove_file(&out);
        }
    }

    #[test]
    fn flac_24bit_roundtrip() {
        let frames = 640usize;
        let samples: Vec<i32> = (0..frames)
            .map(|i| ((i as i32 * 7919) % 8_000_000) - 4_000_000)
            .collect();
        let out = tmp("24.flac");
        let spec = FlacEncodeSpec {
            sample_rate: 48000,
            channels: 1,
            bits_per_sample: 24,
        };
        let info = encode_pcm_i32_to_flac_file(&spec, &samples, &out).unwrap();
        assert_eq!(info.total_samples, frames as u64);
        let meta = parse_flac_file(&out).unwrap();
        assert_eq!(meta.bits, 24);
        let mut reader = claxon::FlacReader::open(&out).unwrap();
        let decoded: Vec<i32> = reader.samples().collect::<Result<Vec<_>, _>>().unwrap();
        assert_eq!(decoded, samples);
        let _ = fs::remove_file(&out);
    }

    #[test]
    fn flac_parse_rejects_garbage() {
        let p = tmp("bad.flac");
        fs::write(&p, b"not a flac file at all").unwrap();
        assert!(parse_flac_file(&p).is_err());
        let _ = fs::remove_file(&p);
    }

    #[test]
    fn wav_24_reader_works() {
        let p = tmp("w24.wav");
        // manual 24-bit stereo wav
        let frames = 100usize;
        let mut data = Vec::new();
        for i in 0..frames {
            let l = (i as i32 * 1000) - 50000;
            let r = 123456 - i as i32 * 777;
            for v in [l, r] {
                data.push((v & 0xFF) as u8);
                data.push(((v >> 8) & 0xFF) as u8);
                data.push(((v >> 16) & 0xFF) as u8);
            }
        }
        let mut wav = Vec::new();
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&2u16.to_le_bytes());
        wav.extend_from_slice(&48000u32.to_le_bytes());
        wav.extend_from_slice(&(48000u32 * 2 * 3).to_le_bytes());
        wav.extend_from_slice(&6u16.to_le_bytes());
        wav.extend_from_slice(&24u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&(data.len() as u32).to_le_bytes());
        wav.extend_from_slice(&data);
        fs::write(&p, &wav).unwrap();
        let info = parse_wav_file(&p).unwrap();
        assert_eq!(info.bits, 24);
        assert_eq!(info.frames, 100);
        let (_i, pcm) = read_wav_pcm24(&p).unwrap();
        assert_eq!(pcm.len(), 200);
        assert_eq!(pcm[0], -50000);
        assert_eq!(pcm[1], 123456);
        let _ = fs::remove_file(&p);
        let _ = write_wav_pcm16_file(&tmp("unused.wav"), 16000, 1, &[0; 2]);
        let _ = read_wav_pcm16(&tmp("unused.wav"));
        let _ = fs::remove_file(tmp("unused.wav"));
    }
}
