//! WIN-01 hold mode (right Ctrl): drafts go to HUD, field printing happens only on release.
//! WIN-08: up always carries press_id/hold_ms; via_hold distinguishes tap/toggle.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotkeyMode {
    TapToggle,
    HoldToTalk,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HotkeyEvent {
    Press { press_id: u32, at_ms: u64 },
    Release { press_id: u32, at_ms: u64 },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HotkeyAction {
    Start { press_id: u32, mode: HotkeyMode },
    Stop { press_id: u32, hold_ms: u32, via_hold: bool },
    Cancel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Idle,
    Recording { press_id: u32, started_ms: u64, via_hold: bool },
}

pub struct HotkeyMachine {
    pub mode: HotkeyMode,
    state: State,
}

impl HotkeyMachine {
    pub fn new(mode: HotkeyMode) -> Self {
        Self { mode, state: State::Idle }
    }

    pub fn state(&self) -> State {
        self.state
    }

    /// WIN-01: while holding right Ctrl the draft is HUD-only; live field
    /// printing is enabled only for tap/toggle mode.
    pub fn live_field_preview_enabled(&self) -> bool {
        self.mode == HotkeyMode::TapToggle
            || matches!(self.state, State::Recording { via_hold: false, .. })
    }

    pub fn on_event(&mut self, ev: HotkeyEvent) -> Option<HotkeyAction> {
        match (&self.state, ev) {
            (State::Idle, HotkeyEvent::Press { press_id, at_ms }) => {
                let via_hold = self.mode == HotkeyMode::HoldToTalk;
                self.state = State::Recording { press_id, started_ms: at_ms, via_hold };
                Some(HotkeyAction::Start { press_id, mode: self.mode })
            }
            (State::Recording { press_id, started_ms, via_hold }, HotkeyEvent::Release { press_id: p2, at_ms }) => {
                if *press_id != p2 {
                    return None;
                }
                let hold_ms = at_ms.saturating_sub(*started_ms) as u32;
                let via_hold = *via_hold;
                self.state = State::Idle;
                Some(HotkeyAction::Stop { press_id: p2, hold_ms, via_hold })
            }
            // Tap-toggle: second press stops.
            (State::Recording { press_id, started_ms, via_hold: false }, HotkeyEvent::Press { press_id: p2, at_ms }) => {
                let hold_ms = at_ms.saturating_sub(*started_ms) as u32;
                self.state = State::Idle;
                Some(HotkeyAction::Stop { press_id: p2, hold_ms, via_hold: false })
            }
            _ => None,
        }
    }

    pub fn cancel(&mut self) -> Option<HotkeyAction> {
        if matches!(self.state, State::Recording { .. }) {
            self.state = State::Idle;
            Some(HotkeyAction::Cancel)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn win01_hold_shows_hud_only_until_release() {
        let mut m = HotkeyMachine::new(HotkeyMode::HoldToTalk);
        assert_eq!(m.state(), State::Idle);
        let act = m.on_event(HotkeyEvent::Press { press_id: 7, at_ms: 1000 }).unwrap();
        assert_eq!(act, HotkeyAction::Start { press_id: 7, mode: HotkeyMode::HoldToTalk });
        assert!(!m.live_field_preview_enabled());
        let stop = m.on_event(HotkeyEvent::Release { press_id: 7, at_ms: 1900 }).unwrap();
        assert_eq!(stop, HotkeyAction::Stop { press_id: 7, hold_ms: 900, via_hold: true });
        assert_eq!(m.state(), State::Idle);
    }

    #[test]
    fn win01_tap_toggle_live_preview_enabled() {
        let mut m = HotkeyMachine::new(HotkeyMode::TapToggle);
        m.on_event(HotkeyEvent::Press { press_id: 1, at_ms: 10 }).unwrap();
        assert!(m.live_field_preview_enabled());
        let stop = m.on_event(HotkeyEvent::Press { press_id: 2, at_ms: 1010 }).unwrap();
        assert_eq!(stop, HotkeyAction::Stop { press_id: 2, hold_ms: 1000, via_hold: false });
        // mismatched release ignored
        assert!(m.on_event(HotkeyEvent::Release { press_id: 99, at_ms: 1100 }).is_none());
    }

    #[test]
    fn win03_ack_accepts_preview_submitted() {
        use voiceinput_protocol::msg::TextAckPayload;
        use voiceinput_protocol::Validate;
        let ack = TextAckPayload {
            prompt_id: voiceinput_protocol::NewId::generate().to_string(),
            ok: true,
            method: Some("preview_submitted".into()),
            duplicate: Some(false),
            error: None,
        };
        assert!(ack.validate().is_ok());
    }
}
