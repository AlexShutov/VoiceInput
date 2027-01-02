use crate::error::ProtocolError;
use serde::{Deserialize, Serialize};
use std::fmt;
use uuid::Uuid;

/// New identifier (UUID v7, time-sortable), used for prompt_id/transcript_id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct NewId(pub Uuid);

impl NewId {
    /// Generate a new UUID v7.
    pub fn generate() -> Self {
        Self(Uuid::now_v7())
    }

    /// Parse canonical UUID string (lowercase, hyphenated).
    pub fn parse(s: &str) -> Result<Self, ProtocolError> {
        validate_uuid(s).map(Self)?;
        Uuid::parse_str(s)
            .map(Self)
            .map_err(|_| ProtocolError::validation("id", format!("invalid UUID: {s}")))
    }

    pub fn as_uuid(&self) -> Uuid {
        self.0
    }

    pub fn to_canonical(&self) -> String {
        self.0.hyphenated().to_string()
    }
}

impl fmt::Display for NewId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0.hyphenated())
    }
}

impl From<Uuid> for NewId {
    fn from(u: Uuid) -> Self {
        Self(u)
    }
}

/// Validate canonical UUID string (lowercase, hyphenated, version 4 or 7 or any valid UUID).
pub fn validate_uuid(s: &str) -> Result<Uuid, ProtocolError> {
    if s.len() != 36 {
        return Err(ProtocolError::bad_message(
            "uuid",
            format!("invalid UUID length: {s}"),
        ));
    }
    let bytes = s.as_bytes();
    for (i, b) in bytes.iter().enumerate() {
        let is_hyphen = matches!(i, 8 | 13 | 18 | 23);
        if is_hyphen {
            if *b != b'-' {
                return Err(ProtocolError::bad_message(
                    "uuid",
                    format!("invalid UUID: {s}"),
                ));
            }
        } else {
            let ok = b.is_ascii_digit() || (b'a'..=b'f').contains(b);
            if !ok {
                return Err(ProtocolError::bad_message(
                    "uuid",
                    format!("UUID must be canonical lowercase: {s}"),
                ));
            }
        }
    }
    Uuid::parse_str(s).map_err(|_| ProtocolError::bad_message("uuid", format!("invalid UUID: {s}")))
}

pub fn is_valid_uuid(s: &str) -> bool {
    validate_uuid(s).is_ok()
}

/// device_id: `^[a-z0-9][a-z0-9-]{1,31}$`.
pub fn is_valid_device_id(s: &str) -> bool {
    let bytes = s.as_bytes();
    if !(2..=32).contains(&bytes.len()) {
        return false;
    }
    let first = bytes[0];
    if !(first.is_ascii_lowercase() || first.is_ascii_digit()) {
        return false;
    }
    bytes[1..]
        .iter()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-')
}

/// zone: `^[a-z]{2,16}$` (MVP mac/win).
pub fn is_valid_zone(s: &str) -> bool {
    let len = s.len();
    (2..=16).contains(&len) && s.bytes().all(|b| b.is_ascii_lowercase())
}

/// Language tag format only (BCP-47-like, e.g. en, ru, uk, pt-BR).
/// The allowed set is validated by the hub against config (`allowed_languages`).
pub fn is_valid_language(s: &str) -> bool {
    if !(2..=16).contains(&s.len()) {
        return false;
    }
    let mut parts = s.split('-');
    let Some(first) = parts.next() else {
        return false;
    };
    if !(2..=3).contains(&first.len()) || !first.bytes().all(|b| b.is_ascii_lowercase()) {
        return false;
    }
    parts.all(|p| {
        (2..=8).contains(&p.len())
            && p.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
            && p.bytes()
                .next()
                .map(|b| b.is_ascii_alphanumeric())
                .unwrap_or(false)
    })
}

/// Format validation used by the crate; value validation belongs to the hub.
pub fn client_language_allowed(s: &str) -> bool {
    is_valid_language(s)
}
