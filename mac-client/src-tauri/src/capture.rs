use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, Sample as _, SampleFormat, SizedSample, Stream};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use tokio::sync::mpsc::UnboundedSender;

use voiceinput_protocol::audio::f32_to_s16le;
use voiceinput_protocol::msg::{Activation, AudioEndReason};
use voiceinput_protocol::SAMPLES_PER_FRAME;

use crate::archive::ArchiveSlice;
use crate::archive_ring::{ArchiveError, ArchiveRing};
use crate::audio_stream::{FrameBuilder, FrameInfo, PreRollRing};
use crate::logger;
use crate::platform_mac;
use crate::resampler::{downmix_to_mono, StreamResampler};
use crate::strategy::{MicStrategyContext, MicWarmPolicy, PowerSource};

#[derive(Debug, Clone)]
pub struct CaptureConfig {
    pub device: Option<String>,
    pub target_sample_rate: u32,
    pub frame_ms: u16,
    pub channels_stream: u8,
    pub pre_roll_ms: u32,
}

impl Default for CaptureConfig {
    fn default() -> Self {
        Self {
            device: None,
            target_sample_rate: 16_000,
            frame_ms: 20,
            channels_stream: 1,
            pre_roll_ms: 250,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaptureDeviceInfo {
    pub id: String,
    pub name: String,
    pub is_default: bool,
    pub sample_rate: u32,
    pub channels: u16,
    pub transport: String,
}

#[derive(Debug, Clone)]
pub struct RawChunk {
    pub sample_rate: u32,
    pub channels: u16,
    pub samples_f32: Vec<f32>,
    pub start_frame: u64,
    /// MAC-E1: stream-open generation; stale chunks from a paused/dropped
    /// cpal stream are discarded so they cannot duplicate audio.
    pub open_generation: u64,
}

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum CaptureError {
    #[error("микрофон не найден")]
    NotFound,
    #[error("нет разрешения на микрофон")]
    PermissionDenied,
    #[error("устройство занято")]
    DeviceBusy,
    #[error("неподдерживаемый формат устройства: {0}")]
    UnsupportedFormat(String),
    #[error("ошибка аудио-бэкенда: {0}")]
    Backend(String),
    #[error("ошибка ресемплера: {0}")]
    Resampler(String),
}

pub trait CaptureBackend: Send {
    fn list_devices() -> Vec<CaptureDeviceInfo>;
    fn open(cfg: &CaptureConfig) -> Result<Self, CaptureError>
    where
        Self: Sized;
    fn start(&mut self, tx: SyncSender<RawChunk>) -> Result<(), CaptureError>;
    fn stop(&mut self);
    fn device_info(&self) -> CaptureDeviceInfo;
}

pub fn list_capture_devices() -> Vec<CaptureDeviceInfo> {
    let host = cpal::default_host();
    let default_name = host.default_input_device().and_then(|d| d.name().ok());
    let mut out = Vec::new();
    if let Ok(devices) = host.input_devices() {
        for device in devices {
            let Ok(name) = device.name() else {
                continue;
            };
            let (sample_rate, channels) = device
                .default_input_config()
                .map(|c| (c.sample_rate().0, c.channels()))
                .unwrap_or((48_000, 1));
            let is_default = default_name.as_deref() == Some(name.as_str());
            let lower = name.to_lowercase();
            let transport = if lower.contains("macbook")
                || lower.contains("built-in")
                || lower.contains("built in")
                || lower.contains("встроен")
                || lower.contains("микрофон")
                || lower.contains("microphone")
            {
                "BuiltIn".to_string()
            } else {
                "Unknown".to_string()
            };
            out.push(CaptureDeviceInfo {
                id: name.clone(),
                name,
                is_default,
                sample_rate,
                channels,
                transport,
            });
        }
    }
    out.sort_by(|a, b| b.is_default.cmp(&a.is_default).then(a.name.cmp(&b.name)));
    out
}

fn select_input_device(
    host: &cpal::Host,
    device_id: Option<&str>,
) -> Result<(cpal::Device, bool), CaptureError> {
    let default_device = host.default_input_device();
    if let Some(wanted) = device_id.filter(|s| !s.trim().is_empty()) {
        if let Ok(devices) = host.input_devices() {
            for device in devices {
                if let Ok(name) = device.name() {
                    if name == wanted || name.contains(wanted) {
                        return Ok((device, false));
                    }
                }
            }
        }
        logger::warn(
            "capture.device_fallback",
            format!("устройство '{wanted}' не найдено, используется системное по умолчанию"),
        );
    }
    default_device
        .map(|d| (d, true))
        .ok_or(CaptureError::NotFound)
}

struct OpenedStream {
    stream: Stream,
    info: CaptureDeviceInfo,
    sample_rate: u32,
    channels: u16,
    sample_format: String,
}

fn open_cpal_stream(
    device_id: Option<&str>,
    chunk_tx: SyncSender<RawChunk>,
    start_frame_counter: Arc<Mutex<u64>>,
    open_generation: Arc<std::sync::atomic::AtomicU64>,
) -> Result<OpenedStream, CaptureError> {
    let host = cpal::default_host();
    let (device, is_default) = select_input_device(&host, device_id)?;
    let name = device
        .name()
        .map_err(|e| CaptureError::Backend(e.to_string()))?;
    let supported = device
        .default_input_config()
        .map_err(|e| CaptureError::UnsupportedFormat(e.to_string()))?;
    let sample_rate = supported.sample_rate().0;
    let channels = supported.channels();
    let format = supported.sample_format();
    let sample_format_name = format!("{format:?}");
    let config: cpal::StreamConfig = supported.into();
    let tx = chunk_tx;
    let counter = start_frame_counter;
    let generation = open_generation;
    let err_fn = |err| {
        logger::warn("capture.stream_error", format!("error={err}"));
    };
    let stream = match format {
        SampleFormat::F32 => build_typed::<f32>(&device, &config, tx, counter, generation, err_fn),
        SampleFormat::I16 => build_typed::<i16>(&device, &config, tx, counter, generation, err_fn),
        SampleFormat::U16 => build_typed::<u16>(&device, &config, tx, counter, generation, err_fn),
        SampleFormat::I32 => build_typed::<i32>(&device, &config, tx, counter, generation, err_fn),
        SampleFormat::F64 => build_typed::<f64>(&device, &config, tx, counter, generation, err_fn),
        other => Err(CaptureError::UnsupportedFormat(format!("{other:?}"))),
    }?;
    stream
        .play()
        .map_err(|e| CaptureError::Backend(e.to_string()))?;
    let lower = name.to_lowercase();
    let transport = if lower.contains("macbook")
        || lower.contains("built-in")
        || lower.contains("built in")
        || lower.contains("встроен")
        || lower.contains("микрофон")
        || lower.contains("microphone")
    {
        "BuiltIn".to_string()
    } else {
        "Unknown".to_string()
    };
    let info = CaptureDeviceInfo {
        id: name.clone(),
        name: name.clone(),
        is_default,
        sample_rate,
        channels,
        transport,
    };
    Ok(OpenedStream {
        stream,
        info,
        sample_rate,
        channels,
        sample_format: sample_format_name,
    })
}

fn build_typed<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    tx: SyncSender<RawChunk>,
    counter: Arc<Mutex<u64>>,
    open_generation: Arc<std::sync::atomic::AtomicU64>,
    err_fn: impl FnMut(cpal::StreamError) + Send + 'static,
) -> Result<Stream, CaptureError>
where
    T: SizedSample + Send + 'static,
    f32: FromSample<T>,
{
    let channels = config.channels;
    let sample_rate = config.sample_rate.0;
    device
        .build_input_stream(
            config,
            move |data: &[T], _| {
                let frames = (data.len() / usize::from(channels.max(1))) as u64;
                if frames == 0 {
                    return;
                }
                let start = match counter.lock() {
                    Ok(mut g) => {
                        let v = *g;
                        *g = g.saturating_add(frames);
                        v
                    }
                    Err(poisoned) => {
                        let mut g = poisoned.into_inner();
                        let v = *g;
                        *g = g.saturating_add(frames);
                        v
                    }
                };
                let samples: Vec<f32> = data.iter().map(|s| f32::from_sample(*s)).collect();
                let generation = open_generation.load(Ordering::SeqCst);
                let _ = tx.try_send(RawChunk {
                    sample_rate,
                    channels,
                    samples_f32: samples,
                    start_frame: start,
                    open_generation: generation,
                });
            },
            err_fn,
            None,
        )
        .map_err(|e| CaptureError::Backend(e.to_string()))
}

#[derive(Debug, Clone)]
pub struct EngineConfig {
    pub capture: CaptureConfig,
    pub warm_policy: MicWarmPolicy,
    pub archive_ring_ms: u32,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            capture: CaptureConfig::default(),
            warm_policy: MicWarmPolicy::AcOnly,
            archive_ring_ms: 330_000,
        }
    }
}

