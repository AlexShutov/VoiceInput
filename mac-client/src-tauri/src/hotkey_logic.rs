use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HotkeyMode {
    Hold,
    Tap,
    Both,
}

impl HotkeyMode {
    pub fn parse(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "hold" => Self::Hold,
            "tap" | "toggle" => Self::Tap,
            _ => Self::Both,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Hold => "hold",
            Self::Tap => "tap",
            Self::Both => "both",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotkeyAction {
    Start {
        press_id: u32,
        /// true — старт по удержанию (hold), false — по toggle-жесту
        via_hold: bool,
    },
    Stop {
        press_id: u32,
        hold_ms: u32,
        /// true — стоп по отпусканию удержания, false — toggle-жест
        via_hold: bool,
    },
    Cancel,
}

impl HotkeyAction {
    pub fn press_id(&self) -> Option<u32> {
        match self {
            Self::Start { press_id, .. } | Self::Stop { press_id, .. } => Some(*press_id),
            Self::Cancel => None,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct HotkeyTimings {
    pub mode: HotkeyMode,
    pub hold_threshold_ms: u32,
    pub double_tap_ms: u32,
    pub esc_cancels: bool,
}

impl Default for HotkeyTimings {
    fn default() -> Self {
        Self {
            mode: HotkeyMode::Both,
            hold_threshold_ms: 200,
            double_tap_ms: 350,
            esc_cancels: true,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct PressState {
    press_id: u32,
    started_at_ms: u64,
    hold_started: bool,
    combo: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct ActiveRecording {
    pub press_id: u32,
    pub via_hold: bool,
}

/// Чистая логика хоткея: события клавиш/таймера → действия Start/Stop/Cancel.
/// Не зависит от CoreGraphics и таймеров; тестируется таблицей последовательностей.
#[derive(Debug, Clone)]
pub struct HotkeyMachine {
    timings: HotkeyTimings,
    press: Option<PressState>,
    recording: Option<ActiveRecording>,
    last_tap_release_ms: Option<u64>,
    next_press_id: u32,
}

impl HotkeyMachine {
    pub fn new(timings: HotkeyTimings) -> Self {
        Self {
            timings,
            press: None,
            recording: None,
            last_tap_release_ms: None,
            next_press_id: 1,
        }
    }

    pub fn timings(&self) -> HotkeyTimings {
        self.timings
    }

    pub fn update_timings(&mut self, timings: HotkeyTimings) {
        self.timings = timings;
    }

    pub fn is_recording(&self) -> bool {
        self.recording.is_some()
    }

    pub fn active_recording(&self) -> Option<ActiveRecording> {
        self.recording
    }

    pub fn is_pressed(&self) -> bool {
        self.press.is_some()
    }

    pub fn next_deadline_ms(&self) -> Option<u64> {
        let press = self.press?;
        if press.combo || press.hold_started {
            return None;
        }
        if matches!(self.timings.mode, HotkeyMode::Hold | HotkeyMode::Both) {
            Some(press.started_at_ms + u64::from(self.timings.hold_threshold_ms))
        } else {
            None
        }
    }

    pub fn on_press(&mut self, at_ms: u64) -> Vec<HotkeyAction> {
        if self.press.is_some() {
            return Vec::new();
        }
        let press_id = self.next_press_id;
        self.next_press_id = self.next_press_id.wrapping_add(1).max(1);
        self.press = Some(PressState {
            press_id,
            started_at_ms: at_ms,
            hold_started: false,
            combo: false,
        });
        Vec::new()
    }

    pub fn on_other_input(&mut self, at_ms: u64) -> Vec<HotkeyAction> {
        let _ = at_ms;
        let Some(press) = self.press.as_mut() else {
            return Vec::new();
        };
        if !press.hold_started {
            press.combo = true;
            self.last_tap_release_ms = None;
        }
        Vec::new()
    }

    pub fn on_tick(&mut self, at_ms: u64) -> Vec<HotkeyAction> {
        let Some(press) = self.press else {
            return Vec::new();
        };
        if press.combo || press.hold_started {
            return Vec::new();
        }
        if !matches!(self.timings.mode, HotkeyMode::Hold | HotkeyMode::Both) {
            return Vec::new();
        }
        let threshold = u64::from(self.timings.hold_threshold_ms);
        if at_ms.saturating_sub(press.started_at_ms) < threshold {
            return Vec::new();
        }
        if let Some(p) = self.press.as_mut() {
            p.hold_started = true;
        }
        if self.recording.is_none() {
            self.recording = Some(ActiveRecording {
                press_id: press.press_id,
                via_hold: true,
            });
            vec![HotkeyAction::Start {
                press_id: press.press_id,
                via_hold: true,
            }]
        } else {
            Vec::new()
        }
    }

    pub fn on_release(&mut self, at_ms: u64) -> Vec<HotkeyAction> {
        let Some(press) = self.press.take() else {
            return Vec::new();
        };
        let duration = at_ms.saturating_sub(press.started_at_ms);
        let threshold = u64::from(self.timings.hold_threshold_ms);
        let mut actions = Vec::new();
        if press.combo {
            return actions;
        }
        let hold_ms = duration.min(u64::from(u32::MAX)) as u32;

        if press.hold_started
            || (duration >= threshold
                && matches!(self.timings.mode, HotkeyMode::Hold | HotkeyMode::Both))
        {
            if !press.hold_started && self.recording.is_none() {
                self.recording = Some(ActiveRecording {
                    press_id: press.press_id,
                    via_hold: true,
                });
                actions.push(HotkeyAction::Start {
                    press_id: press.press_id,
                    via_hold: true,
                });
            }
            self.recording = None;
            actions.push(HotkeyAction::Stop {
                press_id: press.press_id,
                hold_ms,
                via_hold: true,
            });
            self.last_tap_release_ms = None;
            return actions;
        }

        // короткое нажатие (тап)
        match self.timings.mode {
            HotkeyMode::Hold => {
                self.last_tap_release_ms = None;
            }
            HotkeyMode::Tap => {
                self.toggle_tap(press.press_id, hold_ms, &mut actions);
                self.last_tap_release_ms = None;
            }
            HotkeyMode::Both => {
                let is_double = self
                    .last_tap_release_ms
                    .map(|prev| at_ms.saturating_sub(prev) <= u64::from(self.timings.double_tap_ms))
                    .unwrap_or(false);
                if is_double {
                    self.last_tap_release_ms = None;
                    self.toggle_tap(press.press_id, hold_ms, &mut actions);
                } else {
                    self.last_tap_release_ms = Some(at_ms);
                }
            }
        }
        actions
    }

    fn toggle_tap(&mut self, press_id: u32, hold_ms: u32, actions: &mut Vec<HotkeyAction>) {
        if self.recording.is_some() {
            self.recording = None;
            actions.push(HotkeyAction::Stop {
                press_id,
                hold_ms,
                via_hold: false,
            });
        } else {
            self.recording = Some(ActiveRecording {
                press_id,
                via_hold: false,
            });
            actions.push(HotkeyAction::Start {
                press_id,
                via_hold: false,
            });
        }
    }

    pub fn on_cancel_key(&mut self, at_ms: u64) -> Vec<HotkeyAction> {
        let _ = at_ms;
        if !self.timings.esc_cancels {
            return Vec::new();
        }
        if self.recording.is_some() {
            self.recording = None;
            self.last_tap_release_ms = None;
            vec![HotkeyAction::Cancel]
        } else {
            Vec::new()
        }
    }

    /// Внешняя отмена записи (например, ошибка conflict от сервера).
    pub fn force_reset_recording(&mut self) {
        self.recording = None;
        self.last_tap_release_ms = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn both() -> HotkeyMachine {
        HotkeyMachine::new(HotkeyTimings::default())
    }

    fn hold_mode() -> HotkeyMachine {
        HotkeyMachine::new(HotkeyTimings {
            mode: HotkeyMode::Hold,
            ..HotkeyTimings::default()
        })
    }

    fn tap_mode() -> HotkeyMachine {
        HotkeyMachine::new(HotkeyTimings {
            mode: HotkeyMode::Tap,
            ..HotkeyTimings::default()
        })
    }

    #[test]
    fn both_hold_starts_at_threshold_not_before() {
        let mut m = both();
        assert!(m.on_press(1000).is_empty());
        assert_eq!(m.next_deadline_ms(), Some(1200));
        assert!(m.on_tick(1199).is_empty());
        assert!(!m.is_recording());
        let acts = m.on_tick(1200);
        assert_eq!(
            acts,
            vec![HotkeyAction::Start {
                press_id: 1,
                via_hold: true
            }]
        );
        assert!(m.is_recording());
        let acts = m.on_release(1500);
        assert_eq!(
            acts,
            vec![HotkeyAction::Stop {
                press_id: 1,
                hold_ms: 500,
                via_hold: true
            }]
        );
        assert!(!m.is_recording());
    }

    #[test]
    fn both_release_after_threshold_without_tick_emits_start_then_stop() {
        let mut m = both();
        m.on_press(0);
        let acts = m.on_release(250);
        assert_eq!(
            acts,
            vec![
                HotkeyAction::Start {
                    press_id: 1,
                    via_hold: true
                },
                HotkeyAction::Stop {
                    press_id: 1,
                    hold_ms: 250,
                    via_hold: true
                }
            ]
        );
    }

    #[test]
    fn both_single_tap_does_nothing() {
        let mut m = both();
        m.on_press(100);
        let acts = m.on_release(180);
        assert!(acts.is_empty());
        assert!(!m.is_recording());
    }

    #[test]
    fn both_double_tap_starts_and_stops() {
        let mut m = both();
        m.on_press(50);
        assert!(m.on_release(100).is_empty());
        m.on_press(200);
        let acts = m.on_release(280);
        assert_eq!(
            acts,
            vec![HotkeyAction::Start {
                press_id: 2,
                via_hold: false
            }]
        );
        assert!(m.is_recording());

        m.on_press(1000);
        assert!(m.on_release(1080).is_empty());
        m.on_press(1300);
        let acts = m.on_release(1380);
        assert_eq!(
            acts,
            vec![HotkeyAction::Stop {
                press_id: 4,
                hold_ms: 80,
                via_hold: false
            }]
        );
        assert!(!m.is_recording());
    }

    #[test]
    fn both_two_taps_too_far_apart_do_not_toggle() {
        let mut m = both();
        m.on_press(100);
        assert!(m.on_release(150).is_empty());
        m.on_press(600); // 450 мс после прошлого отпускания > 350
        assert!(m.on_release(650).is_empty());
        assert!(!m.is_recording());
    }

    #[test]
    fn both_triple_tap_starts_once_then_ignores_third_single() {
        let mut m = both();
        m.on_press(0);
        m.on_release(50);
        m.on_press(100);
        let acts = m.on_release(150);
        assert_eq!(acts.len(), 1);
        assert!(m.is_recording());
        m.on_press(300); // 150 мс после прошлого тапа, но это одиночный тап в новом окне
        assert!(m.on_release(350).is_empty());
        assert!(m.is_recording());
    }

    #[test]
    fn both_combo_alt_key_cancels_hold_start_and_tap() {
        let mut m = both();
        m.on_press(100);
        m.on_other_input(150);
        assert_eq!(m.next_deadline_ms(), None);
        assert!(m.on_tick(500).is_empty());
        assert!(m.on_release(550).is_empty());
        assert!(!m.is_recording());
        assert!(m.last_tap_release_ms.is_none());
    }

    #[test]
    fn hold_mode_ignores_tap() {
        let mut m = hold_mode();
        m.on_press(0);
        assert!(m.on_release(100).is_empty());
        assert!(!m.is_recording());
    }

    #[test]
    fn tap_mode_single_tap_toggles() {
        let mut m = tap_mode();
        assert_eq!(m.next_deadline_ms(), None);
        m.on_press(0);
        let acts = m.on_release(80);
        assert_eq!(
            acts,
            vec![HotkeyAction::Start {
                press_id: 1,
                via_hold: false
            }]
        );
        assert!(m.is_recording());
        m.on_press(500);
        let acts = m.on_release(560);
        assert_eq!(
            acts,
            vec![HotkeyAction::Stop {
                press_id: 2,
                hold_ms: 60,
                via_hold: false
            }]
        );
        assert!(!m.is_recording());
    }

    #[test]
    fn esc_cancels_active_recording_only() {
        let mut m = both();
        assert!(m.on_cancel_key(100).is_empty());
        m.on_press(0);
        m.on_release(50);
        m.on_press(100);
        m.on_release(150);
        assert!(m.is_recording());
        let acts = m.on_cancel_key(200);
        assert_eq!(acts, vec![HotkeyAction::Cancel]);
        assert!(!m.is_recording());
        assert!(m.on_cancel_key(300).is_empty());
    }

    #[test]
    fn hold_while_toggle_recording_does_not_duplicate_start() {
        let mut m = both();
        m.on_press(0);
        m.on_release(50);
        m.on_press(100);
        m.on_release(150); // toggle start
        assert!(m.is_recording());
        m.on_press(500);
        assert!(m.on_tick(700).is_empty()); // запись уже активна — второй Start не шлём
        let acts = m.on_release(900);
        assert_eq!(
            acts,
            vec![HotkeyAction::Stop {
                press_id: 3,
                hold_ms: 400,
                via_hold: true
            }]
        );
        assert!(!m.is_recording());
    }

    #[test]
    fn press_ids_increment_across_gestures() {
        let mut m = tap_mode();
        for i in 0..3 {
            m.on_press(u64::from(i) * 1000);
            let acts = m.on_release(u64::from(i) * 1000 + 50);
            assert_eq!(acts[0].press_id(), Some(i + 1));
        }
    }
}
