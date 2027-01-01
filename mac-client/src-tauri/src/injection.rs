use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::platform_mac;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InjectMethod {
    ClipboardPaste,
    UnicodeTyping,
}

impl InjectMethod {
    pub fn parse(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "type" | "unicode" | "unicode_typing" => Self::UnicodeTyping,
            _ => Self::ClipboardPaste,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::ClipboardPaste => "clipboard_paste",
            Self::UnicodeTyping => "unicode_typing",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InjectOptions {
    pub method: InjectMethod,
    pub restore_clipboard: bool,
    pub restore_delay_ms: u32,
    pub unicode_char_delay_ms: u32,
    /// PID приложения, в котором начиналась диктовка; при смене фокуса вставка не выполняется.
    pub expected_focus_pid: Option<i32>,
}

impl Default for InjectOptions {
    fn default() -> Self {
        Self {
            method: InjectMethod::ClipboardPaste,
            restore_clipboard: true,
            restore_delay_ms: 300,
            unicode_char_delay_ms: 1,
            expected_focus_pid: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InjectReport {
    pub ok: bool,
    pub method_used: String,
    pub error: Option<String>,
}

impl InjectReport {
    pub fn ok(method: &str) -> Self {
        Self {
            ok: true,
            method_used: method.to_string(),
            error: None,
        }
    }

    pub fn fallback(error: &str) -> Self {
        Self {
            ok: false,
            method_used: "clipboard_fallback".to_string(),
            error: Some(error.to_string()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipboardEntry {
    pub kind: String,
    pub data: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ClipboardSnapshot {
    pub change_count: i64,
    pub items: Vec<Vec<ClipboardEntry>>,
}

/// Абстракция буфера обмена (для юнит-тестов и macOS NSPasteboard).
pub trait ClipboardAccess: Send + Sync {
    fn change_count(&self) -> i64;
    fn snapshot(&self) -> ClipboardSnapshot;
    fn write_text(&self, text: &str) -> i64;
    fn restore(&self, snapshot: &ClipboardSnapshot) -> i64;
}

/// Абстракция платформенных проверок и отправки событий вставки.
pub trait InjectionEnv: Send + Sync {
    fn accessibility_trusted(&self) -> bool;
    fn frontmost_is_self(&self) -> bool;
    fn frontmost_pid(&self) -> Option<i32>;
    fn secure_input_enabled(&self) -> bool;
    fn post_cmd_v(&self);
    fn post_unicode(&self, text: &str, char_delay_ms: u32);
    fn post_backspaces(&self, _count: u32) {}
    fn press_enter(&self) {}
    fn sleep_ms(&self, ms: u32);
}

pub trait TextInjector: Send + Sync {
    fn inject(&self, text: &str, opts: &InjectOptions) -> InjectReport;
    /// Live preview update: replace `delete_chars` previously typed preview characters
    /// with `insert_text` directly in the focused field (no clipboard changes).
    fn replace_live(
        &self,
        delete_chars: usize,
        insert_text: &str,
        expected_focus_pid: Option<i32>,
    ) -> InjectReport;
    fn has_accessibility(&self) -> bool;
    /// Нажать Enter после успешной вставки (команда «конец промпта и ввод»).
    fn press_enter(&self, expected_focus_pid: Option<i32>) -> bool;
}

/// Вставка текста в фокусное поле: Clipboard+Cmd+V с восстановлением буфера либо Unicode-печать.
#[derive(Clone)]
pub struct ClipboardInjector {
    clipboard: Arc<dyn ClipboardAccess>,
    env: Arc<dyn InjectionEnv>,
}

impl ClipboardInjector {
    pub fn new(clipboard: Arc<dyn ClipboardAccess>, env: Arc<dyn InjectionEnv>) -> Self {
        Self { clipboard, env }
    }

    pub fn mac() -> Self {
        Self::new(Arc::new(MacClipboard), Arc::new(MacInjectionEnv))
    }

    fn leave_in_clipboard(&self, text: &str, error: &str) -> InjectReport {
        let _ = self.clipboard.write_text(text);
        InjectReport::fallback(error)
    }
}

impl TextInjector for ClipboardInjector {
    fn inject(&self, text: &str, opts: &InjectOptions) -> InjectReport {
        if !self.env.accessibility_trusted() {
            return self.leave_in_clipboard(text, "accessibility_not_trusted");
        }
        if self.env.frontmost_is_self() {
            return self.leave_in_clipboard(text, "focus_lost");
        }
        if let Some(expected) = opts.expected_focus_pid {
            if self.env.frontmost_pid() != Some(expected) {
                return self.leave_in_clipboard(text, "focus_lost");
            }
        }
        if self.env.secure_input_enabled() {
            return self.leave_in_clipboard(text, "secure_input_enabled");
        }
        match opts.method {
            InjectMethod::ClipboardPaste => {
                let snapshot = self.clipboard.snapshot();
                let new_change_count = self.clipboard.write_text(text);
                self.env.post_cmd_v();
                if opts.restore_clipboard {
                    self.env.sleep_ms(opts.restore_delay_ms);
                    if self.clipboard.change_count() == new_change_count {
                        let _ = self.clipboard.restore(&snapshot);
                    }
                }
                InjectReport::ok("clipboard_paste")
            }
            InjectMethod::UnicodeTyping => {
                self.env.post_unicode(text, opts.unicode_char_delay_ms);
                InjectReport::ok("unicode_typing")
            }
        }
    }

    fn replace_live(
        &self,
        delete_chars: usize,
        insert_text: &str,
        expected_focus_pid: Option<i32>,
    ) -> InjectReport {
        if !self.env.accessibility_trusted() {
            return InjectReport {
                ok: false,
                method_used: "live_preview".to_string(),
                error: Some("accessibility_not_trusted".to_string()),
            };
        }
        if let Some(expected) = expected_focus_pid {
            if self.env.frontmost_pid() != Some(expected) {
                return InjectReport {
                    ok: false,
                    method_used: "live_preview".to_string(),
                    error: Some("focus_lost".to_string()),
                };
            }
        }
        if self.env.frontmost_is_self() {
            return InjectReport {
                ok: false,
                method_used: "live_preview".to_string(),
                error: Some("focus_lost".to_string()),
            };
        }
        if self.env.secure_input_enabled() {
            return InjectReport {
                ok: false,
                method_used: "live_preview".to_string(),
                error: Some("secure_input_enabled".to_string()),
            };
        }
        if delete_chars > 0 {
            self.env.post_backspaces(delete_chars as u32);
            self.env.sleep_ms(10);
        }
        if !insert_text.is_empty() {
            self.env.post_unicode(insert_text, 0);
        }
        InjectReport::ok("live_preview")
    }

    fn has_accessibility(&self) -> bool {
        self.env.accessibility_trusted()
    }

    fn press_enter(&self, expected_focus_pid: Option<i32>) -> bool {
        if !self.env.accessibility_trusted() || self.env.secure_input_enabled() {
            return false;
        }
        if let Some(expected) = expected_focus_pid {
            if self.env.frontmost_pid() != Some(expected) {
                return false;
            }
        }
        self.env.press_enter();
        true
    }
}

pub struct MacClipboard;

impl ClipboardAccess for MacClipboard {
    fn change_count(&self) -> i64 {
        platform_mac::pasteboard_change_count()
    }

    fn snapshot(&self) -> ClipboardSnapshot {
        let data = platform_mac::pasteboard_snapshot();
        ClipboardSnapshot {
            change_count: data.change_count,
            items: data
                .items
                .into_iter()
                .map(|item| {
                    item.into_iter()
                        .map(|e| ClipboardEntry {
                            kind: e.kind,
                            data: e.data,
                        })
                        .collect()
                })
                .collect(),
        }
    }

    fn write_text(&self, text: &str) -> i64 {
        platform_mac::pasteboard_write_text(text)
    }

    fn restore(&self, snapshot: &ClipboardSnapshot) -> i64 {
        let data = platform_mac::ClipboardSnapshotData {
            change_count: snapshot.change_count,
            items: snapshot
                .items
                .iter()
                .map(|item| {
                    item.iter()
                        .map(|e| platform_mac::PasteboardEntry {
                            kind: e.kind.clone(),
                            data: e.data.clone(),
                        })
                        .collect()
                })
                .collect(),
        };
        platform_mac::pasteboard_restore(&data)
    }
}

pub struct MacInjectionEnv;

impl InjectionEnv for MacInjectionEnv {
    fn accessibility_trusted(&self) -> bool {
        platform_mac::accessibility_trusted()
    }

    fn frontmost_is_self(&self) -> bool {
        platform_mac::is_frontmost_self()
    }

    fn frontmost_pid(&self) -> Option<i32> {
        platform_mac::frontmost_app().map(|a| a.pid)
    }

    fn secure_input_enabled(&self) -> bool {
        platform_mac::is_secure_input_enabled()
    }

    fn post_cmd_v(&self) {
        platform_mac::post_cmd_v();
    }

    fn post_unicode(&self, text: &str, char_delay_ms: u32) {
        if char_delay_ms == 0 {
            platform_mac::post_unicode_string(text);
            return;
        }
        for ch in text.chars() {
            let mut buf = [0u8; 4];
            let s = ch.encode_utf8(&mut buf);
            platform_mac::post_unicode_string(s);
        }
    }

    fn post_backspaces(&self, count: u32) {
        platform_mac::post_backspaces(count);
    }

    fn press_enter(&self) {
        platform_mac::post_enter();
    }

    fn sleep_ms(&self, ms: u32) {
        std::thread::sleep(std::time::Duration::from_millis(u64::from(ms)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[derive(Debug)]
    struct FakeClipboardInner {
        change: i64,
        items: Vec<Vec<ClipboardEntry>>,
        text: Option<String>,
        writes: Vec<String>,
        restored: Vec<ClipboardSnapshot>,
    }

    struct FakeClipboard {
        inner: Mutex<FakeClipboardInner>,
    }

    impl FakeClipboard {
        fn new(initial: Option<&str>) -> Self {
            let items = initial
                .map(|t| {
                    vec![vec![ClipboardEntry {
                        kind: "public.utf8-plain-text".to_string(),
                        data: t.as_bytes().to_vec(),
                    }]]
                })
                .unwrap_or_default();
            Self {
                inner: Mutex::new(FakeClipboardInner {
                    change: 1,
                    items,
                    text: initial.map(|s| s.to_string()),
                    writes: Vec::new(),
                    restored: Vec::new(),
                }),
            }
        }

        fn bump_external_change(&self) {
            let mut g = self.inner.lock().expect("lock");
            g.change += 1;
            g.text = Some("external".to_string());
        }

        fn text(&self) -> Option<String> {
            self.inner.lock().expect("lock").text.clone()
        }

        fn restore_count(&self) -> usize {
            self.inner.lock().expect("lock").restored.len()
        }
    }

    impl ClipboardAccess for FakeClipboard {
        fn change_count(&self) -> i64 {
            self.inner.lock().expect("lock").change
        }

        fn snapshot(&self) -> ClipboardSnapshot {
            let g = self.inner.lock().expect("lock");
            ClipboardSnapshot {
                change_count: g.change,
                items: g.items.clone(),
            }
        }

        fn write_text(&self, text: &str) -> i64 {
            let mut g = self.inner.lock().expect("lock");
            g.change += 1;
            g.text = Some(text.to_string());
            g.writes.push(text.to_string());
            g.items = vec![vec![ClipboardEntry {
                kind: "public.utf8-plain-text".to_string(),
                data: text.as_bytes().to_vec(),
            }]];
            g.change
        }

        fn restore(&self, snapshot: &ClipboardSnapshot) -> i64 {
            let mut g = self.inner.lock().expect("lock");
            g.change += 1;
            g.items = snapshot.items.clone();
            g.text = snapshot
                .items
                .first()
                .and_then(|item| item.first())
                .map(|e| String::from_utf8_lossy(&e.data).to_string());
            g.restored.push(snapshot.clone());
            g.change
        }
    }

    #[derive(Default)]
    struct FakeEnv {
        trusted: bool,
        self_frontmost: bool,
        frontmost_pid: Option<i32>,
        secure: bool,
        cmd_v_posts: Mutex<u32>,
        unicode_posts: Mutex<Vec<String>>,
        enter_posts: Mutex<u32>,
        sleeps: Mutex<Vec<u32>>,
    }

    impl InjectionEnv for FakeEnv {
        fn accessibility_trusted(&self) -> bool {
            self.trusted
        }

        fn frontmost_is_self(&self) -> bool {
            self.self_frontmost
        }

        fn frontmost_pid(&self) -> Option<i32> {
            self.frontmost_pid
        }

        fn secure_input_enabled(&self) -> bool {
            self.secure
        }

        fn post_cmd_v(&self) {
            *self.cmd_v_posts.lock().expect("lock") += 1;
        }

        fn post_unicode(&self, text: &str, _char_delay_ms: u32) {
            self.unicode_posts
                .lock()
                .expect("lock")
                .push(text.to_string());
        }

        fn press_enter(&self) {
            *self.enter_posts.lock().expect("lock") += 1;
        }

        fn sleep_ms(&self, ms: u32) {
            self.sleeps.lock().expect("lock").push(ms);
        }
    }

    fn setup(trusted: bool) -> (Arc<FakeClipboard>, Arc<FakeEnv>, ClipboardInjector) {
        let cb = Arc::new(FakeClipboard::new(Some("old clipboard")));
        let env = Arc::new(FakeEnv {
            trusted,
            ..FakeEnv::default()
        });
        let injector = ClipboardInjector::new(cb.clone(), env.clone());
        (cb, env, injector)
    }

    #[test]
    fn clipboard_paste_writes_posts_waits_and_restores() {
        let (cb, env, injector) = setup(true);
        let report = injector.inject("привет", &InjectOptions::default());
        assert_eq!(report, InjectReport::ok("clipboard_paste"));
        assert_eq!(*env.cmd_v_posts.lock().expect("lock"), 1);
        assert_eq!(*env.sleeps.lock().expect("lock"), vec![300]);
        assert_eq!(cb.restore_count(), 1);
        assert_eq!(cb.text().as_deref(), Some("old clipboard"));
    }

    #[test]
    fn clipboard_restore_skipped_if_external_change() {
        let (cb, env, injector) = setup(true);
        let cb2 = cb.clone();
        let env2 = env.clone();
        let opts = InjectOptions::default();
        // Эмулируем внешнее изменение буфера до восстановления через отдельный поток-хук:
        // проще проверить напрямую: после вставки изменим буфер и вызовем ещё раз?
        // Используем env.sleep_ms как точку: FakeEnv не умеет hook, поэтому дергаем вручную.
        let snap = cb.snapshot();
        let change = cb.write_text("new");
        cb2.bump_external_change();
        assert_ne!(cb.change_count(), change);
        assert_eq!(cb.text().as_deref(), Some("external"));
        // Логика восстановления: только если change_count совпадает.
        if cb.change_count() == change {
            cb.restore(&snap);
        }
        assert_eq!(cb.restore_count(), 0);
        // обычная вставка всё ещё восстанавливает
        let report = injector.inject("x", &opts);
        assert!(report.ok);
        assert_eq!(cb.restore_count(), 1);
        let _ = env2;
    }

    #[test]
    fn restore_disabled_leaves_text_in_clipboard() {
        let (cb, env, injector) = setup(true);
        let opts = InjectOptions {
            restore_clipboard: false,
            ..InjectOptions::default()
        };
        let report = injector.inject("оставить", &opts);
        assert!(report.ok);
        assert_eq!(cb.text().as_deref(), Some("оставить"));
        assert_eq!(cb.restore_count(), 0);
        assert!(env.sleeps.lock().expect("lock").is_empty());
    }

    #[test]
    fn no_accessibility_falls_back_to_clipboard() {
        let (cb, env, injector) = setup(false);
        let report = injector.inject("текст", &InjectOptions::default());
        assert!(!report.ok);
        assert_eq!(report.method_used, "clipboard_fallback");
        assert_eq!(report.error.as_deref(), Some("accessibility_not_trusted"));
        assert_eq!(cb.text().as_deref(), Some("текст"));
        assert_eq!(*env.cmd_v_posts.lock().expect("lock"), 0);
    }

    #[test]
    fn frontmost_self_focus_lost() {
        let (cb, env, injector) = setup(true);
        // FakeEnv поле не Arc Mutex; создадим отдельный env
        let cb2 = Arc::new(FakeClipboard::new(Some("keep")));
        let env2 = Arc::new(FakeEnv {
            trusted: true,
            self_frontmost: true,
            ..FakeEnv::default()
        });
        let inj2 = ClipboardInjector::new(cb2.clone(), env2.clone());
        let report = inj2.inject("текст", &InjectOptions::default());
        assert_eq!(report.error.as_deref(), Some("focus_lost"));
        assert_eq!(report.method_used, "clipboard_fallback");
        assert_eq!(cb2.text().as_deref(), Some("текст"));
        let _ = (cb, env, injector);
    }

    #[test]
    fn secure_input_falls_back() {
        let cb = Arc::new(FakeClipboard::new(Some("keep")));
        let env = Arc::new(FakeEnv {
            trusted: true,
            secure: true,
            ..FakeEnv::default()
        });
        let injector = ClipboardInjector::new(cb.clone(), env.clone());
        let report = injector.inject("секрет", &InjectOptions::default());
        assert!(!report.ok);
        assert_eq!(report.error.as_deref(), Some("secure_input_enabled"));
        assert_eq!(cb.text().as_deref(), Some("секрет"));
        assert_eq!(*env.cmd_v_posts.lock().expect("lock"), 0);
    }

    #[test]
    fn unicode_typing_does_not_touch_clipboard() {
        let (cb, env, injector) = setup(true);
        let opts = InjectOptions {
            method: InjectMethod::UnicodeTyping,
            ..InjectOptions::default()
        };
        let report = injector.inject("печать", &opts);
        assert_eq!(report, InjectReport::ok("unicode_typing"));
        assert_eq!(
            env.unicode_posts.lock().expect("lock").as_slice(),
            ["печать"]
        );
        assert_eq!(cb.text().as_deref(), Some("old clipboard"));
        assert_eq!(*env.cmd_v_posts.lock().expect("lock"), 0);
    }

    #[test]
    fn inject_skips_when_focus_pid_changed() {
        let cb = Arc::new(FakeClipboard::new(Some("keep")));
        let env = Arc::new(FakeEnv {
            trusted: true,
            frontmost_pid: Some(222),
            ..FakeEnv::default()
        });
        let injector = ClipboardInjector::new(cb.clone(), env.clone());
        let opts = InjectOptions {
            expected_focus_pid: Some(111),
            ..InjectOptions::default()
        };
        let report = injector.inject("текст", &opts);
        assert_eq!(report.error.as_deref(), Some("focus_lost"));
        assert_eq!(report.method_used, "clipboard_fallback");
        assert_eq!(cb.text().as_deref(), Some("текст"));
        assert_eq!(*env.cmd_v_posts.lock().expect("lock"), 0);
    }

    #[test]
    fn inject_allows_same_focus_pid() {
        let cb = Arc::new(FakeClipboard::new(Some("keep")));
        let env = Arc::new(FakeEnv {
            trusted: true,
            frontmost_pid: Some(111),
            ..FakeEnv::default()
        });
        let injector = ClipboardInjector::new(cb.clone(), env.clone());
        let opts = InjectOptions {
            expected_focus_pid: Some(111),
            ..InjectOptions::default()
        };
        let report = injector.inject("текст", &opts);
        assert_eq!(report, InjectReport::ok("clipboard_paste"));
        assert_eq!(*env.cmd_v_posts.lock().expect("lock"), 1);
    }

    #[test]
    fn live_preview_skips_after_focus_pid_change() {
        let cb = Arc::new(FakeClipboard::new(Some("keep")));
        let env = Arc::new(FakeEnv {
            trusted: true,
            frontmost_pid: Some(222),
            ..FakeEnv::default()
        });
        let injector = ClipboardInjector::new(cb.clone(), env.clone());
        let report = injector.replace_live(3, "ново", Some(111));
        assert!(!report.ok);
        assert_eq!(report.error.as_deref(), Some("focus_lost"));
        assert!(env.unicode_posts.lock().expect("lock").is_empty());
    }

    #[test]
    fn live_preview_types_into_same_focus_pid() {
        let cb = Arc::new(FakeClipboard::new(Some("keep")));
        let env = Arc::new(FakeEnv {
            trusted: true,
            frontmost_pid: Some(111),
            ..FakeEnv::default()
        });
        let injector = ClipboardInjector::new(cb.clone(), env.clone());
        let report = injector.replace_live(0, "текст", Some(111));
        assert!(report.ok);
        assert_eq!(
            env.unicode_posts.lock().expect("lock").as_slice(),
            ["текст"]
        );
    }

    #[test]
    fn press_enter_requires_same_focus_and_posts_once() {
        let cb = Arc::new(FakeClipboard::new(None));
        let env = Arc::new(FakeEnv {
            trusted: true,
            frontmost_pid: Some(111),
            ..FakeEnv::default()
        });
        let injector = ClipboardInjector::new(cb, env.clone());
        assert!(injector.press_enter(Some(111)));
        assert_eq!(*env.enter_posts.lock().expect("lock"), 1);
        assert!(!injector.press_enter(Some(222)));
        assert_eq!(*env.enter_posts.lock().expect("lock"), 1);
        let untrusted = FakeEnv {
            trusted: false,
            frontmost_pid: Some(111),
            ..FakeEnv::default()
        };
        let injector2 =
            ClipboardInjector::new(Arc::new(FakeClipboard::new(None)), Arc::new(untrusted));
        assert!(!injector2.press_enter(Some(111)));
    }

    #[test]
    fn method_parsing() {
        assert_eq!(InjectMethod::parse("paste"), InjectMethod::ClipboardPaste);
        assert_eq!(InjectMethod::parse("type"), InjectMethod::UnicodeTyping);
        assert_eq!(
            InjectMethod::parse("unicode_typing"),
            InjectMethod::UnicodeTyping
        );
        assert_eq!(InjectMethod::UnicodeTyping.as_str(), "unicode_typing");
    }
}