#[derive(Debug, Clone)]
pub enum EngineCommand {
    Configure(Box<EngineConfig>),
    PowerChange(PowerSource),
    StartStream {
        stream_id: String,
        activation: Activation,
        pre_roll_ms: u32,
        frame_ms: u16,
    },
    StopStream {
        stream_id: Option<String>,
        reason: AudioEndReason,
    },
    SystemSleep,
    SystemWake,
    Shutdown,
}

#[derive(Debug, Clone)]
pub enum EngineEvent {
    StreamStarted {
        stream_id: String,
        activation: Activation,
        pre_roll_ms: u32,
        native_sample_rate: u32,
        native_channels: u16,
    },
    Frame {
        stream_id: String,
        info: FrameInfo,
        bytes: Vec<u8>,
    },
    StreamEnded {
        stream_id: String,
        reason: AudioEndReason,
        frames: u64,
    },
    Error {
        code: String,
        message: String,
        stream_id: Option<String>,
    },
    MicOpened {
        name: String,
        sample_rate: u32,
        channels: u16,
    },
    MicClosed,
}

#[derive(Debug)]
struct CaptureSession {
    stream_id: String,
    activation: Activation,
    builder: FrameBuilder,
    resampler: StreamResampler,
    native_rate: u32,
    native_channels: u16,
    archive_at_start: u64,
    pre_roll_samples: u64,
    delay_native: u64,
    frames_sent: u64,
}

