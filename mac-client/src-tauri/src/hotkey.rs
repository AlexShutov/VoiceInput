use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU8, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use tokio::sync::mpsc::UnboundedSender;

use crate::activity::InputKind;
use crate::config::HotkeyConfig as ConfigHotkey;
use crate::hotkey_logic::{HotkeyAction, HotkeyMachine, HotkeyMode, HotkeyTimings};
use crate::logger;
use crate::platform_mac;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HotkeyEvent {
    Start {
        press_id: u32,
        via_hold: bool,
    },
    Stop {
        press_id: u32,
        hold_ms: u32,
        via_hold: bool,
    },
    Cancel,
    /// Пользователь нажал Enter во время диктовки (текст мог быть отправлен из поля ввода).
    Submit,
}

impl From<HotkeyAction> for HotkeyEvent {
    fn from(action: HotkeyAction) -> Self {
        match action {
            HotkeyAction::Start { press_id, via_hold } => Self::Start { press_id, via_hold },
            HotkeyAction::Stop {
                press_id,
                hold_ms,
                via_hold,
            } => Self::Stop {
                press_id,
                hold_ms,
                via_hold,
            },
            HotkeyAction::Cancel => Self::Cancel,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HotkeyCaptured {
    pub keycode: u16,
    pub is_modifier: bool,
    pub side: Option<String>,
    pub label: String,
    pub modifiers: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModifierSide {
    Left,
    Right,
}

#[derive(Debug, Clone)]
pub struct HotkeyRuntimeConfig {
    pub enabled: bool,
    pub keycode: u16,
    pub is_modifier: bool,
    pub modifiers: u32,
    pub timings: HotkeyTimings,
}

impl From<&ConfigHotkey> for HotkeyRuntimeConfig {
    fn from(cfg: &ConfigHotkey) -> Self {
        Self {
            enabled: cfg.enabled,
            keycode: cfg.keycode,
            is_modifier: cfg.is_modifier,
            modifiers: cfg.modifiers,
            timings: HotkeyTimings {
                mode: HotkeyMode::parse(&cfg.mode),
                hold_threshold_ms: cfg.hold_threshold_ms,
                double_tap_ms: cfg.double_tap_ms,
                esc_cancels: cfg.esc_cancels,
            },
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum HotkeyError {
    #[error("нет разрешения Input Monitoring/Accessibility для event tap")]
    PermissionDenied,
    #[error("не удалось создать event tap: {0}")]
    TapCreation(String),
    #[error("сервис хоткея уже запущен")]
    AlreadyRunning,
    #[error("сервис хоткея не запущен")]
    NotRunning,
}

pub trait HotkeyService: Send {
    fn start(&mut self, tx: UnboundedSender<HotkeyEvent>) -> Result<(), HotkeyError>;
    fn stop(&mut self);
    fn update_config(&mut self, cfg: HotkeyRuntimeConfig) -> Result<(), HotkeyError>;
    fn is_active(&self) -> bool;
}

#[derive(Debug, Clone, Copy)]
struct RawTapEvent {
    event_type: u32,
    keycode: u16,
    flags: u64,
}

struct TapContext {
    sender: SyncSender<RawTapEvent>,
    last_input: Arc<AtomicU8>,
    tap: AtomicPtr<c_void>,
}

unsafe extern "C" fn tap_callback(
    _proxy: *mut c_void,
    event_type: u32,
    event: *mut c_void,
    user_info: *mut c_void,
) -> *mut c_void {
    if user_info.is_null() {
        return event;
    }
    let ctx = unsafe { &*(user_info as *const TapContext) };
    if event_type == platform_mac::K_CG_EVENT_TAP_DISABLED_BY_TIMEOUT
        || event_type == platform_mac::K_CG_EVENT_TAP_DISABLED_BY_USER_INPUT
    {
        let tap = ctx.tap.load(Ordering::Relaxed);
        if !tap.is_null() {
            platform_mac::enable_event_tap(tap, true);
        }
        let _ = ctx.sender.try_send(RawTapEvent {
            event_type,
            keycode: 0,
            flags: 0,
        });
        return event;
    }
    let input = InputKind::from_event_type(event_type);
    ctx.last_input.store(input.as_u8(), Ordering::Relaxed);
    let raw = RawTapEvent {
        event_type,
        keycode: platform_mac::tap_keycode(event),
        flags: platform_mac::tap_flags(event),
    };
    let _ = ctx.sender.try_send(raw);
    event
}

enum LogicCommand {
    UpdateConfig(HotkeyRuntimeConfig),
    BeginCapture,
    ResetRecording,
    Stop,
}

fn modifier_flag_mask(keycode: u16) -> u64 {
    match keycode {
        platform_mac::VK_LEFT_OPTION | platform_mac::VK_RIGHT_OPTION => {
            platform_mac::K_CG_EVENT_FLAG_MASK_ALTERNATE
        }
        platform_mac::VK_LEFT_SHIFT | platform_mac::VK_RIGHT_SHIFT => {
            platform_mac::K_CG_EVENT_FLAG_MASK_SHIFT
        }
        platform_mac::VK_LEFT_CONTROL | platform_mac::VK_RIGHT_CONTROL => {
            platform_mac::K_CG_EVENT_FLAG_MASK_CONTROL
        }
        platform_mac::VK_LEFT_COMMAND | platform_mac::VK_RIGHT_COMMAND => {
            platform_mac::K_CG_EVENT_FLAG_MASK_COMMAND
        }
        platform_mac::VK_FUNCTION => platform_mac::K_CG_EVENT_FLAG_MASK_SECONDARY_FN,
        _ => 0,
    }
}

pub fn modifier_side(keycode: u16) -> Option<ModifierSide> {
    match keycode {
        platform_mac::VK_LEFT_OPTION
        | platform_mac::VK_LEFT_SHIFT
        | platform_mac::VK_LEFT_CONTROL
        | platform_mac::VK_LEFT_COMMAND => Some(ModifierSide::Left),
        platform_mac::VK_RIGHT_OPTION
        | platform_mac::VK_RIGHT_SHIFT
        | platform_mac::VK_RIGHT_CONTROL
        | platform_mac::VK_RIGHT_COMMAND
        | platform_mac::VK_FUNCTION => Some(ModifierSide::Right),
        _ => None,
    }
}

pub fn is_modifier_keycode(keycode: u16) -> bool {
    modifier_flag_mask(keycode) != 0
}

pub fn key_label(keycode: u16) -> String {
    let label = match keycode {
        platform_mac::VK_RIGHT_OPTION => "Правый Option",
        platform_mac::VK_LEFT_OPTION => "Левый Option",
        platform_mac::VK_RIGHT_SHIFT => "Правый Shift",
        platform_mac::VK_LEFT_SHIFT => "Левый Shift",
        platform_mac::VK_RIGHT_CONTROL => "Правый Control",
        platform_mac::VK_LEFT_CONTROL => "Левый Control",
        platform_mac::VK_RIGHT_COMMAND => "Правый Command",
        platform_mac::VK_LEFT_COMMAND => "Левый Command",
        platform_mac::VK_FUNCTION => "Fn",
        105 => "F13",
        107 => "F14",
        113 => "F15",
        122 => "F1",
        120 => "F2",
        99 => "F3",
        118 => "F4",
        96 => "F5",
        97 => "F6",
        98 => "F7",
        100 => "F8",
        101 => "F9",
        109 => "F10",
        103 => "F11",
        111 => "F12",
        49 => "Space",
        36 => "Return",
        48 => "Tab",
        51 => "Delete",
        53 => "Esc",
        9 => "V",
        _ => "",
    };
    if label.is_empty() {
        format!("Клавиша {keycode}")
    } else {
        label.to_string()
    }
}

fn now_ms(start: Instant) -> u64 {
    start.elapsed().as_millis() as u64
}

struct LogicWorker {
    config: HotkeyRuntimeConfig,
    machine: HotkeyMachine,
    modifier_down: bool,
    last_input: Arc<AtomicU8>,
    actions_out: Option<UnboundedSender<HotkeyEvent>>,
    capture_out: Option<UnboundedSender<HotkeyCaptured>>,
    capturing: bool,
    started: Instant,
    hotkey_pressed: bool,
}

impl LogicWorker {
    fn new(config: HotkeyRuntimeConfig, last_input: Arc<AtomicU8>) -> Self {
        let machine = HotkeyMachine::new(config.timings);
        Self {
            config,
            machine,
            modifier_down: false,
            last_input,
            actions_out: None,
            capture_out: None,
            capturing: false,
            started: Instant::now(),
            hotkey_pressed: false,
        }
    }

    fn emit(&self, actions: Vec<HotkeyAction>) {
        if let Some(tx) = &self.actions_out {
            for action in actions {
                let event: HotkeyEvent = action.into();
                let _ = tx.send(event);
            }
        }
    }

    fn handle_raw(&mut self, raw: RawTapEvent) {
        let at = now_ms(self.started);
        let _ = &self.last_input;
        match raw.event_type {
            platform_mac::K_CG_EVENT_TAP_DISABLED_BY_TIMEOUT
            | platform_mac::K_CG_EVENT_TAP_DISABLED_BY_USER_INPUT => {
                logger::warn(
                    "hotkey.tap_recovered",
                    format!("event_type=0x{:x}", raw.event_type),
                );
            }
            platform_mac::K_CG_FLAGS_CHANGED => {
                if raw.keycode == platform_mac::VK_ESCAPE {
                    return;
                }
                if self.capturing && is_modifier_keycode(raw.keycode) {
                    // при захвате хоткея берём модификатор при нажатии (флаг установлен)
                    let mask = modifier_flag_mask(raw.keycode);
                    if mask == 0 || raw.flags & mask != 0 {
                        self.finish_capture(raw.keycode, raw.flags, true);
                        return;
                    }
                }
                if !self.config.enabled {
                    return;
                }
                if self.config.is_modifier && raw.keycode == self.config.keycode {
                    let was_down = self.modifier_down;
                    // flagsChanged для конкретного keyCode переключает состояние этого модификатора
                    let flag_set = raw.flags & modifier_flag_mask(raw.keycode) != 0;
                    let pressed = if flag_set != was_down {
                        flag_set
                    } else {
                        !was_down
                    };
                    self.modifier_down = pressed;
                    if pressed {
                        self.press_hotkey(at);
                    } else {
                        self.release_hotkey(at);
                    }
                } else if is_modifier_keycode(raw.keycode) {
                    let mask = modifier_flag_mask(raw.keycode);
                    if raw.flags & mask != 0 {
                        // другая клавиша-модификатор нажата во время удержания → комбинация
                        self.combo_input(at);
                    }
                }
            }
            platform_mac::K_CG_KEY_DOWN => {
                if raw.keycode == platform_mac::VK_ESCAPE {
                    if self.config.timings.esc_cancels && self.machine.is_recording() {
                        let actions = self.machine.on_cancel_key(at);
                        self.emit(actions);
                    }
                    return;
                }
                if self.capturing {
                    self.finish_capture(raw.keycode, raw.flags, is_modifier_keycode(raw.keycode));
                    return;
                }
                let submit_mods = platform_mac::K_CG_EVENT_FLAG_MASK_SHIFT
                    | platform_mac::K_CG_EVENT_FLAG_MASK_CONTROL
                    | platform_mac::K_CG_EVENT_FLAG_MASK_ALTERNATE
                    | platform_mac::K_CG_EVENT_FLAG_MASK_COMMAND;
                if (raw.keycode == 36 || raw.keycode == 76) && raw.flags & submit_mods == 0 {
                    if let Some(tx) = &self.actions_out {
                        let _ = tx.send(HotkeyEvent::Submit);
                    }
                }
                if !self.config.enabled {
                    return;
                }
                if !self.config.is_modifier && raw.keycode == self.config.keycode {
                    let mods_ok = self.config.modifiers == 0
                        || (raw.flags & self.config.modifiers as u64)
                            == self.config.modifiers as u64;
                    if mods_ok && !self.hotkey_pressed {
                        self.hotkey_pressed = true;
                        self.press_hotkey(at);
                    }
                } else {
                    self.combo_input(at);
                }
            }
            platform_mac::K_CG_KEY_UP => {
                if !self.config.enabled || self.capturing {
                    return;
                }
                if !self.config.is_modifier
                    && raw.keycode == self.config.keycode
                    && self.hotkey_pressed
                {
                    self.hotkey_pressed = false;
                    self.release_hotkey(at);
                }
            }
            platform_mac::K_CG_LEFT_MOUSE_DOWN
            | platform_mac::K_CG_RIGHT_MOUSE_DOWN
            | platform_mac::K_CG_OTHER_MOUSE_DOWN => {
                if self.capturing {
                    self.capturing = false;
                    if let Some(tx) = &self.capture_out {
                        let _ = tx.send(HotkeyCaptured {
                            keycode: platform_mac::VK_RIGHT_OPTION,
                            is_modifier: true,
                            side: Some("right".to_string()),
                            label: key_label(platform_mac::VK_RIGHT_OPTION),
                            modifiers: 0,
                        });
                    }
                    return;
                }
                if self.config.enabled && self.machine.is_pressed() {
                    self.combo_input(at);
                }
            }
            _ => {}
        }
    }

    fn press_hotkey(&mut self, at: u64) {
        let actions = self.machine.on_press(at);
        self.emit(actions);
    }

    fn release_hotkey(&mut self, at: u64) {
        let actions = self.machine.on_release(at);
        self.emit(actions);
    }

    fn combo_input(&mut self, at: u64) {
        if self.machine.is_pressed() {
            let actions = self.machine.on_other_input(at);
            self.emit(actions);
        }
    }

    fn tick(&mut self) {
        if self.machine.is_pressed() {
            let at = now_ms(self.started);
            if let Some(deadline) = self.machine.next_deadline_ms() {
                if at >= deadline {
                    let actions = self.machine.on_tick(at);
                    self.emit(actions);
                }
            }
        }
    }

    fn finish_capture(&mut self, keycode: u16, flags: u64, is_modifier: bool) {
        self.capturing = false;
        let modifier_flags: u64 = flags
            & (platform_mac::K_CG_EVENT_FLAG_MASK_SHIFT
                | platform_mac::K_CG_EVENT_FLAG_MASK_CONTROL
                | platform_mac::K_CG_EVENT_FLAG_MASK_ALTERNATE
                | platform_mac::K_CG_EVENT_FLAG_MASK_COMMAND);
        let modifiers = if is_modifier {
            0
        } else {
            modifier_flags as u32
        };
        let side = modifier_side(keycode).map(|side| match side {
            ModifierSide::Left => "left".to_string(),
            ModifierSide::Right => "right".to_string(),
        });
        if let Some(tx) = &self.capture_out {
            let _ = tx.send(HotkeyCaptured {
                keycode,
                is_modifier,
                side,
                label: key_label(keycode),
                modifiers,
            });
        }
    }

    fn update_config(&mut self, cfg: HotkeyRuntimeConfig) {
        self.machine.update_timings(cfg.timings);
        if self.config.keycode != cfg.keycode || self.config.is_modifier != cfg.is_modifier {
            self.modifier_down = false;
            self.hotkey_pressed = false;
        }
        self.config = cfg;
    }
}

pub struct MacHotkeyService {
    runtime: Option<Runtime>,
    capture_tx: Option<UnboundedSender<HotkeyCaptured>>,
    event_tx: Option<UnboundedSender<HotkeyEvent>>,
    last_input: Option<Arc<AtomicU8>>,
    base_config: HotkeyRuntimeConfig,
}

struct Runtime {
    stop: Arc<AtomicBool>,
    runloop: Arc<Mutex<Option<usize>>>,
    logic_cmd_tx: mpsc::Sender<LogicCommand>,
    logic_handle: Option<JoinHandle<()>>,
    tap_handle: Option<JoinHandle<()>>,
    tap_ptr: usize,
}

impl Drop for Runtime {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Ok(guard) = self.runloop.lock() {
            if let Some(rl) = *guard {
                platform_mac::stop_runloop(rl as platform_mac::CFRunLoopRef);
            }
        }
        let _ = self.logic_cmd_tx.send(LogicCommand::Stop);
        if let Some(handle) = self.tap_handle.take() {
            let _ = handle.join();
        }
        if let Some(handle) = self.logic_handle.take() {
            let _ = handle.join();
        }
    }
}

impl MacHotkeyService {
    pub fn new(cfg: HotkeyRuntimeConfig) -> Self {
        Self {
            runtime: None,
            capture_tx: None,
            event_tx: None,
            last_input: None,
            base_config: cfg,
        }
    }

    pub fn set_capture_sender(&mut self, tx: UnboundedSender<HotkeyCaptured>) {
        self.capture_tx = Some(tx);
    }

    pub fn begin_capture(&mut self) -> Result<(), HotkeyError> {
        let runtime = self.runtime.as_ref().ok_or(HotkeyError::NotRunning)?;
        runtime
            .logic_cmd_tx
            .send(LogicCommand::BeginCapture)
            .map_err(|e| HotkeyError::TapCreation(e.to_string()))
    }

    pub fn force_reset_recording(&self) -> Result<(), HotkeyError> {
        let runtime = self.runtime.as_ref().ok_or(HotkeyError::NotRunning)?;
        runtime
            .logic_cmd_tx
            .send(LogicCommand::ResetRecording)
            .map_err(|e| HotkeyError::TapCreation(e.to_string()))
    }

    pub fn start_with_capture(
        &mut self,
        tx: UnboundedSender<HotkeyEvent>,
        last_input: Arc<AtomicU8>,
    ) -> Result<(), HotkeyError> {
        if self.runtime.is_some() {
            return Err(HotkeyError::AlreadyRunning);
        }
        self.event_tx = Some(tx.clone());
        self.last_input = Some(Arc::clone(&last_input));
        let (raw_tx, raw_rx) = mpsc::sync_channel::<RawTapEvent>(512);
        let context = Box::new(TapContext {
            sender: raw_tx,
            last_input: Arc::clone(&last_input),
            tap: AtomicPtr::new(std::ptr::null_mut()),
        });
        let context_ptr = Box::into_raw(context);
        let tap = platform_mac::create_listen_event_tap(
            hotkey_event_mask(),
            tap_callback,
            context_ptr as *mut c_void,
        );
        let Some(tap_ptr) = tap else {
            // контекст освобождаем вручную (не передавался в callback)
            unsafe { drop(Box::from_raw(context_ptr)) };
            return Err(HotkeyError::PermissionDenied);
        };
        unsafe {
            let ctx = &*context_ptr;
            ctx.tap.store(tap_ptr, Ordering::Relaxed);
        }
        let stop = Arc::new(AtomicBool::new(false));
        let runloop_slot: Arc<Mutex<Option<usize>>> = Arc::new(Mutex::new(None));
        let rl_slot = Arc::clone(&runloop_slot);
        let context_addr = context_ptr as usize;
        let tap_addr = tap_ptr as usize;
        let tap_handle = std::thread::Builder::new()
            .name("voiceinput-event-tap".to_string())
            .spawn(move || {
                let tap_ptr = tap_addr as platform_mac::CFMachPortRef;
                let (rl, source) = platform_mac::add_tap_to_current_runloop(tap_ptr);
                if let Ok(mut guard) = rl_slot.lock() {
                    *guard = Some(rl as usize);
                }
                platform_mac::run_current_runloop();
                platform_mac::remove_tap_from_runloop(rl, tap_ptr, source);
                unsafe { drop(Box::from_raw(context_addr as *mut TapContext)) };
            })
            .map_err(|e| HotkeyError::TapCreation(e.to_string()))?;

        let (logic_cmd_tx, logic_cmd_rx) = mpsc::channel::<LogicCommand>();
        let config = self.base_config.clone();
        let capture_tx = self.capture_tx.clone();
        let logic_handle = std::thread::Builder::new()
            .name("voiceinput-hotkey-logic".to_string())
            .spawn(move || {
                logic_loop(config, raw_rx, logic_cmd_rx, tx, capture_tx, last_input);
            })
            .map_err(|e| HotkeyError::TapCreation(e.to_string()))?;

        self.runtime = Some(Runtime {
            stop,
            runloop: runloop_slot,
            logic_cmd_tx,
            logic_handle: Some(logic_handle),
            tap_handle: Some(tap_handle),
            tap_ptr: tap_addr,
        });
        logger::info("hotkey.started", "event tap активен");
        Ok(())
    }

    pub fn stop_service(&mut self) {
        self.runtime = None;
    }

    pub fn recover_after_wake(&mut self) {
        self.runtime = None;
        let (Some(tx), Some(last_input)) = (self.event_tx.clone(), self.last_input.clone()) else {
            return;
        };
        match self.start_with_capture(tx, last_input) {
            Ok(()) => logger::info("hotkey.restarted", "event tap пересоздан после сна"),
            Err(err) => logger::warn("hotkey.restart_failed", err.to_string()),
        }
    }

    pub fn reassert_event_tap(&self) -> bool {
        let Some(runtime) = &self.runtime else {
            return false;
        };
        if runtime.tap_ptr == 0 {
            return false;
        }
        platform_mac::enable_event_tap(runtime.tap_ptr as platform_mac::CFMachPortRef, true);
        true
    }
}

impl HotkeyService for MacHotkeyService {
    fn start(&mut self, tx: UnboundedSender<HotkeyEvent>) -> Result<(), HotkeyError> {
        let last_input = Arc::new(AtomicU8::new(InputKind::None.as_u8()));
        self.start_with_capture(tx, last_input)
    }

    fn stop(&mut self) {
        self.runtime = None;
    }

    fn update_config(&mut self, cfg: HotkeyRuntimeConfig) -> Result<(), HotkeyError> {
        self.base_config = cfg.clone();
        if let Some(runtime) = &self.runtime {
            runtime
                .logic_cmd_tx
                .send(LogicCommand::UpdateConfig(cfg))
                .map_err(|e| HotkeyError::TapCreation(e.to_string()))?;
        }
        Ok(())
    }

    fn is_active(&self) -> bool {
        self.runtime.is_some()
    }
}

fn hotkey_event_mask() -> u64 {
    (1u64 << platform_mac::K_CG_KEY_DOWN)
        | (1u64 << platform_mac::K_CG_KEY_UP)
        | (1u64 << platform_mac::K_CG_FLAGS_CHANGED)
        | (1u64 << platform_mac::K_CG_LEFT_MOUSE_DOWN)
        | (1u64 << platform_mac::K_CG_RIGHT_MOUSE_DOWN)
        | (1u64 << platform_mac::K_CG_OTHER_MOUSE_DOWN)
        | (1u64 << platform_mac::K_CG_MOUSE_MOVED)
        | (1u64 << platform_mac::K_CG_SCROLL_WHEEL)
}

fn logic_loop(
    config: HotkeyRuntimeConfig,
    raw_rx: Receiver<RawTapEvent>,
    cmd_rx: Receiver<LogicCommand>,
    actions_tx: UnboundedSender<HotkeyEvent>,
    capture_tx: Option<UnboundedSender<HotkeyCaptured>>,
    last_input: Arc<AtomicU8>,
) {
    let mut worker = LogicWorker::new(config, last_input);
    worker.actions_out = Some(actions_tx);
    worker.capture_out = capture_tx;
    loop {
        // обрабатываем команды без ожидания
        while let Ok(cmd) = cmd_rx.try_recv() {
            match cmd {
                LogicCommand::UpdateConfig(cfg) => worker.update_config(cfg),
                LogicCommand::BeginCapture => {
                    worker.capturing = true;
                    worker.machine.force_reset_recording();
                }
                LogicCommand::ResetRecording => {
                    worker.machine.force_reset_recording();
                }
                LogicCommand::Stop => return,
            }
        }
        match raw_rx.recv_timeout(Duration::from_millis(15)) {
            Ok(raw) => {
                worker.handle_raw(raw);
                worker.tick();
            }
            Err(RecvTimeoutError::Timeout) => worker.tick(),
            Err(RecvTimeoutError::Disconnected) => {
                // event tap завершился; команды проверяются на следующей итерации цикла
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modifier_keycodes_and_labels() {
        assert!(is_modifier_keycode(platform_mac::VK_RIGHT_OPTION));
        assert!(!is_modifier_keycode(9));
        assert_eq!(modifier_side(61), Some(ModifierSide::Right));
        assert_eq!(modifier_side(58), Some(ModifierSide::Left));
        assert_eq!(modifier_side(9), None);
        assert_eq!(key_label(61), "Правый Option");
        assert_eq!(key_label(105), "F13");
        assert_eq!(key_label(250), "Клавиша 250");
    }

    #[test]
    fn runtime_config_from_config() {
        let cfg = ConfigHotkey::default();
        let rt = HotkeyRuntimeConfig::from(&cfg);
        assert!(rt.enabled);
        assert_eq!(rt.keycode, 61);
        assert!(rt.is_modifier);
        assert_eq!(rt.timings.mode, HotkeyMode::Both);
        assert_eq!(rt.timings.hold_threshold_ms, 200);
        assert_eq!(rt.timings.double_tap_ms, 350);
        assert!(rt.timings.esc_cancels);
    }

    #[test]
    fn modifier_state_transitions() {
        // Проверка логики определения on/off для flagsChanged правого Option.
        let mut down = false;
        let alt = platform_mac::K_CG_EVENT_FLAG_MASK_ALTERNATE;
        for (flags, expected) in [(alt, true), (0u64, false), (alt, true), (0u64, false)] {
            let flag_set = flags & alt != 0;
            let pressed = if flag_set != down { flag_set } else { !down };
            down = pressed;
            assert_eq!(pressed, expected);
        }
    }
}
