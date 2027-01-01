#![allow(
    non_upper_case_globals,
    non_snake_case,
    dead_code,
    clippy::not_unsafe_ptr_arg_deref
)]

use std::ffi::{c_char, c_void, CStr, CString};
use std::sync::atomic::{AtomicI32, AtomicU32, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant, SystemTime};

use crate::config::APP_ID;
use crate::logger;
use crate::strategy::PowerSource;

pub type CFTypeRef = *const c_void;
pub type CFStringRef = *const c_void;
pub type CFIndex = isize;
pub type CFTimeInterval = f64;
pub type CGEventRef = *mut c_void;
pub type CGEventTapProxy = *mut c_void;
pub type CFMachPortRef = *mut c_void;
pub type CFRunLoopRef = *mut c_void;
pub type CFRunLoopSourceRef = *mut c_void;
pub type CGEventSourceRef = *mut c_void;
pub type ObjcId = *mut c_void;
pub type IONotificationPortRef = *mut c_void;
pub type IOServiceInterestCallback =
    unsafe extern "C" fn(*mut c_void, u32, u32, *mut c_void);

const CF_UTF8: u32 = 0x0800_0100;
const CF_STRING_ENCODING_UTF8: u32 = CF_UTF8;

// CoreGraphics constants
pub const K_CG_SESSION_EVENT_TAP: u32 = 1;
pub const K_CG_HID_EVENT_TAP: u32 = 0;
pub const K_CG_HEAD_INSERT_EVENT_TAP: u32 = 0;
pub const K_CG_EVENT_TAP_OPTION_LISTEN_ONLY: u32 = 1;
pub const K_CG_EVENT_SOURCE_STATE_HID_SYSTEM: i32 = 1;
pub const K_CG_EVENT_SOURCE_STATE_PRIVATE: i32 = -1;
pub const K_CG_ANY_INPUT_EVENT_TYPE: u32 = u32::MAX;

pub const K_CG_KEY_DOWN: u32 = 10;
pub const K_CG_KEY_UP: u32 = 11;
pub const K_CG_FLAGS_CHANGED: u32 = 12;
pub const K_CG_LEFT_MOUSE_DOWN: u32 = 1;
pub const K_CG_LEFT_MOUSE_UP: u32 = 2;
pub const K_CG_RIGHT_MOUSE_DOWN: u32 = 3;
pub const K_CG_RIGHT_MOUSE_UP: u32 = 4;
pub const K_CG_MOUSE_MOVED: u32 = 5;
pub const K_CG_SCROLL_WHEEL: u32 = 22;
pub const K_CG_OTHER_MOUSE_DOWN: u32 = 25;
pub const K_CG_OTHER_MOUSE_UP: u32 = 26;
pub const K_CG_EVENT_TAP_DISABLED_BY_TIMEOUT: u32 = 0xFFFF_FFFE;
pub const K_CG_EVENT_TAP_DISABLED_BY_USER_INPUT: u32 = 0xFFFF_FFFF;

pub const K_IO_MESSAGE_CAN_SYSTEM_SLEEP: u32 = 0xE000_0270;
pub const K_IO_MESSAGE_SYSTEM_WILL_SLEEP: u32 = 0xE000_0280;
pub const K_IO_MESSAGE_SYSTEM_WILL_NOT_SLEEP: u32 = 0xE000_0290;
pub const K_IO_MESSAGE_SYSTEM_WILL_POWER_ON: u32 = 0xE000_0320;
pub const K_IO_MESSAGE_SYSTEM_HAS_POWERED_ON: u32 = 0xE000_0300;

pub const K_CG_KEYBOARD_EVENT_KEYCODE: u32 = 9;
pub const K_CG_EVENT_FLAG_MASK_SHIFT: u64 = 0x0002_0000;
pub const K_CG_EVENT_FLAG_MASK_CONTROL: u64 = 0x0004_0000;
pub const K_CG_EVENT_FLAG_MASK_ALTERNATE: u64 = 0x0008_0000;
pub const K_CG_EVENT_FLAG_MASK_COMMAND: u64 = 0x0010_0000;
pub const K_CG_EVENT_FLAG_MASK_SECONDARY_FN: u64 = 0x0080_0000;