impl CaptureSession {
    fn map_native(&self, first_sample: u64, slice_clipped: bool) -> u64 {
        let ratio = f64::from(self.native_rate) / 16_000.0;
        let native = if first_sample < self.pre_roll_samples {
            let pre_native = (self.pre_roll_samples as f64 * ratio).round() as u64;
            let base = self.archive_at_start.saturating_sub(pre_native);
            base + (first_sample as f64 * ratio).round() as u64
        } else {
            let rel = first_sample - self.pre_roll_samples;
            self.archive_at_start
                .saturating_add(self.delay_native)
                .saturating_add((rel as f64 * ratio).round() as u64)
        };
        let _ = slice_clipped;
        native
    }
}

struct CaptureEngine {
    config: EngineConfig,
    strategy: MicStrategyContext,
    power: PowerSource,
    raw_tx: SyncSender<RawChunk>,
    raw_rx: Receiver<RawChunk>,
    raw_stream: Option<Stream>,
    raw_info: Option<(u32, u16)>,
    next_frame_counter: Arc<Mutex<u64>>,
    raw_generation: Arc<std::sync::atomic::AtomicU64>,
    idle_resampler: Option<StreamResampler>,
    pre_roll: PreRollRing,
    archive: Arc<Mutex<ArchiveRing>>,
    session: Option<CaptureSession>,
    out_tx: UnboundedSender<EngineEvent>,
    cmd_rx: Receiver<EngineCommand>,
}

impl CaptureEngine {
    fn new(
        config: EngineConfig,
        power: PowerSource,
        archive: Arc<Mutex<ArchiveRing>>,
        out_tx: UnboundedSender<EngineEvent>,
        cmd_rx: Receiver<EngineCommand>,
    ) -> Self {
        let (raw_tx, raw_rx) = mpsc::sync_channel::<RawChunk>(256);
        let warm_policy = config.warm_policy;
        let pre_roll_ms = config.capture.pre_roll_ms;
        Self {
            config,
            strategy: MicStrategyContext::new(warm_policy, pre_roll_ms, power),
            power,
            raw_tx,
            raw_rx,
            raw_stream: None,
            raw_info: None,
            next_frame_counter: Arc::new(Mutex::new(0)),
            raw_generation: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            idle_resampler: None,
            pre_roll: PreRollRing::new(pre_roll_ms),
            archive,
            session: None,
            out_tx,
            cmd_rx,
        }
    }

    fn emit_error(&self, code: &str, message: String, stream_id: Option<String>) {
        let _ = self.out_tx.send(EngineEvent::Error {
            code: code.to_string(),
            message,
            stream_id,
        });
    }

