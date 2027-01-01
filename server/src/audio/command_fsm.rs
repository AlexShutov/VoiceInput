use std::cell::RefCell;

use statig::blocking::StateMachine;
use statig::prelude::*;

use crate::audio::commands::PhraseMatch;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommandEvent {
    StartDetected(PhraseMatch),
    StopDetected(PhraseMatch),
    StartRejected,
    AutoEnterConfirmed(PhraseMatch),
    StopGraceElapsed,
    Cancel,
    FinalizeStarted,
    FinalizeDone,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommandEffect {
    Start {
        phrase: PhraseMatch,
    },
    StartGraceStop {
        phrase: PhraseMatch,
    },
    Finalize {
        phrase: PhraseMatch,
        auto_enter: bool,
    },
}

#[derive(Debug, Default)]
pub struct CommandSession {
    pending_stop: RefCell<Option<PhraseMatch>>,
    effect: RefCell<Option<CommandEffect>>,
}

impl CommandSession {
    fn set_effect(&self, effect: CommandEffect) {
        *self.effect.borrow_mut() = Some(effect);
    }

    fn take_effect(&self) -> Option<CommandEffect> {
        self.effect.borrow_mut().take()
    }
}

#[state_machine(
    initial = "State::idle()",
    state(derive(Debug, Clone, Copy, PartialEq, Eq)),
    superstate(derive(Debug, Clone, Copy, PartialEq, Eq))
)]
impl CommandSession {
    #[state]
    fn idle(&mut self, event: &CommandEvent) -> Outcome<State> {
        match event {
            CommandEvent::StartDetected(phrase) => {
                self.set_effect(CommandEffect::Start {
                    phrase: phrase.clone(),
                });
                Transition(State::recording())
            }
            _ => Handled,
        }
    }

    #[state]
    fn recording(&mut self, event: &CommandEvent) -> Outcome<State> {
        match event {
            // Повторная команда старта во время ввода не перезапускает промпт.
            CommandEvent::StartDetected(_) => Handled,
            CommandEvent::StartRejected => Transition(State::idle()),
            CommandEvent::StopDetected(phrase) => {
                if phrase.auto_enter {
                    *self.pending_stop.borrow_mut() = None;
                    self.set_effect(CommandEffect::Finalize {
                        phrase: phrase.clone(),
                        auto_enter: true,
                    });
                    Transition(State::finishing())
                } else {
                    *self.pending_stop.borrow_mut() = Some(phrase.clone());
                    self.set_effect(CommandEffect::StartGraceStop {
                        phrase: phrase.clone(),
                    });
                    Transition(State::stopping())
                }
            }
            CommandEvent::Cancel => Transition(State::idle()),
            CommandEvent::FinalizeStarted => {
                *self.pending_stop.borrow_mut() = None;
                Transition(State::finishing())
            }
            _ => Handled,
        }
    }

    #[state]
    fn stopping(&mut self, event: &CommandEvent) -> Outcome<State> {
        match event {
            CommandEvent::StartDetected(_) => Handled,
            CommandEvent::StopDetected(phrase) if phrase.auto_enter => {
                *self.pending_stop.borrow_mut() = None;
                self.set_effect(CommandEffect::Finalize {
                    phrase: phrase.clone(),
                    auto_enter: true,
                });
                Transition(State::finishing())
            }
            CommandEvent::AutoEnterConfirmed(phrase) => {
                *self.pending_stop.borrow_mut() = None;
                self.set_effect(CommandEffect::Finalize {
                    phrase: phrase.clone(),
                    auto_enter: true,
                });
                Transition(State::finishing())
            }
            CommandEvent::StopGraceElapsed => {
                let phrase = self.pending_stop.borrow_mut().take();
                if let Some(phrase) = phrase {
                    self.set_effect(CommandEffect::Finalize {
                        phrase,
                        auto_enter: false,
                    });
                }
                Transition(State::finishing())
            }
            CommandEvent::Cancel => {
                *self.pending_stop.borrow_mut() = None;
                Transition(State::idle())
            }
            CommandEvent::FinalizeStarted => {
                *self.pending_stop.borrow_mut() = None;
                Transition(State::finishing())
            }
            _ => Handled,
        }
    }

    #[state]
    fn finishing(&mut self, event: &CommandEvent) -> Outcome<State> {
        match event {
            CommandEvent::FinalizeDone | CommandEvent::Cancel => {
                *self.pending_stop.borrow_mut() = None;
                Transition(State::idle())
            }
            _ => Handled,
        }
    }
}

pub struct CommandFsm {
    machine: StateMachine<CommandSession>,
}

impl Default for CommandFsm {
    fn default() -> Self {
        Self::new()
    }
}

impl CommandFsm {
    pub fn new() -> Self {
        Self {
            machine: CommandSession::default().state_machine(),
        }
    }

    pub fn handle(&mut self, event: &CommandEvent) -> Option<CommandEffect> {
        self.machine.handle(event);
        self.machine.inner().take_effect()
    }