pub const VK_ANSI_V: u16 = 9;
pub const VK_ESCAPE: u16 = 53;
pub const VK_RIGHT_OPTION: u16 = 61;
pub const VK_RIGHT_SHIFT: u16 = 60;
pub const VK_RIGHT_CONTROL: u16 = 62;
pub const VK_RIGHT_COMMAND: u16 = 54;
pub const VK_LEFT_OPTION: u16 = 58;
pub const VK_LEFT_SHIFT: u16 = 56;
pub const VK_LEFT_CONTROL: u16 = 59;
pub const VK_LEFT_COMMAND: u16 = 55;
pub const VK_FUNCTION: u16 = 63;

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFRelease(cf: CFTypeRef);
    fn CFStringCreateWithCString(
        alloc: *const c_void,
        s: *const c_char,
        encoding: u32,
    ) -> CFStringRef;
    fn CFStringGetCString(s: CFStringRef, buf: *mut c_char, size: CFIndex, encoding: u32) -> u8;
    fn CFStringGetLength(s: CFStringRef) -> CFIndex;
    fn CFStringGetMaximumSizeForEncoding(length: CFIndex, encoding: u32) -> CFIndex;
    fn CFDictionaryGetValue(dict: CFTypeRef, key: *const c_void) -> CFTypeRef;
    fn CFDictionaryCreate(
        alloc: *const c_void,
        keys: *const *const c_void,
        values: *const *const c_void,
        num_values: CFIndex,
        key_callbacks: *const c_void,
        value_callbacks: *const c_void,
    ) -> CFTypeRef;
    fn CFBooleanGetValue(b: CFTypeRef) -> u8;
    fn CFMachPortCreateRunLoopSource(
        alloc: *const c_void,
        port: CFMachPortRef,
        order: CFIndex,
    ) -> CFRunLoopSourceRef;
    fn CFMachPortInvalidate(port: CFMachPortRef);
    fn CFRunLoopAddSource(rl: CFRunLoopRef, source: CFRunLoopSourceRef, mode: CFStringRef);
    fn CFRunLoopRemoveSource(rl: CFRunLoopRef, source: CFRunLoopSourceRef, mode: CFStringRef);
    fn CFRunLoopRun();
    fn CFRunLoopStop(rl: CFRunLoopRef);
    fn CFRunLoopGetCurrent() -> CFRunLoopRef;
    static kCFRunLoopCommonModes: CFStringRef;
    static kCFTypeDictionaryKeyCallBacks: u8;
    static kCFTypeDictionaryValueCallBacks: u8;
    static kCFBooleanTrue: CFTypeRef;
}

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGEventSourceSecondsSinceLastEventType(state: i32, event_type: u32) -> CFTimeInterval;
    fn CGEventSourceCreate(state: i32) -> CGEventSourceRef;
    fn CGEventTapCreate(
        tap: u32,
        place: u32,
        options: u32,
        events_of_interest: u64,
        callback: TapCallback,
        user_info: *mut c_void,
    ) -> CFMachPortRef;
    fn CGEventTapEnable(tap: CFMachPortRef, enable: bool);
    fn CGEventGetIntegerValueField(event: CGEventRef, field: u32) -> i64;
    fn CGEventGetFlags(event: CGEventRef) -> u64;
    fn CGEventCreateKeyboardEvent(
        source: CGEventSourceRef,
        virtual_key: u16,
        key_down: bool,
    ) -> CGEventRef;
    fn CGEventSetFlags(event: CGEventRef, flags: u64);
    fn CGEventPost(tap: u32, event: CGEventRef);
    fn CGEventKeyboardSetUnicodeString(event: CGEventRef, length: usize, string: *const u16);
    fn CGPreflightListenEventAccess() -> bool;
    fn CGRequestListenEventAccess() -> bool;
    fn CGMainDisplayID() -> u32;
    fn CGDisplayPixelsHigh(display: u32) -> usize;
    fn CGDisplayPixelsWide(display: u32) -> usize;
    fn CGSessionCopyCurrentDictionary() -> CFTypeRef;
}

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn AXIsProcessTrusted() -> u8;
    fn AXIsProcessTrustedWithOptions(options: CFTypeRef) -> u8;
    static kAXTrustedCheckOptionPrompt: CFStringRef;
}

#[link(name = "Carbon", kind = "framework")]
extern "C" {
    fn IsSecureEventInputEnabled() -> u8;
}

#[link(name = "IOKit", kind = "framework")]
extern "C" {
    fn IOPSCopyPowerSourcesInfo() -> CFTypeRef;
    fn IOPSGetProvidingPowerSourceType(blob: CFTypeRef) -> CFStringRef;
    fn IORegisterForSystemPower(
        refcon: *mut c_void,
        the_port_ref: *mut IONotificationPortRef,
        callback: IOServiceInterestCallback,
        notifier: *mut u32,
    ) -> u32;
    fn IONotificationPortGetRunLoopSource(notify: IONotificationPortRef) -> CFRunLoopSourceRef;
    fn IOAllowPowerChange(kernel_port: u32, notification_id: isize) -> i32;
}

#[link(name = "AVFoundation", kind = "framework")]
extern "C" {
    static AVMediaTypeAudio: CFTypeRef;
}

#[link(name = "AppKit", kind = "framework")]
extern "C" {}

#[link(name = "objc")]
extern "C" {
    fn objc_getClass(name: *const c_char) -> ObjcId;
    fn sel_registerName(name: *const c_char) -> *mut c_void;
    fn objc_msgSend();
    fn objc_autoreleasePoolPush() -> *mut c_void;
    fn objc_autoreleasePoolPop(pool: *mut c_void);
}

pub type TapCallback =
    unsafe extern "C" fn(CGEventTapProxy, u32, CGEventRef, *mut c_void) -> CGEventRef;

unsafe fn msg_send0(obj: ObjcId, sel: *mut c_void) -> ObjcId {
    let f: extern "C" fn(ObjcId, *mut c_void) -> ObjcId =
        std::mem::transmute(objc_msgSend as *const c_void);
    f(obj, sel)
}

unsafe fn msg_send1(obj: ObjcId, sel: *mut c_void, a: ObjcId) -> ObjcId {
    let f: extern "C" fn(ObjcId, *mut c_void, ObjcId) -> ObjcId =
        std::mem::transmute(objc_msgSend as *const c_void);
    f(obj, sel, a)
}

unsafe fn msg_send2(obj: ObjcId, sel: *mut c_void, a: ObjcId, b: ObjcId) -> ObjcId {
    let f: extern "C" fn(ObjcId, *mut c_void, ObjcId, ObjcId) -> ObjcId =
        std::mem::transmute(objc_msgSend as *const c_void);
    f(obj, sel, a, b)
}