    fn ensure_raw_open(&mut self) -> Result<(), CaptureError> {
        if self.raw_stream.is_some() {
            return Ok(());
        }
        self.raw_generation.fetch_add(1, Ordering::SeqCst);
        let opened = open_cpal_stream(
            self.config.capture.device.as_deref(),
            self.raw_tx.clone(),
            Arc::clone(&self.next_frame_counter),
            Arc::clone(&self.raw_generation),
        )?;
        let (rate, channels) = (opened.sample_rate, opened.channels);
        {
            let mut ring = self.archive.lock().unwrap_or_else(|e| e.into_inner());
            if ring.native_rate() != rate || ring.native_channels() != channels {
                *ring = ArchiveRing::new(rate, channels, self.config.archive_ring_ms);
            }
        }
        if let Ok(resampler) = StreamResampler::new(rate) {
            self.idle_resampler = Some(resampler);
        } else {
            self.idle_resampler = None;
        }
        logger::info(
            "capture.mic_open",
            format!(
                "device={} rate={} channels={} format={} transport={}",
                opened.info.name, rate, channels, opened.sample_format, opened.info.transport
            ),
        );
        let _ = self.out_tx.send(EngineEvent::MicOpened {
            name: opened.info.name,
            sample_rate: rate,
            channels,
        });
        self.raw_info = Some((rate, channels));
        self.raw_stream = Some(opened.stream);
        Ok(())
    }

    fn close_raw(&mut self) {
        if let Some(stream) = self.raw_stream.take() {
            // MAC-E1: pause before dropping; cpal 0.15 keeps a callback/stream
            // cycle for non-default devices, so dropping alone leaves it running.
            let _ = stream.pause();
            drop(stream);
            logger::info("capture.mic_close", "поток микрофона закрыт");
            let _ = self.out_tx.send(EngineEvent::MicClosed);
        }
        self.raw_generation.fetch_add(1, Ordering::SeqCst);
        self.raw_info = None;
        self.idle_resampler = None;
        if !self.strategy.is_warm() {
            self.pre_roll.clear();
        }
    }

    fn apply_power(&mut self, power: PowerSource) {
        let transition = self.strategy.on_power_event(power);
        self.power = power;
        if !transition.changed() {
            return;
        }
        if transition.current_warm && self.raw_stream.is_none() && self.session.is_none() {
            if let Err(err) = self.ensure_raw_open() {
                self.emit_error("mic_unavailable", err.to_string(), None);
            }
        } else if !transition.current_warm && self.session.is_none() {
            self.close_raw();
        }
    }

    fn apply_config(&mut self, cfg: EngineConfig) {
        let device_changed = cfg.capture.device != self.config.capture.device;
        let ring_changed = cfg.archive_ring_ms != self.config.archive_ring_ms;
        let pre_roll_changed = cfg.capture.pre_roll_ms != self.config.capture.pre_roll_ms;
        self.strategy.set_policy(cfg.warm_policy);
        self.config = cfg;
        if pre_roll_changed {
            self.pre_roll = PreRollRing::new(self.config.capture.pre_roll_ms);
        }
        if device_changed && self.session.is_none() {
            self.close_raw();
        }
        if ring_changed && self.session.is_none() {
            let mut ring = self.archive.lock().unwrap_or_else(|e| e.into_inner());
            let rate = ring.native_rate();
            let channels = ring.native_channels();
            *ring = ArchiveRing::new(rate, channels, self.config.archive_ring_ms);
        }
        if self.strategy.is_warm() && self.raw_stream.is_none() && self.session.is_none() {
            if let Err(err) = self.ensure_raw_open() {
                logger::warn("capture.warm_open_failed", err.to_string());
            }
        } else if !self.strategy.is_warm() && self.session.is_none() {
            self.close_raw();
        }
    }

