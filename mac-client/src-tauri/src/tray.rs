use std::sync::Mutex;

use tauri::image::Image;
use tauri::menu::{CheckMenuItem, MenuBuilder, MenuItem};
use tauri::tray::{TrayIcon, TrayIconBuilder};
use tauri::{AppHandle, Wry};

use crate::config::ClientConfig;
use crate::state::{menu_status_lines, CaptureUi, ClientUiState, ConnectionState};
use voiceinput_protocol::msg::{HubState, TargetMode};

pub struct TrayHandles {
    pub tray: TrayIcon<Wry>,
    pub status_item: MenuItem<Wry>,
    pub state_item: MenuItem<Wry>,
    pub self_item: CheckMenuItem<Wry>,
    pub auto_item: CheckMenuItem<Wry>,
    pub voice_item: CheckMenuItem<Wry>,
    last_icon: Mutex<String>,
}

pub fn build_tray(app: &AppHandle, cfg: &ClientConfig) -> tauri::Result<TrayHandles> {
    let status_item = MenuItem::with_id(app, "status", "Цель: подключение…", false, None::<&str>)?;
    let state_item = MenuItem::with_id(
        app,
        "state_item",
        "Состояние: Ожидание",
        false,
        None::<&str>,
    )?;
    let self_item = CheckMenuItem::with_id(
        app,
        "select_self",
        "Использовать этот компьютер",
        true,
        false,
        None::<&str>,
    )?;
    let auto_item = CheckMenuItem::with_id(
        app,
        "select_auto",
        "Авто (по активности)",
        true,
        true,
        None::<&str>,
    )?;
    let voice_item = CheckMenuItem::with_id(
        app,
        "voice_commands",
        "Голосовые команды (встроенный микрофон)",
        true,
        cfg.language.voice_commands_on_builtin_mic,
        None::<&str>,
    )?;
    let settings_item = MenuItem::with_id(app, "settings", "Настройки…", true, None::<&str>)?;
    let quit_item = MenuItem::with_id(app, "quit", "Выйти", true, Some("CmdOrCtrl+Q"))?;

    let menu = MenuBuilder::new(app)
        .item(&status_item)
        .item(&state_item)
        .separator()
        .item(&self_item)
        .item(&auto_item)
        .separator()
        .item(&voice_item)
        .separator()
        .item(&settings_item)
        .item(&quit_item)
        .build()?;

    let icon = Image::from_bytes(include_bytes!("../icons/tray.png"))?;
    let tray = TrayIconBuilder::with_id("voiceinput-tray")
        .icon_templated(icon)
        .menu(&menu)
        .show_menu_on_left_click(true)
        .tooltip("VoiceInput")
        .on_menu_event(crate::app::handle_menu_event)
        .build(app)?;

    Ok(TrayHandles {
        tray,
        status_item,
        state_item,
        self_item,
        auto_item,
        voice_item,
        last_icon: Mutex::new("idle".to_string()),
    })
}

pub fn update_tray(handles: &TrayHandles, ui: &ClientUiState, cfg: &ClientConfig) {
    let (target_text, state_text) = menu_status_lines(ui, None);
    let status_text = match &ui.connection {
        ConnectionState::Connected => target_text.clone(),
        ConnectionState::Connecting => "Подключение к серверу…".to_string(),
        ConnectionState::Reconnecting { attempt } => format!("Переподключение… ({attempt})"),
        ConnectionState::Disconnected { .. } => "Сервер не запущен".to_string(),
    };
    let _ = handles.status_item.set_text(&status_text);
    let _ = handles
        .state_item
        .set_text(format!("Состояние: {state_text}"));
    let pinned_self = ui.is_target
        && ui
            .target
            .as_ref()
            .and_then(|t| t.mode)
            .map(|m| m == TargetMode::Pinned)
            .unwrap_or(false);
    let auto_mode = ui
        .target
        .as_ref()
        .and_then(|t| t.mode)
        .map(|m| m == TargetMode::Auto)
        .unwrap_or(true);
    let _ = handles.self_item.set_checked(pinned_self);
    let _ = handles.auto_item.set_checked(auto_mode);
    let _ = handles
        .voice_item
        .set_checked(cfg.language.voice_commands_on_builtin_mic);
    let tooltip = format!("VoiceInput · {target_text} · {state_text}");
    let _ = handles.tray.set_tooltip(Some(&tooltip));

    let icon_state = match ui.hub_state {
        HubState::Recording => "recording",
        HubState::Listening => "listening",
        HubState::Processing => "processing",
        HubState::Idle => match ui.capture {
            CaptureUi::PromptRecording => "recording",
            CaptureUi::CommandsStreaming => "listening",
            CaptureUi::Off => "idle",
        },
    };
    let mut last = handles.last_icon.lock().unwrap_or_else(|e| e.into_inner());
    if *last != icon_state {
        let (bytes, template): (&'static [u8], bool) = match icon_state {
            "recording" => (include_bytes!("../icons/tray_recording.png"), false),
            "listening" => (include_bytes!("../icons/tray_listening.png"), false),
            "processing" => (include_bytes!("../icons/tray_processing.png"), false),
            _ => (include_bytes!("../icons/tray.png"), true),
        };
        if let Ok(img) = Image::from_bytes(bytes) {
            if template {
                let _ = handles.tray.set_icon_templated(Some(img));
            } else {
                let _ = handles.tray.set_icon(Some(img));
            }
        }
        *last = icon_state.to_string();
    }
}
