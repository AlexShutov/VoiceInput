use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::logger;
use crate::platform_mac;
use crate::strategy::PowerSource;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum InputKind {
    Keyboard,
    Mouse,
    Trackpad,
    Touch,
    Other,
    None,
}

impl InputKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Keyboard => "keyboard",
            Self::Mouse => "mouse",
            Self::Trackpad => "trackpad",
            Self::Touch => "touch",
            Self::Other => "other",
            Self::None => "none",
        }
    }

    pub fn as_u8(self) -> u8 {
        match self {
            Self::Keyboard => 1,
            Self::Mouse => 2,
            Self::Trackpad => 3,
            Self::Touch => 4,
            Self::Other => 5,
            Self::None => 0,
        }
    }

    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Keyboard,
            2 => Self::Mouse,
            3 => Self::Trackpad,
            4 => Self::Touch,
            5 => Self::Other,
            _ => Self::None,
        }
    }

    pub fn from_event_type(event_type: u32) -> Self {
        use crate::platform_mac::{
            K_CG_FLAGS_CHANGED, K_CG_KEY_DOWN, K_CG_KEY_UP, K_CG_LEFT_MOUSE_DOWN,
            K_CG_LEFT_MOUSE_UP, K_CG_MOUSE_MOVED, K_CG_OTHER_MOUSE_DOWN, K_CG_OTHER_MOUSE_UP,
            K_CG_RIGHT_MOUSE_DOWN, K_CG_RIGHT_MOUSE_UP, K_CG_SCROLL_WHEEL,
        };
        match event_type {
            K_CG_KEY_DOWN | K_CG_KEY_UP | K_CG_FLAGS_CHANGED => Self::Keyboard,
            K_CG_LEFT_MOUSE_DOWN
            | K_CG_LEFT_MOUSE_UP
            | K_CG_RIGHT_MOUSE_DOWN
            | K_CG_RIGHT_MOUSE_UP
            | K_CG_OTHER_MOUSE_DOWN
            | K_CG_OTHER_MOUSE_UP => Self::Mouse,
            K_CG_MOUSE_MOVED | K_CG_SCROLL_WHEEL => Self::Mouse,
            _ => Self::Other,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActivitySample {
    pub idle_ms: u32,
    pub last_input: InputKind,
    pub screen_locked: bool,
    pub on_ac_power: Option<bool>,
}

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum ActivityError {
    #[error("API активности недоступно: {0}")]
    Unavailable(String),
}

pub trait ActivityMonitor: Send + Sync {
    fn sample(&self) -> Result<ActivitySample, ActivityError>;
}

/// Перевод секунд из CGEventSourceSecondsSinceLastEventType в миллисекунды с насыщением.
pub fn idle_ms_from_seconds(seconds: f64) -> Result<u32, ActivityError> {
    if !seconds.is_finite() || seconds < 0.0 {
        return Err(ActivityError::Unavailable(format!(
            "некорректное значение {seconds}"
        )));
    }
    let ms = seconds * 1000.0;
    if ms >= f64::from(u32::MAX) {
        Ok(u32::MAX)
    } else {
        Ok(ms as u32)
    }
}

pub fn fallback_input_kind(idle_ms: u32) -> InputKind {
    if idle_ms < 1000 {
        InputKind::Other
    } else {
        InputKind::None
    }
}

pub fn classify_event_input(event_type: u32) -> InputKind {
    InputKind::from_event_type(event_type)
}

#[derive(Debug, Clone)]
pub struct MacActivityMonitor {
    last_input: Arc<AtomicU8>,
}

impl MacActivityMonitor {
    pub fn new() -> Self {
        Self {
            last_input: Arc::new(AtomicU8::new(InputKind::None.as_u8())),
        }
    }

    pub fn last_input_handle(&self) -> Arc<AtomicU8> {
        Arc::clone(&self.last_input)
    }

    pub fn record_event(&self, event_type: u32) {
        let kind = classify_event_input(event_type);
        self.last_input.store(kind.as_u8(), Ordering::Relaxed);
    }
}

impl Default for MacActivityMonitor {
    fn default() -> Self {
        Self::new()
    }
}

impl ActivityMonitor for MacActivityMonitor {
    fn sample(&self) -> Result<ActivitySample, ActivityError> {
        let seconds = platform_mac::seconds_since_last_hid_event().ok_or_else(|| {
            ActivityError::Unavailable("CGEventSourceSecondsSinceLastEventType".to_string())
        })?;
        let idle_ms = idle_ms_from_seconds(seconds)?;
        let stored = InputKind::from_u8(self.last_input.load(Ordering::Relaxed));
        let last_input = if stored == InputKind::None {
            fallback_input_kind(idle_ms)
        } else if idle_ms > 5000 {
            InputKind::None
        } else {
            stored
        };
        Ok(ActivitySample {
            idle_ms,
            last_input,
            screen_locked: platform_mac::is_screen_locked(),
            on_ac_power: Some(platform_mac::current_power_source() == PowerSource::Ac),
        })
    }
}

/// Мониторинг питания: опрашивает источник питания и сообщает о переключениях AC/батарея.
pub fn spawn_power_watcher(tx: tokio::sync::mpsc::UnboundedSender<PowerSource>) {
    let _ = std::thread::Builder::new()
        .name("voiceinput-power-watcher".to_string())
        .spawn(move || {
            let mut last: Option<PowerSource> = None;
            loop {
                let current = platform_mac::current_power_source();
                if last != Some(current) {
                    logger::info(
                        "power.source",
                        format!(
                            "source={}",
                            if current == PowerSource::Ac {
                                "ac"
                            } else {
                                "battery"
                            }
                        ),
                    );
                    last = Some(current);
                    if tx.send(current).is_err() {
                        break;
                    }
                }
                std::thread::sleep(Duration::from_millis(1500));
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_ms_conversion_and_saturation() {
        assert_eq!(idle_ms_from_seconds(0.0), Ok(0));
        assert_eq!(idle_ms_from_seconds(0.42), Ok(420));
        assert_eq!(idle_ms_from_seconds(1e9), Ok(u32::MAX));
        assert!(idle_ms_from_seconds(f64::NAN).is_err());
        assert!(idle_ms_from_seconds(-1.0).is_err());
        assert!(idle_ms_from_seconds(f64::INFINITY).is_err());
    }

    #[test]
    fn fallback_input_kind_by_idle() {
        assert_eq!(fallback_input_kind(0), InputKind::Other);
        assert_eq!(fallback_input_kind(999), InputKind::Other);
        assert_eq!(fallback_input_kind(1000), InputKind::None);
    }

    #[test]
    fn event_type_classification() {
        assert_eq!(
            classify_event_input(platform_mac::K_CG_KEY_DOWN),
            InputKind::Keyboard
        );
        assert_eq!(
            classify_event_input(platform_mac::K_CG_FLAGS_CHANGED),
            InputKind::Keyboard
        );
        assert_eq!(
            classify_event_input(platform_mac::K_CG_LEFT_MOUSE_DOWN),
            InputKind::Mouse
        );
        assert_eq!(
            classify_event_input(platform_mac::K_CG_MOUSE_MOVED),
            InputKind::Mouse
        );
        assert_eq!(
            classify_event_input(platform_mac::K_CG_SCROLL_WHEEL),
            InputKind::Mouse
        );
        assert_eq!(classify_event_input(9999), InputKind::Other);
    }

    #[test]
    fn input_kind_u8_roundtrip() {
        for k in [
            InputKind::Keyboard,
            InputKind::Mouse,
            InputKind::Trackpad,
            InputKind::Touch,
            InputKind::Other,
            InputKind::None,
        ] {
            assert_eq!(InputKind::from_u8(k.as_u8()), k);
        }
        let json = serde_json::to_string(&InputKind::Keyboard).expect("ser");
        assert_eq!(json, "\"keyboard\"");
    }
}