    fn start_stream(
        &mut self,
        stream_id: String,
        activation: Activation,
        pre_roll_ms: u32,
        _frame_ms: u16,
    ) {
        if self.session.is_some() {
            self.emit_error(
                "unexpected_message",
                "поток уже открыт".to_string(),
                Some(stream_id),
            );
            return;
        }
        if let Err(err) = self.ensure_raw_open() {
            self.emit_error("mic_unavailable", err.to_string(), Some(stream_id));
            return;
        }
        let Some((native_rate, native_channels)) = self.raw_info else {
            self.emit_error(
                "mic_unavailable",
                "формат устройства неизвестен".to_string(),
                Some(stream_id),
            );
            return;
        };
        let resampler = match StreamResampler::new(native_rate) {
            Ok(r) => r,
            Err(e) => {
                self.emit_error("mic_unavailable", e, Some(stream_id));
                return;
            }
        };
        let effective_pre_roll_samples: Vec<i16> =
            if matches!(activation, Activation::Hotkey) && self.strategy.is_warm() {
                let configured = pre_roll_ms.min(self.config.capture.pre_roll_ms);
                let max_samples = (u64::from(configured) * 16) as usize;
                let tail = self.pre_roll.tail_aligned();
                if tail.len() > max_samples {
                    tail[tail.len() - max_samples..].to_vec()
                } else {
                    tail
                }
            } else {
                Vec::new()
            };
        let pre_roll_samples = effective_pre_roll_samples.len() as u64;
        // выравниваем до целых кадров
        let pre_roll_samples =
            (pre_roll_samples / SAMPLES_PER_FRAME as u64) * SAMPLES_PER_FRAME as u64;
        let archive_at_start = {
            let ring = self.archive.lock().unwrap_or_else(|e| e.into_inner());
            ring.next_native_frame()
        };
        let delay_native = 64u64; // задержка фильтра rubato: sinc_len/2 входных сэмплов
        let mut session = CaptureSession {
            stream_id: stream_id.clone(),
            activation,
            builder: FrameBuilder::new(),
            resampler,
            native_rate,
            native_channels,
            archive_at_start,
            pre_roll_samples,
            delay_native,
            frames_sent: 0,
        };
        let effective_pre_roll_ms = if pre_roll_samples > 0 {
            ((pre_roll_samples * 1000) / u64::from(voiceinput_protocol::SAMPLE_RATE_HZ)) as u32
        } else {
            0
        };
        let _ = self.out_tx.send(EngineEvent::StreamStarted {
            stream_id: stream_id.clone(),
            activation,
            pre_roll_ms: effective_pre_roll_ms,
            native_sample_rate: native_rate,
            native_channels,
        });
        if pre_roll_samples > 0 {
            session.builder.prime_pre_roll(&effective_pre_roll_samples);
            let frames = session.builder.push(&[]);
            self.emit_frames(&mut session, frames);
        }
        self.session = Some(session);
    }

    fn emit_frames(
        &self,
        session: &mut CaptureSession,
        frames: Vec<crate::audio_stream::EncodedFrame>,
    ) {
        for frame in frames {
            let native_frame = session.map_native(frame.info.first_sample, false);
            {
                let mut ring = self.archive.lock().unwrap_or_else(|e| e.into_inner());
                ring.add_mapping(frame.info.first_sample, native_frame);
            }
            session.frames_sent += 1;
            let _ = self.out_tx.send(EngineEvent::Frame {
                stream_id: session.stream_id.clone(),
                info: frame.info,
                bytes: frame.bytes,
            });
        }
    }

    fn stop_stream(&mut self, stream_id: Option<String>, reason: AudioEndReason) {
        let Some(mut session) = self.session.take() else {
            return;
        };
        if let Some(wanted) = stream_id {
            if wanted != session.stream_id {
                self.session = Some(session);
                return;
            }
        }
        if let Some(last) = session.builder.finish() {
            self.emit_frames(&mut session, vec![last]);
        }
        let stream_id_owned = session.stream_id.clone();
        let activation = session.activation;
        let frames = session.frames_sent;
        let _ = self.out_tx.send(EngineEvent::StreamEnded {
            stream_id: stream_id_owned,
            reason,
            frames,
        });
        if !self.strategy.is_warm() && matches!(activation, Activation::Hotkey | Activation::Button)
        {
            self.close_raw();
        }
        if matches!(activation, Activation::Commands) && !self.strategy.is_warm() {
            self.close_raw();
        }
    }