unsafe fn msg_send3(obj: ObjcId, sel: *mut c_void, a: ObjcId, b: ObjcId, c: ObjcId) -> ObjcId {
    let f: extern "C" fn(ObjcId, *mut c_void, ObjcId, ObjcId, ObjcId) -> ObjcId =
        std::mem::transmute(objc_msgSend as *const c_void);
    f(obj, sel, a, b, c)
}

unsafe fn msg_send_u64(obj: ObjcId, sel: *mut c_void, a: u64) -> ObjcId {
    let f: extern "C" fn(ObjcId, *mut c_void, u64) -> ObjcId =
        std::mem::transmute(objc_msgSend as *const c_void);
    f(obj, sel, a)
}

unsafe fn msg_send_i64(obj: ObjcId, sel: *mut c_void) -> i64 {
    let f: extern "C" fn(ObjcId, *mut c_void) -> i64 =
        std::mem::transmute(objc_msgSend as *const c_void);
    f(obj, sel)
}

unsafe fn msg_send_usize(obj: ObjcId, sel: *mut c_void) -> usize {
    let f: extern "C" fn(ObjcId, *mut c_void) -> usize =
        std::mem::transmute(objc_msgSend as *const c_void);
    f(obj, sel)
}

unsafe fn msg_send_bool(obj: ObjcId, sel: *mut c_void) -> bool {
    let f: extern "C" fn(ObjcId, *mut c_void) -> i8 =
        std::mem::transmute(objc_msgSend as *const c_void);
    f(obj, sel) != 0
}

unsafe fn msg_send_u64_arg(obj: ObjcId, sel: *mut c_void, a: u64) -> bool {
    let f: extern "C" fn(ObjcId, *mut c_void, u64) -> i8 =
        std::mem::transmute(objc_msgSend as *const c_void);
    f(obj, sel, a) != 0
}

unsafe fn msg_send_ptr_usize(
    obj: ObjcId,
    sel: *mut c_void,
    ptr: *const c_void,
    len: usize,
) -> ObjcId {
    let f: extern "C" fn(ObjcId, *mut c_void, *const c_void, usize) -> ObjcId =
        std::mem::transmute(objc_msgSend as *const c_void);
    f(obj, sel, ptr, len)
}

unsafe fn sel(name: &CStr) -> *mut c_void {
    sel_registerName(name.as_ptr())
}

unsafe fn class(name: &CStr) -> ObjcId {
    objc_getClass(name.as_ptr())
}

unsafe fn nsstring_from_str(s: &str) -> ObjcId {
    let cls = class(c"NSString");
    let sel_alloc = sel(c"alloc");
    let alloc = msg_send0(cls, sel_alloc);
    let sel_init = sel(c"initWithUTF8String:");
    let f: extern "C" fn(ObjcId, *mut c_void, *const c_char) -> ObjcId =
        std::mem::transmute(objc_msgSend as *const c_void);
    let cleaned = s.replace('\0', " ");
    match CString::new(cleaned) {
        Ok(cstr) => f(alloc, sel_init, cstr.as_ptr()),
        Err(_) => {
            let fallback = c"";
            f(alloc, sel_init, fallback.as_ptr())
        }
    }
}

unsafe fn nsstring_to_string(ns: ObjcId) -> Option<String> {
    if ns.is_null() {
        return None;
    }
    let utf8 = msg_send0(ns, sel(c"UTF8String"));
    if utf8.is_null() {
        return None;
    }
    CStr::from_ptr(utf8 as *const c_char)
        .to_str()
        .ok()
        .map(|s| s.to_string())
}

unsafe fn release(obj: ObjcId) {
    if !obj.is_null() {
        let _ = msg_send0(obj, sel(c"release"));
    }
}

pub struct AutoreleasePool {
    token: *mut c_void,
}

impl AutoreleasePool {
    pub fn new() -> Self {
        Self {
            token: unsafe { objc_autoreleasePoolPush() },
        }
    }
}

