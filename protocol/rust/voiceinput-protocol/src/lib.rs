//! VoiceInput protocol crate (v1).
//!
//! Shared contract between server, clients, puck firmware and Hermes:
//! constants, binary audio frames, WS messages, HTTP DTOs, identifiers and errors.
//! Contains only types/serialization/validation, no network logic.

pub use error::{ErrorCode, ProtocolError};
pub use ids::NewId;

pub mod audio;
pub mod error;
pub mod http;
pub mod ids;
pub mod msg;

/// Protocol major version (envelope `"v"` field and audio frame header `version`).
pub const PROTOCOL_VERSION: u16 = 1;

/// Audio frame header magic: on the wire bytes are `'V' 'I' 'A' '1'`.
pub const AUDIO_MAGIC: u32 = 0x3141_4956;

/// Stream sample rate, Hz (fixed in v1).
pub const SAMPLE_RATE_HZ: u32 = 16_000;

/// Audio frame duration, ms (fixed contract for sources).
pub const FRAME_MS: u16 = 20;

/// Samples per channel per frame.
pub const SAMPLES_PER_FRAME: usize = 320;

/// Binary audio frame header length, bytes.
pub const AUDIO_HEADER_LEN: usize = 20;

/// Maximum binary WS frame size accepted by the server, bytes.
pub const MAX_FRAME_BYTES: usize = 4096;

/// Maximum JSON WS message size, bytes.
pub const MAX_JSON_MESSAGE_BYTES: usize = 16 * 1024;

/// Trait implemented by wire payloads/DTOs that can be validated.
pub trait Validate {
    fn validate(&self) -> Result<(), ProtocolError>;
}

/// Validate a message envelope: v must be 1 and type non-empty.
pub fn validate_envelope(v: u16, typ: &str) -> Result<(), ProtocolError> {
    if v != PROTOCOL_VERSION {
        return Err(ProtocolError::new(
            ErrorCode::ProtocolVersionUnsupported,
            format!("Unsupported protocol version {v}, expected {PROTOCOL_VERSION}"),
        ));
    }
    if typ.trim().is_empty() {
        return Err(ProtocolError::bad_message(
            "type",
            "type must be a non-empty string",
        ));
    }
    Ok(())
}