    fn handle_chunk(&mut self, chunk: RawChunk) {
        if let Some(session) = self.session.as_mut() {
            let _ = session.native_channels;
        }
        let frames = (chunk.samples_f32.len() / usize::from(chunk.channels.max(1))) as u64;
        if frames == 0 {
            return;
        }
        {
            let mut ring = self.archive.lock().unwrap_or_else(|e| e.into_inner());
            if ring.native_rate() != chunk.sample_rate || ring.native_channels() != chunk.channels {
                *ring = ArchiveRing::new(
                    chunk.sample_rate,
                    chunk.channels,
                    self.config.archive_ring_ms,
                );
            }
            ring.push_native(&chunk.samples_f32, frames);
        }
        if chunk.start_frame % u64::from(chunk.sample_rate) < frames {
            let rms = (chunk.samples_f32.iter().map(|v| v * v).sum::<f32>()
                / chunk.samples_f32.len().max(1) as f32)
                .sqrt();
            let peak = chunk
                .samples_f32
                .iter()
                .fold(0.0f32, |acc, v| acc.max(v.abs()));
            logger::debug(
                "capture.raw_level",
                format!("rms_db={:.1} peak={:.3}", 20.0 * (rms + 1e-9).log10(), peak),
            );
        }
        let mono = downmix_to_mono(&chunk.samples_f32, chunk.channels);
        if let Some(idle) = self.idle_resampler.as_mut() {
            match idle.push(&mono) {
                Ok(out) => {
                    if !out.is_empty() {
                        let pcm = f32_to_s16le(&out);
                        if self.strategy.is_warm()
                            || self
                                .session
                                .as_ref()
                                .map(|s| matches!(s.activation, Activation::Commands))
                                .unwrap_or(false)
                        {
                            self.pre_roll.push(&pcm);
                        }
                    }
                }
                Err(err) => logger::warn("capture.idle_resampler", format!("error={err}")),
            }
        }
        let Some(mut session) = self.session.take() else {
            return;
        };
        match session.resampler.push(&mono) {
            Ok(out) => {
                if !out.is_empty() {
                    let pcm = f32_to_s16le(&out);
                    let frames = session.builder.push(&pcm);
                    self.emit_frames(&mut session, frames);
                }
            }
            Err(err) => {
                let stream_id = session.stream_id.clone();
                self.emit_error("mic_unavailable", err, Some(stream_id));
            }
        }
        self.session = Some(session);
    }

    fn run(&mut self) {
        let initial_power = platform_mac::current_power_source();
        self.power = initial_power;
        let _ = self.strategy.on_power_event(initial_power);
        if self.strategy.is_warm() {
            if let Err(err) = self.ensure_raw_open() {
                logger::warn("capture.warm_open_failed", err.to_string());
                self.emit_error("mic_unavailable", err.to_string(), None);
            }
        }
        loop {
            let mut shutdown = false;
            while let Ok(cmd) = self.cmd_rx.try_recv() {
                match cmd {
                    EngineCommand::Configure(cfg) => self.apply_config(*cfg),
                    EngineCommand::PowerChange(power) => self.apply_power(power),
                    EngineCommand::StartStream {
                        stream_id,
                        activation,
                        pre_roll_ms,
                        frame_ms,
                    } => self.start_stream(stream_id, activation, pre_roll_ms, frame_ms),
                    EngineCommand::StopStream { stream_id, reason } => {
                        self.stop_stream(stream_id, reason)
                    }
                    EngineCommand::SystemSleep => {
                        self.close_raw();
                        self.pre_roll.clear();
                    }
                    EngineCommand::SystemWake => {
                        self.stop_stream(None, AudioEndReason::Error);
                        self.close_raw();
                        self.pre_roll.clear();
                        {
                            let mut ring = self.archive.lock().unwrap_or_else(|e| e.into_inner());
                            *ring = ArchiveRing::new(
                                ring.native_rate(),
                                ring.native_channels(),
                                self.config.archive_ring_ms,
                            );
                        }
                        if let Ok(mut counter) = self.next_frame_counter.lock() {
                            *counter = 0;
                        }
                        if self.strategy.is_warm() && self.raw_stream.is_none() {
                            if let Err(err) = self.ensure_raw_open() {
                                logger::warn("capture.warm_open_failed", err.to_string());
                                self.emit_error("mic_unavailable", err.to_string(), None);
                            }
                        }
                    }
                    EngineCommand::Shutdown => {
                        self.stop_stream(None, AudioEndReason::ServerRequest);
                        self.close_raw();
                        shutdown = true;
                    }
                }
            }
            if shutdown {
                break;
            }
            match self.raw_rx.recv_timeout(Duration::from_millis(15)) {
                Ok(chunk) => {
                    if chunk.open_generation
                        == self.raw_generation.load(Ordering::SeqCst)
                    {
                        self.handle_chunk(chunk);
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    std::thread::sleep(Duration::from_millis(20));
                }
            }
        }
    }
}

pub struct CaptureController {
    cmd_tx: mpsc::Sender<EngineCommand>,
    archive: Arc<Mutex<ArchiveRing>>,
}

impl CaptureController {
    pub fn spawn(
        config: EngineConfig,
        initial_power: PowerSource,
    ) -> (Self, tokio::sync::mpsc::UnboundedReceiver<EngineEvent>) {
        let archive = Arc::new(Mutex::new(ArchiveRing::new(
            48_000,
            1,
            config.archive_ring_ms,
        )));
        let (cmd_tx, cmd_rx) = mpsc::channel::<EngineCommand>();
        let (out_tx, out_rx) = tokio::sync::mpsc::unbounded_channel::<EngineEvent>();
        let archive_clone = Arc::clone(&archive);
        let _ = std::thread::Builder::new()
            .name("voiceinput-capture-engine".to_string())
            .spawn(move || {
                let mut engine =
                    CaptureEngine::new(config, initial_power, archive_clone, out_tx, cmd_rx);
                engine.run();
            });
        (Self { cmd_tx, archive }, out_rx)
    }

