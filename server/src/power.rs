use crate::config::Config;
use crate::engine::EngineHandle;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::oneshot;
use voiceinput_protocol::msg::HubState;

pub fn parse_ac_power(pmset_output: &str) -> Option<bool> {
    if pmset_output.contains("'AC Power'") {
        Some(true)
    } else if pmset_output.contains("'Battery Power'") {
        Some(false)
    } else {
        None
    }
}

async fn detect_ac_power() -> Option<bool> {
    let out = tokio::process::Command::new("pmset")
        .args(["-g", "batt"])
        .output()
        .await
        .ok()?;
    if !out.status.success() {
        return None;
    }
    parse_ac_power(&String::from_utf8_lossy(&out.stdout))
}

#[cfg(target_os = "macos")]
mod mac {
    use std::ffi::{CString, c_char, c_void};

    const CF_UTF8: u32 = 0x0800_0100;
    const IO_PM_ASSERTION_LEVEL_ON: u32 = 255;

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFStringCreateWithCString(
            alloc: *const c_void,
            c_str: *const c_char,
            encoding: u32,
        ) -> *const c_void;
        fn CFRelease(cf: *const c_void);
    }

    #[link(name = "IOKit", kind = "framework")]
    unsafe extern "C" {
        fn IOPMAssertionCreateWithName(
            assertion_type: *const c_void,
            assertion_level: u32,
            assertion_name: *const c_void,
            assertion_id: *mut u32,
        ) -> i32;
        fn IOPMAssertionRelease(assertion_id: u32) -> i32;
    }

    pub fn create(reason: &str) -> Option<u32> {
        let type_c = CString::new("PreventUserIdleSystemSleep").ok()?;
        let name_c = CString::new(reason).ok()?;
        // SAFETY: CFStringCreateWithCString accepts NUL-terminated UTF-8 C strings;
        // returned strings are released in this scope, and IOPMAssertionCreateWithName
        // receives valid CFStringRef pointers and an owned out-pointer for the id.
        unsafe {
            let typ = CFStringCreateWithCString(std::ptr::null(), type_c.as_ptr(), CF_UTF8);
            let name = CFStringCreateWithCString(std::ptr::null(), name_c.as_ptr(), CF_UTF8);
            if typ.is_null() || name.is_null() {
                if !typ.is_null() {
                    CFRelease(typ);
                }
                if !name.is_null() {
                    CFRelease(name);
                }
                return None;
            }
            let mut id: u32 = 0;
            let rc = IOPMAssertionCreateWithName(typ, IO_PM_ASSERTION_LEVEL_ON, name, &mut id);
            CFRelease(typ);
            CFRelease(name);
            if rc == 0 { Some(id) } else { None }
        }
    }

    pub fn release(id: u32) {
        // SAFETY: id was returned by IOPMAssertionCreateWithName in this process.
        unsafe {
            let _ = IOPMAssertionRelease(id);
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod mac {
    pub fn create(_reason: &str) -> Option<u32> {
        None
    }
    pub fn release(_id: u32) {}
}

struct Assertion {
    id: Option<u32>,
    reason: String,
}

impl Assertion {
    fn new(reason: String) -> Self {
        Self { id: None, reason }
    }

    fn apply(&mut self, enable: bool) {
        if enable && self.id.is_none() {
            self.id = mac::create(&self.reason);
            if self.id.is_some() {
                tracing::info!(reason = %self.reason, "power assertion acquired");
            }
        } else if !enable && self.id.is_some() {
            if let Some(id) = self.id.take() {
                mac::release(id);
            }
            tracing::info!("power assertion released");
        }
    }
}

impl Drop for Assertion {
    fn drop(&mut self) {
        if let Some(id) = self.id.take() {
            mac::release(id);
        }
    }
}

/// Keeps the Mac awake on AC when enabled by config (and optionally while recording),
/// releasing the IOKit assertion on battery or shutdown.
pub async fn run_power_manager(
    cfg: Arc<Config>,
    engine: EngineHandle,
    mut shutdown: oneshot::Receiver<()>,
) {
    let mut assertion = Assertion::new(cfg.power.assertion_reason.clone());
    let mut tick = tokio::time::interval(Duration::from_secs(30));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            _ = tick.tick() => {
                let ac = detect_ac_power().await.unwrap_or(false);
                let recording = if cfg.power.keep_awake_while_recording {
                    let snap = engine.query().await;
                    snap.state == HubState::Recording || snap.state == HubState::Processing
                } else {
                    false
                };
                assertion.apply(cfg.power.keep_awake_on_ac && (ac || recording));
            }
            _ = &mut shutdown => {
                assertion.apply(false);
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_pmset_battery_output() {
        assert_eq!(
            parse_ac_power(
                "Now drawing from 'AC Power'\n -InternalBattery-0 (id=1)\t100%; charged;"
            ),
            Some(true)
        );
        assert_eq!(
            parse_ac_power("Now drawing from 'Battery Power'\n -InternalBattery-0\t80%;"),
            Some(false)
        );
        assert_eq!(parse_ac_power("garbage"), None);
    }
}