impl Default for AutoreleasePool {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for AutoreleasePool {
    fn drop(&mut self) {
        unsafe { objc_autoreleasePoolPop(self.token) };
    }
}

/// Сколько секунд прошло с последнего аппаратного события ввода (HIDSystemState).
pub fn seconds_since_last_hid_event() -> Option<f64> {
    let secs = unsafe {
        CGEventSourceSecondsSinceLastEventType(
            K_CG_EVENT_SOURCE_STATE_HID_SYSTEM,
            K_CG_ANY_INPUT_EVENT_TYPE,
        )
    };
    if secs.is_finite() && secs >= 0.0 {
        Some(secs)
    } else {
        None
    }
}

pub fn is_secure_input_enabled() -> bool {
    unsafe { IsSecureEventInputEnabled() != 0 }
}

pub fn is_screen_locked() -> bool {
    unsafe {
        let dict = CGSessionCopyCurrentDictionary();
        if dict.is_null() {
            return false;
        }
        let pool = AutoreleasePool::new();
        let key = CFStringCreateWithCString(
            std::ptr::null(),
            c"CGSSessionScreenIsLocked".as_ptr(),
            CF_STRING_ENCODING_UTF8,
        );
        if key.is_null() {
            drop(pool);
            CFRelease(dict);
            return false;
        }
        let value = CFDictionaryGetValue(dict, key);
        let locked = if value.is_null() {
            false
        } else {
            CFBooleanGetValue(value) != 0
        };
        CFRelease(key);
        drop(pool);
        CFRelease(dict);
        locked
    }
}

pub fn current_power_source() -> PowerSource {
    unsafe {
        let blob = IOPSCopyPowerSourcesInfo();
        if blob.is_null() {
            return PowerSource::Battery;
        }
        let source = IOPSGetProvidingPowerSourceType(blob);
        let mut result = PowerSource::Battery;
        if !source.is_null() {
            let len = CFStringGetLength(source);
            let max = CFStringGetMaximumSizeForEncoding(len, CF_STRING_ENCODING_UTF8) + 1;
            if max > 0 && max < 256 {
                let mut buf = vec![0u8; max as usize];
                if CFStringGetCString(
                    source,
                    buf.as_mut_ptr() as *mut c_char,
                    max,
                    CF_STRING_ENCODING_UTF8,
                ) != 0
                {
                    let text = CStr::from_ptr(buf.as_ptr() as *const c_char).to_string_lossy();
                    if text.contains("AC") {
                        result = PowerSource::Ac;
                    }
                }
            }
        }
        CFRelease(blob);
        result
    }
}

// --- Permissions ---

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MicrophoneAuth {
    NotDetermined,
    Restricted,
    Denied,
    Authorized,
}

pub fn microphone_authorization_status() -> MicrophoneAuth {
    unsafe {
        let cls = class(c"AVCaptureDevice");
        if cls.is_null() {
            return MicrophoneAuth::NotDetermined;
        }
        let media = AVMediaTypeAudio;
        let f: extern "C" fn(ObjcId, *mut c_void, CFTypeRef) -> i64 =
            std::mem::transmute(objc_msgSend as *const c_void);
        let status = f(cls, sel(c"authorizationStatusForMediaType:"), media);
        match status {
            1 => MicrophoneAuth::Restricted,
            2 => MicrophoneAuth::Denied,
            3 => MicrophoneAuth::Authorized,
            _ => MicrophoneAuth::NotDetermined,
        }
    }
}

#[repr(C)]
struct BlockDescriptor {
    reserved: u64,
    size: u64,
}

#[repr(C)]
struct BlockLiteral {
    isa: *const c_void,
    flags: i32,
    reserved: i32,
    invoke: unsafe extern "C" fn(*mut BlockLiteral, bool),
    descriptor: *const BlockDescriptor,
}

unsafe extern "C" fn mic_request_completion(_block: *mut BlockLiteral, granted: bool) {
    logger::info(
        "permission.microphone",
        format!("request completed granted={granted}"),
    );
}

extern "C" {
    static _NSConcreteStackBlock: *const c_void;
}

/// Запросить доступ к микрофону (AVCaptureDevice.requestAccess(for:.audio)).
pub fn request_microphone_access() {
    unsafe {
        let cls = class(c"AVCaptureDevice");
        if cls.is_null() {
            return;
        }
        static DESCRIPTOR: BlockDescriptor = BlockDescriptor {
            reserved: 0,
            size: std::mem::size_of::<BlockLiteral>() as u64,
        };
        let block = BlockLiteral {
            isa: _NSConcreteStackBlock,
            flags: 0,
            reserved: 0,
            invoke: mic_request_completion,
            descriptor: &DESCRIPTOR as *const BlockDescriptor,
        };
        let f: extern "C" fn(ObjcId, *mut c_void, CFTypeRef, *const BlockLiteral) -> () =
            std::mem::transmute(objc_msgSend as *const c_void);
        f(
            cls,
            sel(c"requestAccessForMediaType:completionHandler:"),
            AVMediaTypeAudio,
            &block as *const BlockLiteral,
        );
    }
}

pub fn accessibility_trusted() -> bool {
    unsafe { AXIsProcessTrusted() != 0 }
}

pub fn accessibility_trusted_with_prompt() -> bool {
    unsafe {
        let key = kAXTrustedCheckOptionPrompt;
        let value = kCFBooleanTrue;
        let keys = [key];
        let values = [value];
        let dict = CFDictionaryCreate(
            std::ptr::null(),
            keys.as_ptr(),
            values.as_ptr(),
            1,
            &kCFTypeDictionaryKeyCallBacks as *const u8 as *const c_void,
            &kCFTypeDictionaryValueCallBacks as *const u8 as *const c_void,
        );
        if dict.is_null() {
            return AXIsProcessTrusted() != 0;
        }
        let trusted = AXIsProcessTrustedWithOptions(dict) != 0;
        CFRelease(dict);
        trusted
    }
}

pub fn input_monitoring_granted() -> bool {
    unsafe { CGPreflightListenEventAccess() }
}

pub fn request_input_monitoring() -> bool {
    unsafe { CGRequestListenEventAccess() }
}

/// Открыть панель системных настроек по URL (через `open`).
pub fn open_url(url: &str) -> Result<(), String> {
    let status = std::process::Command::new("open")
        .arg(url)
        .status()
        .map_err(|e| format!("open: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("open завершился с кодом {:?}", status.code()))
    }
}

pub fn open_permission_pane(kind: crate::permissions::PermissionKind) -> Result<(), String> {
    let url = match kind {
        crate::permissions::PermissionKind::Microphone => {
            "x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone"
        }
        crate::permissions::PermissionKind::Accessibility => {
            "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility"
        }
        crate::permissions::PermissionKind::InputMonitoring => {
            "x-apple.systempreferences:com.apple.preference.security?Privacy_ListenEvent"
        }
    };
    open_url(url)
}

// --- Frontmost application / focus ---

#[derive(Debug, Clone)]
pub struct FrontmostApp {
    pub pid: i32,
    pub bundle_id: Option<String>,
    pub name: Option<String>,
}

pub fn frontmost_app() -> Option<FrontmostApp> {
    unsafe {
        let pool = AutoreleasePool::new();
        let ws_cls = class(c"NSWorkspace");
        if ws_cls.is_null() {
            drop(pool);
            return None;
        }
        let ws = msg_send0(ws_cls, sel(c"sharedWorkspace"));
        let app = msg_send0(ws, sel(c"frontmostApplication"));
        if app.is_null() {
            drop(pool);
            return None;
        }
        let pid = msg_send_i64(app, sel(c"processIdentifier")) as i32;
        let bid_obj = msg_send0(app, sel(c"bundleIdentifier"));
        let bundle_id = nsstring_to_string(bid_obj);
        let name_obj = msg_send0(app, sel(c"localizedName"));
        let name = nsstring_to_string(name_obj);
        drop(pool);
        Some(FrontmostApp {
            pid,
            bundle_id,
            name,
        })
    }
}

pub fn is_frontmost_self() -> bool {
    if let Some(app) = frontmost_app() {
        if app.pid == std::process::id() as i32 {
            return true;
        }
        if let Some(bid) = app.bundle_id {
            if bid == APP_ID {
                return true;
            }
        }
    }
    false
}

pub fn activate_pid(pid: i32) -> bool {
    if pid <= 0 {
        return false;
    }
    unsafe {
        let pool = AutoreleasePool::new();
        let cls = class(c"NSRunningApplication");
        if cls.is_null() {
            drop(pool);
            return false;
        }
        let f: extern "C" fn(ObjcId, *mut c_void, i32) -> ObjcId =
            std::mem::transmute(objc_msgSend as *const c_void);
        let app = f(cls, sel(c"runningApplicationWithProcessIdentifier:"), pid);
        if app.is_null() {
            drop(pool);
            return false;
        }
        // NSApplicationActivateAllWindows (1) | NSApplicationActivateIgnoringOtherApps (2)
        let ok = msg_send_u64_arg(app, sel(c"activateWithOptions:"), 3);
        drop(pool);
        ok
    }
}

static LAST_OTHER_PID: AtomicI32 = AtomicI32::new(0);
static FOCUS_TRACKER_STARTED: OnceLock<()> = OnceLock::new();

/// Фоновый трекер прежнего активного приложения (для возврата фокуса после клика по Dock).
pub fn start_focus_tracker() {
    let _ = FOCUS_TRACKER_STARTED.get_or_init(|| {
        std::thread::Builder::new()
            .name("voiceinput-focus-tracker".to_string())
            .spawn(|| loop {
                if let Some(app) = frontmost_app() {
                    let self_pid = std::process::id() as i32;
                    let is_self = app.pid == self_pid || app.bundle_id.as_deref() == Some(APP_ID);
                    if !is_self && app.pid > 0 {
                        LAST_OTHER_PID.store(app.pid, Ordering::Relaxed);
                    }
                }
                std::thread::sleep(Duration::from_millis(200));
            })
            .map(|_| ())
            .unwrap_or(())
    });
}

pub fn last_other_pid() -> Option<i32> {
    let pid = LAST_OTHER_PID.load(Ordering::Relaxed);
    if pid > 0 {
        Some(pid)
    } else {
        None
    }
}

/// Вернуть фокус прежнему приложению после клика по Dock (небольшая задержка).
pub fn restore_previous_focus() {
    let Some(pid) = last_other_pid() else {
        return;
    };
    if pid == std::process::id() as i32 {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("voiceinput-focus-restore".to_string())
        .spawn(move || {
            std::thread::sleep(Duration::from_millis(80));
            let ok = activate_pid(pid);
            logger::info("focus.restore", format!("pid={pid} ok={ok}"));
        });
}

/// Прямоугольник главного экрана: (width, height) в points (приблизительно).
pub fn main_screen_size() -> (f64, f64) {
    unsafe {
        let id = CGMainDisplayID();
        (
            CGDisplayPixelsWide(id) as f64,
            CGDisplayPixelsHigh(id) as f64,
        )
    }
}

// --- NSPasteboard ---

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PasteboardEntry {
    pub kind: String,
    pub data: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipboardSnapshotData {
    pub change_count: i64,
    pub items: Vec<Vec<PasteboardEntry>>,
}

const CLIPBOARD_MAX_BYTES: usize = 8 * 1024 * 1024;
const CLIPBOARD_MAX_TYPES_PER_ITEM: usize = 16;

pub fn pasteboard_change_count() -> i64 {
    unsafe {
        let pool = AutoreleasePool::new();
        let pb = msg_send0(class(c"NSPasteboard"), sel(c"generalPasteboard"));
        let count = if pb.is_null() {
            0
        } else {
            msg_send_i64(pb, sel(c"changeCount"))
        };
        drop(pool);
        count
    }
}

pub fn pasteboard_snapshot() -> ClipboardSnapshotData {
    unsafe {
        let pool = AutoreleasePool::new();
        let pb = msg_send0(class(c"NSPasteboard"), sel(c"generalPasteboard"));
        if pb.is_null() {
            drop(pool);
            return ClipboardSnapshotData {
                change_count: 0,
                items: Vec::new(),
            };
        }
        let change_count = msg_send_i64(pb, sel(c"changeCount"));
        let items_obj = msg_send0(pb, sel(c"pasteboardItems"));
        let mut items: Vec<Vec<PasteboardEntry>> = Vec::new();
        let mut total_bytes = 0usize;
        if !items_obj.is_null() {
            let count = msg_send_usize(items_obj, sel(c"count"));
            for item_idx in 0..count {
                if total_bytes >= CLIPBOARD_MAX_BYTES {
                    break;
                }
                let item = msg_send1(items_obj, sel(c"objectAtIndex:"), item_idx as ObjcId);
                if item.is_null() {
                    continue;
                }
                let types_obj = msg_send0(item, sel(c"types"));
                if types_obj.is_null() {
                    continue;
                }
                let type_count = msg_send_usize(types_obj, sel(c"count"));
                let mut entries = Vec::new();
                for type_idx in 0..type_count.min(CLIPBOARD_MAX_TYPES_PER_ITEM) {
                    if total_bytes >= CLIPBOARD_MAX_BYTES {
                        break;
                    }
                    let type_ns = msg_send1(types_obj, sel(c"objectAtIndex:"), type_idx as ObjcId);
                    let Some(kind) = nsstring_to_string(type_ns) else {
                        continue;
                    };
                    let data_obj = msg_send1(item, sel(c"dataForType:"), type_ns);
                    if data_obj.is_null() {
                        continue;
                    }
                    let len = msg_send_usize(data_obj, sel(c"length"));
                    if len == 0 || total_bytes + len > CLIPBOARD_MAX_BYTES {
                        continue;
                    }
                    let bytes_ptr = msg_send0(data_obj, sel(c"bytes"));
                    if bytes_ptr.is_null() {
                        continue;
                    }
                    let bytes = std::slice::from_raw_parts(bytes_ptr as *const u8, len).to_vec();
                    total_bytes += len;
                    entries.push(PasteboardEntry { kind, data: bytes });
                }
                if !entries.is_empty() {
                    items.push(entries);
                }
            }
        }
        drop(pool);
        ClipboardSnapshotData {
            change_count,
            items,
        }
    }
}

pub fn pasteboard_write_text(text: &str) -> i64 {
    unsafe {
        let pool = AutoreleasePool::new();
        let pb = msg_send0(class(c"NSPasteboard"), sel(c"generalPasteboard"));
        if pb.is_null() {
            drop(pool);
            return 0;
        }
        let _ = msg_send_i64(pb, sel(c"clearContents"));
        let ns_text = nsstring_from_str(text);
        let ns_type = nsstring_from_str("public.utf8-plain-text");
        let _ = msg_send2(pb, sel(c"setString:forType:"), ns_text, ns_type);
        let change_count = msg_send_i64(pb, sel(c"changeCount"));
        release(ns_text);
        release(ns_type);
        drop(pool);
        change_count
    }
}

pub fn pasteboard_restore(snapshot: &ClipboardSnapshotData) -> i64 {
    unsafe {
        let pool = AutoreleasePool::new();
        let pb = msg_send0(class(c"NSPasteboard"), sel(c"generalPasteboard"));
        if pb.is_null() {
            drop(pool);
            return 0;
        }
        let _ = msg_send_i64(pb, sel(c"clearContents"));
        if snapshot.items.is_empty() {
            let count = msg_send_i64(pb, sel(c"changeCount"));
            drop(pool);
            return count;
        }
        let array = msg_send0(class(c"NSMutableArray"), sel(c"array"));
        if array.is_null() {
            drop(pool);
            return msg_send_i64(pb, sel(c"changeCount"));
        }
        let item_cls = class(c"NSPasteboardItem");
        for entries in &snapshot.items {
            if entries.is_empty() {
                continue;
            }
            let item = msg_send0(msg_send0(item_cls, sel(c"alloc")), sel(c"init"));
            if item.is_null() {
                continue;
            }
            for entry in entries {
                let ns_type = nsstring_from_str(&entry.kind);
                let ns_data = msg_send_ptr_usize(
                    class(c"NSData"),
                    sel(c"dataWithBytes:length:"),
                    entry.data.as_ptr() as *const c_void,
                    entry.data.len(),
                );
                if !ns_data.is_null() {
                    let _ = msg_send2(item, sel(c"setData:forType:"), ns_data, ns_type);
                }
                release(ns_type);
            }
            let _ = msg_send1(array, sel(c"addObject:"), item);
            release(item);
        }
        let _ = msg_send1(pb, sel(c"writeObjects:"), array);
        let count = msg_send_i64(pb, sel(c"changeCount"));
        drop(pool);
        count
    }
}

// --- Synthetic events ---

pub fn post_cmd_v() {
    unsafe {
        let source = CGEventSourceCreate(K_CG_EVENT_SOURCE_STATE_PRIVATE);
        let down = CGEventCreateKeyboardEvent(source, VK_ANSI_V, true);
        let up = CGEventCreateKeyboardEvent(source, VK_ANSI_V, false);
        if !down.is_null() {
            CGEventSetFlags(down, K_CG_EVENT_FLAG_MASK_COMMAND);
            CGEventPost(K_CG_HID_EVENT_TAP, down);
            CFRelease(down);
        }
        std::thread::sleep(Duration::from_millis(2));
        if !up.is_null() {
            CGEventSetFlags(up, K_CG_EVENT_FLAG_MASK_COMMAND);
            CGEventPost(K_CG_HID_EVENT_TAP, up);
            CFRelease(up);
        }
        if !source.is_null() {
            CFRelease(source);
        }
    }
}

pub fn post_unicode_string(text: &str) {
    unsafe {
        let source = CGEventSourceCreate(K_CG_EVENT_SOURCE_STATE_PRIVATE);
        for ch in text.chars() {
            let mut buf = [0u16; 4];
            let units = ch.encode_utf16(&mut buf);
            let down = CGEventCreateKeyboardEvent(source, 0, true);
            let up = CGEventCreateKeyboardEvent(source, 0, false);
            if !down.is_null() {
                CGEventKeyboardSetUnicodeString(down, units.len(), units.as_ptr());
                CGEventPost(K_CG_HID_EVENT_TAP, down);
                CFRelease(down);
            }
            if !up.is_null() {
                CGEventKeyboardSetUnicodeString(up, units.len(), units.as_ptr());
                CGEventPost(K_CG_HID_EVENT_TAP, up);
                CFRelease(up);
            }
        }
        if !source.is_null() {
            CFRelease(source);
        }
    }
}

pub fn post_enter() {
    unsafe {
        let source = CGEventSourceCreate(K_CG_EVENT_SOURCE_STATE_PRIVATE);
        let down = CGEventCreateKeyboardEvent(source, 36, true);
        let up = CGEventCreateKeyboardEvent(source, 36, false);
        if !down.is_null() {
            CGEventPost(K_CG_HID_EVENT_TAP, down);
            CFRelease(down);
        }
        std::thread::sleep(Duration::from_millis(2));
        if !up.is_null() {
            CGEventPost(K_CG_HID_EVENT_TAP, up);
            CFRelease(up);
        }
        if !source.is_null() {
            CFRelease(source);
        }
    }
}

pub fn post_backspaces(count: u32) {
    if count == 0 {
        return;
    }
    unsafe {
        let source = CGEventSourceCreate(K_CG_EVENT_SOURCE_STATE_PRIVATE);
        for _ in 0..count {
            let down = CGEventCreateKeyboardEvent(source, 51, true);
            let up = CGEventCreateKeyboardEvent(source, 51, false);
            if !down.is_null() {
                CGEventPost(K_CG_HID_EVENT_TAP, down);
                CFRelease(down);
            }
            if !up.is_null() {
                CGEventPost(K_CG_HID_EVENT_TAP, up);
                CFRelease(up);
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        if !source.is_null() {
            CFRelease(source);
        }
    }
}

// --- CGEventTap helpers ---

pub fn create_listen_event_tap(
    mask: u64,
    callback: TapCallback,
    user_info: *mut c_void,
) -> Option<CFMachPortRef> {
    let tap = unsafe {
        CGEventTapCreate(
            K_CG_SESSION_EVENT_TAP,
            K_CG_HEAD_INSERT_EVENT_TAP,
            K_CG_EVENT_TAP_OPTION_LISTEN_ONLY,
            mask,
            callback,
            user_info,
        )
    };
    if tap.is_null() {
        None
    } else {
        Some(tap)
    }
}

pub fn enable_event_tap(tap: CFMachPortRef, enabled: bool) {
    if !tap.is_null() {
        unsafe { CGEventTapEnable(tap, enabled) };
    }
}

pub fn add_tap_to_current_runloop(tap: CFMachPortRef) -> (CFRunLoopRef, CFRunLoopSourceRef) {
    unsafe {
        let rl = CFRunLoopGetCurrent();
        let source = CFMachPortCreateRunLoopSource(std::ptr::null(), tap, 0);
        if !source.is_null() {
            CFRunLoopAddSource(rl, source, kCFRunLoopCommonModes);
        }
        (rl, source)
    }
}

pub fn remove_tap_from_runloop(rl: CFRunLoopRef, tap: CFMachPortRef, source: CFRunLoopSourceRef) {
    unsafe {
        if !source.is_null() {
            CFRunLoopRemoveSource(rl, source, kCFRunLoopCommonModes);
            CFRelease(source as CFTypeRef);
        }
        if !tap.is_null() {
            CFMachPortInvalidate(tap);
            CFRelease(tap as CFTypeRef);
        }
    }
}

pub fn stop_runloop(rl: CFRunLoopRef) {
    if !rl.is_null() {
        unsafe { CFRunLoopStop(rl) };
    }
}

pub fn run_current_runloop() {
    unsafe { CFRunLoopRun() };
}

pub fn tap_keycode(event: CGEventRef) -> u16 {
    if event.is_null() {
        return 0;
    }
    unsafe {
        let code = CGEventGetIntegerValueField(event, K_CG_KEYBOARD_EVENT_KEYCODE);
        (code & 0xFFFF) as u16
    }
}

pub fn tap_flags(event: CGEventRef) -> u64 {
    if event.is_null() {
        return 0;
    }
    unsafe { CGEventGetFlags(event) }
}

pub fn tap_event_type(event: CGEventRef) -> u32 {
    // type передаётся в callback; отдельного вызова CGEventGetType нет в списке FFI.
    let _ = event;
    0
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemPowerEvent {
    WillSleep,
    SleepCancelled,
    Wake,
    ScreenLocked,
    ScreenUnlocked,
}

static SYSTEM_POWER_TX: OnceLock<tokio::sync::mpsc::UnboundedSender<SystemPowerEvent>> =
    OnceLock::new();
static POWER_CONNECT_PORT: AtomicU32 = AtomicU32::new(0);

fn send_system_power_event(event: SystemPowerEvent) {
    if let Some(tx) = SYSTEM_POWER_TX.get() {
        let _ = tx.send(event);
    }
}

unsafe extern "C" fn system_power_callback(
    _refcon: *mut c_void,
    _service: u32,
    message_type: u32,
    message_argument: *mut c_void,
) {
    match message_type {
        K_IO_MESSAGE_CAN_SYSTEM_SLEEP | K_IO_MESSAGE_SYSTEM_WILL_SLEEP => {
            let port = POWER_CONNECT_PORT.load(Ordering::Relaxed);
            if port != 0 {
                let _ = IOAllowPowerChange(port, message_argument as isize);
            }
            if message_type == K_IO_MESSAGE_SYSTEM_WILL_SLEEP {
                send_system_power_event(SystemPowerEvent::WillSleep);
            }
        }
        K_IO_MESSAGE_SYSTEM_WILL_NOT_SLEEP => {
            send_system_power_event(SystemPowerEvent::SleepCancelled);
        }
        K_IO_MESSAGE_SYSTEM_WILL_POWER_ON => {
            send_system_power_event(SystemPowerEvent::Wake);
        }
        K_IO_MESSAGE_SYSTEM_HAS_POWERED_ON => {
            send_system_power_event(SystemPowerEvent::Wake);
        }
        _ => {}
    }
}

/// Слежение за сном/пробуждением системы и блокировкой экрана.
pub fn spawn_system_power_monitor(tx: tokio::sync::mpsc::UnboundedSender<SystemPowerEvent>) {
    let _ = SYSTEM_POWER_TX.set(tx);
    let _ = std::thread::Builder::new()
        .name("voiceinput-power-monitor".to_string())
        .spawn(|| unsafe {
            let mut port_ref: IONotificationPortRef = std::ptr::null_mut();
            let mut notifier: u32 = 0;
            let connect = IORegisterForSystemPower(
                std::ptr::null_mut(),
                &mut port_ref,
                system_power_callback,
                &mut notifier,
            );
            if connect == 0 || port_ref.is_null() {
                logger::warn(
                    "power.monitor_register_failed",
                    format!("connect={connect} port_null={}", port_ref.is_null()),
                );
                return;
            }
            POWER_CONNECT_PORT.store(connect, Ordering::Relaxed);
            let source = IONotificationPortGetRunLoopSource(port_ref);
            if source.is_null() {
                logger::warn("power.monitor_source_null", "нет run loop source");
                return;
            }
            let rl = CFRunLoopGetCurrent();
            CFRunLoopAddSource(rl, source, kCFRunLoopCommonModes);
            CFRunLoopRun();
        });
    let _ = std::thread::Builder::new()
        .name("voiceinput-wake-watchdog".to_string())
        .spawn(|| {
            let mut prev_wall = SystemTime::now();
            let mut prev_mono = Instant::now();
            let mut prev_locked = is_screen_locked();
            loop {
                std::thread::sleep(Duration::from_millis(500));
                let wall = SystemTime::now();
                let mono = Instant::now();
                let wall_ms = wall
                    .duration_since(prev_wall)
                    .map(|d| d.as_millis() as u64)
                    .unwrap_or(0);
                let mono_ms = mono.duration_since(prev_mono).as_millis() as u64;
                prev_wall = wall;
                prev_mono = mono;
                if wall_ms > mono_ms.saturating_add(5_000) {
                    send_system_power_event(SystemPowerEvent::Wake);
                }
                let locked = is_screen_locked();
                if locked != prev_locked {
                    prev_locked = locked;
                    send_system_power_event(if locked {
                        SystemPowerEvent::ScreenLocked
                    } else {
                        SystemPowerEvent::ScreenUnlocked
                    });
                }
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pasteboard_write_snapshot_restore_roundtrip() {
        let before = pasteboard_change_count();
        let snapshot = pasteboard_snapshot();
        assert!(before >= 0);
        let changed = pasteboard_write_text("voiceinput-pasteboard-test");
        assert!(changed > before);
        let after_write = pasteboard_snapshot();
        assert!(after_write.change_count >= changed);
        assert!(
            after_write
                .items
                .iter()
                .flatten()
                .any(|e| e.kind == "public.utf8-plain-text"
                    && e.data == b"voiceinput-pasteboard-test")
        );
        let restored = pasteboard_restore(&snapshot);
        assert!(restored > changed);
        let final_count = pasteboard_change_count();
        assert!(final_count >= restored);
        let final_snapshot = pasteboard_snapshot();
        assert_eq!(final_snapshot.items, snapshot.items);
    }

    #[test]
    fn read_only_framework_calls_do_not_crash() {
        let _ = current_power_source();
        let _ = microphone_authorization_status();
        let _ = seconds_since_last_hid_event();
        let _ = is_secure_input_enabled();
        let _ = accessibility_trusted();
        let _ = input_monitoring_granted();
        let _ = pasteboard_change_count();
        let _ = frontmost_app();
        let _ = is_frontmost_self();
        let _ = is_screen_locked();
        let _ = main_screen_size();
    }
}