    pub fn start_stream(
        &self,
        stream_id: String,
        activation: Activation,
        pre_roll_ms: u32,
        frame_ms: u16,
    ) {
        let _ = self.cmd_tx.send(EngineCommand::StartStream {
            stream_id,
            activation,
            pre_roll_ms,
            frame_ms,
        });
    }

    pub fn stop_stream(&self, stream_id: Option<String>, reason: AudioEndReason) {
        let _ = self
            .cmd_tx
            .send(EngineCommand::StopStream { stream_id, reason });
    }

    pub fn configure(&self, config: EngineConfig) {
        let _ = self.cmd_tx.send(EngineCommand::Configure(Box::new(config)));
    }

    pub fn power_change(&self, power: PowerSource) {
        let _ = self.cmd_tx.send(EngineCommand::PowerChange(power));
    }

    pub fn system_sleep(&self) {
        let _ = self.cmd_tx.send(EngineCommand::SystemSleep);
    }

    pub fn system_wake(&self) {
        let _ = self.cmd_tx.send(EngineCommand::SystemWake);
    }

    pub fn shutdown(&self) {
        let _ = self.cmd_tx.send(EngineCommand::Shutdown);
    }

    pub fn snapshot_archive(
        &self,
        start_16k: u64,
        end_16k: u64,
    ) -> Result<ArchiveSlice, ArchiveError> {
        let ring = self.archive.lock().unwrap_or_else(|e| e.into_inner());
        ring.slice_16k_range(start_16k, end_16k)
    }

    pub fn snapshot_available_archive(&self) -> Result<ArchiveSlice, ArchiveError> {
        let ring = self.archive.lock().unwrap_or_else(|e| e.into_inner());
        ring.available_slice()
    }