    pub fn pending_stop(&self) -> Option<PhraseMatch> {
        self.machine.inner().pending_stop.borrow().as_ref().cloned()
    }

    pub fn in_idle(&self) -> bool {
        matches!(self.machine.state(), State::Idle {})
    }

    pub fn in_recording(&self) -> bool {
        matches!(self.machine.state(), State::Recording {})
    }

    pub fn in_stopping(&self) -> bool {
        matches!(self.machine.state(), State::Stopping {})
    }

    pub fn in_finishing(&self) -> bool {
        matches!(self.machine.state(), State::Finishing {})
    }

    pub fn is_capturing_commands(&self) -> bool {
        self.in_recording() || self.in_stopping()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::commands::PhraseKind;

    fn phrase(auto_enter: bool) -> PhraseMatch {
        PhraseMatch {
            kind: PhraseKind::Stop,
            phrase_index: 0,
            start_sample: 1000,
            end_sample: 2000,
            normalized_words: vec!["конец".into(), "промпта".into()],
            auto_enter,
        }
    }

    #[test]
    fn start_only_from_idle_and_ignored_while_recording() {
        let mut fsm = CommandFsm::new();
        assert!(fsm.in_idle());
        let effect = fsm.handle(&CommandEvent::StartDetected(phrase(false)));
        assert!(matches!(effect, Some(CommandEffect::Start { .. })));
        assert!(fsm.in_recording());
        // Повторная команда старта во время ввода не перезапускает поток.
        assert_eq!(
            fsm.handle(&CommandEvent::StartDetected(phrase(false))),
            None
        );
        assert!(fsm.in_recording());
        // Отказ старта (лимит/конфликт) возвращает в Idle.
        assert_eq!(fsm.handle(&CommandEvent::StartRejected), None);
        assert!(fsm.in_idle());
    }

    #[test]
    fn stop_waits_grace_then_finalizes_without_auto_enter() {
        let mut fsm = CommandFsm::new();
        let _ = fsm.handle(&CommandEvent::StartDetected(phrase(false)));
        let effect = fsm.handle(&CommandEvent::StopDetected(phrase(false)));
        assert!(matches!(effect, Some(CommandEffect::StartGraceStop { .. })));
        assert!(fsm.in_stopping());
        assert!(fsm.pending_stop().is_some());
        // Start во время окна ожидания суффикса тоже игнорируется.
        assert_eq!(
            fsm.handle(&CommandEvent::StartDetected(phrase(false))),
            None
        );
        let effect = fsm.handle(&CommandEvent::StopGraceElapsed);
        match effect {
            Some(CommandEffect::Finalize { auto_enter, .. }) => assert!(!auto_enter),
            other => panic!("expected finalize, got {other:?}"),
        }
        assert!(fsm.in_finishing());
        assert!(fsm.pending_stop().is_none());
        assert_eq!(fsm.handle(&CommandEvent::FinalizeDone), None);
        assert!(fsm.in_idle());
        // Новый старт после FinalizeDone запрещает повторный старт во время ожидания стопа.
        let _ = fsm.handle(&CommandEvent::StartDetected(phrase(false)));
        let _ = fsm.handle(&CommandEvent::StopDetected(phrase(false)));
        assert_eq!(
            fsm.handle(&CommandEvent::StartDetected(phrase(false))),
            None
        );
        assert!(fsm.in_stopping());
    }

    #[test]
    fn auto_enter_stop_finalizes_immediately_and_suffix_confirms() {
        let mut fsm = CommandFsm::new();
        let _ = fsm.handle(&CommandEvent::StartDetected(phrase(false)));
        let effect = fsm.handle(&CommandEvent::StopDetected(phrase(true)));
        match effect {
            Some(CommandEffect::Finalize { auto_enter, .. }) => assert!(auto_enter),
            other => panic!("expected auto finalize, got {other:?}"),
        }
        assert!(fsm.in_finishing());

        let mut fsm = CommandFsm::new();
        let _ = fsm.handle(&CommandEvent::StartDetected(phrase(false)));
        let _ = fsm.handle(&CommandEvent::StopDetected(phrase(false)));
        let mut suffix = phrase(true);
        suffix.end_sample = 4500;
        let effect = fsm.handle(&CommandEvent::AutoEnterConfirmed(suffix));
        match effect {
            Some(CommandEffect::Finalize { phrase, auto_enter }) => {
                assert!(auto_enter);
                assert_eq!(phrase.end_sample, 4500);
            }
            other => panic!("expected suffix finalize, got {other:?}"),
        }
        assert!(fsm.in_finishing());
    }

    #[test]
    fn cancel_and_finalize_done_reset_to_idle() {
        let mut fsm = CommandFsm::new();
        let _ = fsm.handle(&CommandEvent::StartDetected(phrase(false)));
        let _ = fsm.handle(&CommandEvent::StopDetected(phrase(false)));
        assert!(fsm.in_stopping());
        assert_eq!(fsm.handle(&CommandEvent::Cancel), None);
        assert!(fsm.in_idle());
        assert!(fsm.pending_stop().is_none());
    }
}