    pub fn archive_info(&self) -> (u64, u64, u32, u16) {
        let ring = self.archive.lock().unwrap_or_else(|e| e.into_inner());
        (
            ring.base_native_frame(),
            ring.next_native_frame(),
            ring.native_rate(),
            ring.native_channels(),
        )
    }
}

/// Короткая проверка микрофона: 3 секунды RMS уровня через client://mic_level.
pub async fn test_microphone(
    device_id: Option<String>,
    level_tx: UnboundedSender<f32>,
) -> Result<(), String> {
    let device = device_id.unwrap_or_default();
    tokio::task::spawn_blocking(move || -> Result<(), String> {
        let host = cpal::default_host();
        let (device, _) = select_input_device(
            &host,
            if device.is_empty() {
                None
            } else {
                Some(&device)
            },
        )
        .map_err(|e| e.to_string())?;
        let supported = device
            .default_input_config()
            .map_err(|e| format!("формат устройства: {e}"))?;
        let channels = supported.channels();
        let sample_rate = supported.sample_rate().0;
        let format = supported.sample_format();
        let config: cpal::StreamConfig = supported.into();
        let (rms_tx, rms_rx) = mpsc::sync_channel::<f32>(128);
        let err_fn = |err| logger::warn("mic_test.error", format!("error={err}"));
        let stream = match format {
            SampleFormat::F32 => build_test_stream::<f32>(&device, &config, rms_tx, err_fn),
            SampleFormat::I16 => build_test_stream::<i16>(&device, &config, rms_tx, err_fn),
            SampleFormat::U16 => build_test_stream::<u16>(&device, &config, rms_tx, err_fn),
            SampleFormat::I32 => build_test_stream::<i32>(&device, &config, rms_tx, err_fn),
            SampleFormat::F64 => build_test_stream::<f64>(&device, &config, rms_tx, err_fn),
            other => Err(format!("формат {other:?} не поддержан")),
        }?;
        stream.play().map_err(|e| format!("запуск потока: {e}"))?;
        logger::info(
            "mic_test.started",
            format!("rate={sample_rate} channels={channels}"),
        );
        let start = Instant::now();
        let mut acc: f32 = 0.0;
        let mut count: usize = 0;
        let mut last_emit = Instant::now();
        while start.elapsed() < Duration::from_millis(3000) {
            match rms_rx.recv_timeout(Duration::from_millis(100)) {
                Ok(v) => {
                    acc += v * v;
                    count += 1;
                    if last_emit.elapsed() >= Duration::from_millis(60) {
                        let rms = if count > 0 {
                            (acc / count as f32).sqrt()
                        } else {
                            0.0
                        };
                        // логарифмическая шкала 0..1
                        let norm = ((20.0 * (rms + 1e-4).log10() + 60.0) / 60.0).clamp(0.0, 1.0);
                        let _ = level_tx.send(norm);
                        acc = 0.0;
                        count = 0;
                        last_emit = Instant::now();
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
        let _ = stream.pause();
        drop(stream);
        let _ = level_tx.send(0.0);
        Ok(())
    })
    .await
    .map_err(|e| format!("spawn_blocking: {e}"))?
}

fn build_test_stream<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    tx: SyncSender<f32>,
    err_fn: impl FnMut(cpal::StreamError) + Send + 'static,
) -> Result<Stream, String>
where
    T: SizedSample + Send + 'static,
    f32: FromSample<T>,
{
    let channels = config.channels;
    device
        .build_input_stream(
            config,
            move |data: &[T], _| {
                if data.is_empty() {
                    return;
                }
                let sum: f32 = data
                    .iter()
                    .map(|s| {
                        let v: f32 = f32::from_sample(*s);
                        v * v
                    })
                    .sum();
                let rms = (sum / data.len() as f32).sqrt();
                let _ = tx.try_send(rms);
                let _ = channels;
            },
            err_fn,
            None,
        )
        .map_err(|e| format!("открытие потока: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::archive::ArchiveSlice;

    #[test]
    fn device_info_serializes() {
        let info = CaptureDeviceInfo {
            id: "Микрофон MacBook Pro".into(),
            name: "Микрофон MacBook Pro".into(),
            is_default: true,
            sample_rate: 48_000,
            channels: 1,
            transport: "BuiltIn".into(),
        };
        let v = serde_json::to_value(&info).expect("ser");
        assert_eq!(v["sample_rate"], 48_000);
        assert_eq!(v["is_default"], true);
    }

    #[test]
    fn engine_maps_pre_roll_and_new_samples() {
        let session = CaptureSession {
            stream_id: "s".into(),
            activation: Activation::Hotkey,
            builder: FrameBuilder::new(),
            resampler: StreamResampler::new(48_000).expect("resampler"),
            native_rate: 48_000,
            native_channels: 1,
            archive_at_start: 48_000,
            pre_roll_samples: 4000,
            delay_native: 64,
            frames_sent: 0,
        };
        // pre-roll кадр 0 → начало pre-roll в нативном таймлайне
        assert_eq!(session.map_native(0, false), 48_000 - 12_000);
        // новый кадр сразу после pre-roll → archive_at_start + задержка
        assert_eq!(session.map_native(4000, false), 48_000 + 64);
        // сдвиг на 1 кадр 16k = 960 нативных кадров
        assert_eq!(session.map_native(4320, false), 48_000 + 64 + 960);
    }

    #[test]
    fn capture_error_display() {
        assert!(CaptureError::PermissionDenied
            .to_string()
            .contains("разрешения"));
    }

    #[test]
    fn snapshot_empty_ring_errors() {
        let ring = ArchiveRing::new(48_000, 1, 1000);
        let err = ring.slice_16k_range(0, 320);
        assert!(err.is_err());
    }

    #[test]
    fn archive_slice_type_is_reachable() {
        let slice = ArchiveSlice {
            native_rate: 48_000,
            channels: 1,
            pcm_i16: vec![0; 960],
            frames: 960,
            clipped: false,
        };
        assert_eq!(slice.frames, 960);
    }
}
