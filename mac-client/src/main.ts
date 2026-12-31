import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

type Language = "ru" | "en";

interface TargetRef {
  mode: "auto" | "pinned";
  client_id: string | null;
  name: string | null;
  zone: string | null;
  source_kind: string | null;
  source_id: string | null;
  reason: string | null;
}

interface SourceInfo {
  kind: string;
  id: string;
  online: boolean;
  zone: string;
}

interface PromptUi {
  prompt_id: string;
  started_at_ms: number | null;
  elapsed_ms: number | null;
}

interface LastTextUi {
  prompt_id: string;
  text: string;
  delivery: string;
  error: string | null;
}

interface UiError {
  code: string;
  message: string;
}

interface PermissionStatus {
  microphone: string;
  accessibility: boolean;
  input_monitoring: boolean;
}

interface ClientUiState {
  connection: { kind: string; attempt?: number; error?: string };
  server_version: string | null;
  protocol_version: number | null;
  target: TargetRef | null;
  is_target: boolean;
  source: SourceInfo | null;
  hub_state: string;
  active_prompt: PromptUi | null;
  language: string;
  allowed_languages: string[];
  recording_elapsed_ms: number | null;
  last_text: LastTextUi | null;
  capture: string;
  permissions: PermissionStatus;
  last_error: UiError | null;
  activity_unavailable: boolean;
  hotkey_label: string | null;
  voice_commands: boolean;
}

interface ClientConfig {
  version: number;
  client_id: string;
  name: string;
  zone: string;
  server: {
    ws_url: string;
    http_base: string;
    client_token: string;
    discover_mdns: boolean;
    connect_timeout_ms: number;
  };
  ui: {
    show_in_dock: boolean;
    launch_at_login: boolean;
    menu_bar_icon: boolean;
    hud_toast_on_target_change: boolean;
  };
  hotkey: {
    enabled: boolean;
    keycode: number;
    is_modifier: boolean;
    side: string | null;
    label: string;
    mode: string;
    hold_threshold_ms: number;
    double_tap_ms: number;
    esc_cancels: boolean;
  };
  capture: {
    device_id: string | null;
    mic_warm_policy: string;
    pre_roll_ms: number;
    archive_ring_ms: number;
    archive_upload_enabled: boolean;
  };
  injection: {
    method: string;
    restore_clipboard: boolean;
    restore_delay_ms: number;
    unicode_char_delay_ms: number;
  };
  language: {
    preferred: Language;
    voice_commands_on_builtin_mic: boolean;
  };
  logging: {
    level: string;
    log_transcripts: boolean;
  };
}

interface CaptureDeviceInfo {
  id: string;
  name: string;
  is_default: boolean;
  sample_rate: number;
  channels: number;
  transport: string;
}

let config: ClientConfig | null = null;

function byId<T extends HTMLElement>(id: string): T {
  const el = document.getElementById(id);
  if (!el) throw new Error(`missing element #${id}`);
  return el as T;
}

function showToast(message: string, timeoutMs = 3500): void {
  const toast = byId<HTMLElement>("toast");
  toast.textContent = message;
  toast.hidden = false;
  window.clearTimeout((showToast as unknown as { timer?: number }).timer);
  (showToast as unknown as { timer?: number }).timer = window.setTimeout(() => {
    toast.hidden = true;
  }, timeoutMs);
}

function setTab(name: string): void {
  document.querySelectorAll<HTMLButtonElement>(".tabs button").forEach((b) => {
    b.classList.toggle("active", b.dataset.tab === name);
  });
  document.querySelectorAll<HTMLElement>(".tab").forEach((s) => {
    s.hidden = s.id !== `tab-${name}`;
  });
}

function connectionText(c: ClientUiState["connection"]): string {
  if (c.kind === "connected") return "Подключено к серверу";
  if (c.kind === "connecting") return "Подключение к серверу…";
  if (c.kind === "reconnecting") return `Переподключение… (попытка ${c.attempt ?? 1})`;
  if (c.kind === "disconnected") return c.error ? `Сервер недоступен: ${c.error}` : "Сервер не запущен";
  return c.kind;
}

function hubLabel(s: string): string {
  return (
    { idle: "Ожидание", listening: "Слушаю", recording: "Запись", processing: "Обработка…" }[s] ??
    s
  );
}

function renderState(s: ClientUiState): void {
  byId("connection").textContent = connectionText(s.connection);
  const hub = byId("hub-state");
  hub.textContent = hubLabel(s.hub_state);
  hub.className = `badge ${s.hub_state}`;

  if (s.target) {
    const who = s.target.name ?? s.target.client_id ?? "—";
    if (s.target.mode === "pinned") {
      byId("target").textContent = s.is_target ? "Этот Mac (закреплён)" : `Цель: ${who} (закреплён)`;
    } else {
      byId("target").textContent = s.is_target ? "Авто: этот Mac" : `Авто: ${who}`;
    }
  } else {
    byId("target").textContent = "—";
  }
  byId("source").textContent = s.source ? `${s.source.kind} · ${s.source.id}` : "—";
  const cap: Record<string, string> = {
    off: "выкл",
    commands_streaming: "непрерывный поток команд",
    prompt_recording: "запись промпта",
  };
  byId("capture").textContent = cap[s.capture] ?? s.capture;
  byId("last-text").textContent = s.last_text
    ? `${s.last_text.delivery}${s.last_text.error ? ` (${s.last_text.error})` : ""}`
    : "—";
  const errRow = byId("last-error-row");
  if (s.last_error) {
    errRow.hidden = false;
    byId("last-error").textContent = `${s.last_error.code}: ${s.last_error.message}`;
  } else {
    errRow.hidden = true;
  }
  renderPermissions(s.permissions);
  if (s.hotkey_label) byId("hotkey_label").textContent = s.hotkey_label;
  const vc = byId<HTMLInputElement>("voice_commands");
  if (document.activeElement !== vc) vc.checked = s.voice_commands;
  if (s.activity_unavailable) {
    byId("status-card").classList.add("activity-off");
  }
}

function renderPermissions(p: PermissionStatus): void {
  const map: Record<string, string> = {
    authorized: "разрешено",
    denied: "запрещено",
    not_determined: "не запрошено",
    restricted: "ограничено",
  };
  byId("perm_mic").textContent = map[p.microphone] ?? p.microphone;
  byId("perm_ax").textContent = p.accessibility ? "разрешено" : "нет";
  byId("perm_im").textContent = p.input_monitoring ? "разрешено" : "нет";
}

function fillConfig(cfg: ClientConfig): void {
  config = cfg;
  byId<HTMLInputElement>("ws_url").value = cfg.server.ws_url;
  byId<HTMLInputElement>("http_base").value = cfg.server.http_base;
  byId<HTMLInputElement>("client_token").value = cfg.server.client_token;
  byId<HTMLInputElement>("name").value = cfg.name;
  byId<HTMLInputElement>("zone").value = cfg.zone;
  byId<HTMLInputElement>("client_id").value = cfg.client_id;
  byId<HTMLSelectElement>("language").value = cfg.language.preferred;
  byId<HTMLInputElement>("device_id").dataset.value = cfg.capture.device_id ?? "";
  byId<HTMLInputElement>("voice_commands").checked = cfg.language.voice_commands_on_builtin_mic;
  byId<HTMLSelectElement>("mic_warm_policy").value = cfg.capture.mic_warm_policy;
  byId<HTMLInputElement>("pre_roll_ms").value = String(cfg.capture.pre_roll_ms);
  byId<HTMLInputElement>("archive_ring_ms").value = String(cfg.capture.archive_ring_ms);
  byId<HTMLInputElement>("archive_upload_enabled").checked = cfg.capture.archive_upload_enabled;
  byId<HTMLSelectElement>("hotkey_mode").value = cfg.hotkey.mode;
  byId<HTMLInputElement>("hold_threshold_ms").value = String(cfg.hotkey.hold_threshold_ms);
  byId<HTMLInputElement>("double_tap_ms").value = String(cfg.hotkey.double_tap_ms);
  byId<HTMLInputElement>("hotkey_enabled").checked = cfg.hotkey.enabled;
  byId("hotkey_label").textContent = cfg.hotkey.label;
  byId<HTMLSelectElement>("inject_method").value = cfg.injection.method;
  byId<HTMLInputElement>("restore_clipboard").checked = cfg.injection.restore_clipboard;
  byId<HTMLInputElement>("restore_delay_ms").value = String(cfg.injection.restore_delay_ms);
  byId<HTMLInputElement>("unicode_char_delay_ms").value = String(cfg.injection.unicode_char_delay_ms);
  byId<HTMLInputElement>("log_transcripts").checked = cfg.logging.log_transcripts;
  byId<HTMLInputElement>("show_in_dock").checked = cfg.ui.show_in_dock;
  byId<HTMLInputElement>("launch_at_login").checked = cfg.ui.launch_at_login;
  byId<HTMLInputElement>("menu_bar_icon").checked = cfg.ui.menu_bar_icon;
  byId<HTMLInputElement>("hud_toast_on_target_change").checked = cfg.ui.hud_toast_on_target_change;
}

function collectConfig(): ClientConfig {
  if (!config) throw new Error("config not loaded");
  const num = (id: string): number => Number(byId<HTMLInputElement>(id).value);
  const text = (id: string): string => byId<HTMLInputElement>(id).value.trim();
  const select = (id: string): string => byId<HTMLSelectElement>(id).value;
  const checked = (id: string): boolean => byId<HTMLInputElement>(id).checked;
  return {
    version: 1,
    client_id: config.client_id,
    name: text("name") || config.name,
    zone: text("zone") || "mac",
    server: {
      ws_url: text("ws_url"),
      http_base: text("http_base"),
      client_token: byId<HTMLInputElement>("client_token").value,
      discover_mdns: config.server.discover_mdns,
      connect_timeout_ms: config.server.connect_timeout_ms,
    },
    ui: {
      show_in_dock: checked("show_in_dock"),
      launch_at_login: checked("launch_at_login"),
      menu_bar_icon: checked("menu_bar_icon"),
      hud_toast_on_target_change: checked("hud_toast_on_target_change"),
    },
    hotkey: {
      ...config.hotkey,
      enabled: checked("hotkey_enabled"),
      mode: select("hotkey_mode"),
      hold_threshold_ms: num("hold_threshold_ms"),
      double_tap_ms: num("double_tap_ms"),
    },
    capture: {
      device_id: config.capture.device_id,
      mic_warm_policy: select("mic_warm_policy"),
      pre_roll_ms: num("pre_roll_ms"),
      archive_ring_ms: num("archive_ring_ms"),
      archive_upload_enabled: checked("archive_upload_enabled"),
    },
    injection: {
      method: select("inject_method"),
      restore_clipboard: checked("restore_clipboard"),
      restore_delay_ms: num("restore_delay_ms"),
      unicode_char_delay_ms: num("unicode_char_delay_ms"),
    },
    language: {
      preferred: select("language") as Language,
      voice_commands_on_builtin_mic: checked("voice_commands"),
    },
    logging: {
      ...config.logging,
      log_transcripts: checked("log_transcripts"),
    },
  };
}

async function loadDevices(): Promise<void> {
  const devices = await invoke<CaptureDeviceInfo[]>("list_capture_devices");
  const select = byId<HTMLSelectElement>("device_id");
  select.innerHTML = "";
  const def = document.createElement("option");
  def.value = "";
  def.textContent = "Системное устройство по умолчанию";
  select.appendChild(def);
  for (const d of devices) {
    const opt = document.createElement("option");
    opt.value = d.id;
    opt.textContent = `${d.name}${d.is_default ? " (по умолчанию)" : ""} · ${d.sample_rate} Гц · ${d.channels} кан.`;
    select.appendChild(opt);
  }
  select.value = config?.capture.device_id ?? "";
}

function wireEvents(): void {
  document.querySelectorAll<HTMLButtonElement>(".tabs button").forEach((b) => {
    b.addEventListener("click", () => setTab(b.dataset.tab ?? "server"));
  });

  byId("toggle-token").addEventListener("click", () => {
    const input = byId<HTMLInputElement>("client_token");
    input.type = input.type === "password" ? "text" : "password";
  });

  byId("copy-client-id").addEventListener("click", async () => {
    const value = byId<HTMLInputElement>("client_id").value;
    try {
      await navigator.clipboard.writeText(value);
      showToast("client_id скопирован");
    } catch {
      showToast("Не удалось скопировать client_id");
    }
  });

  byId("refresh-devices").addEventListener("click", async () => {
    try {
      await loadDevices();
    } catch (e) {
      showToast(`Список устройств: ${String(e)}`);
    }
  });

  byId<HTMLSelectElement>("device_id").addEventListener("change", async () => {
    const id = byId<HTMLSelectElement>("device_id").value || null;
    if (!config) return;
    config.capture.device_id = id;
    try {
      const saved = await invoke<ClientConfig>("save_config", { cfg: collectConfig() });
      fillConfig(saved);
      showToast(id ? "Микрофон выбран" : "Микрофон по умолчанию");
    } catch (e) {
      showToast(`Сохранение: ${String(e)}`);
    }
  });

  byId("test-mic").addEventListener("click", async () => {
    try {
      const id = byId<HTMLSelectElement>("device_id").value || null;
      showToast("Проверка микрофона 3 с…", 3500);
      await invoke("test_microphone", { deviceId: id });
      showToast("Проверка микрофона завершена");
    } catch (e) {
      showToast(`Микрофон: ${String(e)}`);
    }
  });

  byId("voice_commands").addEventListener("change", async () => {
    const enabled = byId<HTMLInputElement>("voice_commands").checked;
    try {
      await invoke("set_voice_commands", { enabled });
      showToast(enabled ? "Голосовые команды включены" : "Голосовые команды выключены");
    } catch (e) {
      showToast(`Настройка: ${String(e)}`);
    }
  });

  byId("capture-hotkey").addEventListener("click", async () => {
    try {
      await invoke("begin_hotkey_capture");
      showToast("Нажмите новую клавишу хоткея…", 3000);
    } catch (e) {
      showToast(`Хоткей: ${String(e)}`);
    }
  });

  byId("check-server").addEventListener("click", async () => {
    const out = byId("server-check");
    out.textContent = "Проверка…";
    try {
      const res = await invoke<{ ok: boolean; version: string | null; ws_ok: boolean; message: string }>("check_server");
      out.textContent = res.ok ? `Сервер ${res.version ?? "?"} · WS: ${res.ws_ok ? "ok" : "нет"}` : res.message;
    } catch (e) {
      out.textContent = `Ошибка: ${String(e)}`;
    }
  });

  byId("select-self").addEventListener("click", async () => {
    try {
      await invoke("select_self");
      showToast("Цель: этот Mac");
    } catch (e) {
      showToast(String(e));
    }
  });

  byId("select-auto").addEventListener("click", async () => {
    try {
      await invoke("select_auto");
      showToast("Цель: авто по активности");
    } catch (e) {
      showToast(String(e));
    }
  });

  document.querySelectorAll<HTMLButtonElement>(".perm-request").forEach((b) => {
    b.addEventListener("click", async () => {
      const kind = b.dataset.perm;
      try {
        await invoke("request_permission", { kind });
        showToast("Запрос разрешения отправлен");
      } catch (e) {
        showToast(String(e));
      }
    });
  });
  document.querySelectorAll<HTMLButtonElement>(".perm-open").forEach((b) => {
    b.addEventListener("click", async () => {
      try {
        await invoke("open_permission_settings", { kind: b.dataset.perm });
      } catch (e) {
        showToast(String(e));
      }
    });
  });
  byId("refresh-perms").addEventListener("click", async () => {
    await refreshState();
  });

  byId("open-logs").addEventListener("click", async () => {
    try {
      await invoke("open_logs");
    } catch (e) {
      showToast(String(e));
    }
  });

  byId("save").addEventListener("click", async () => {
    try {
      const saved = await invoke<ClientConfig>("save_config", { cfg: collectConfig() });
      fillConfig(saved);
      showToast("Настройки сохранены");
    } catch (e) {
      showToast(`Сохранение: ${String(e)}`);
    }
  });
}

async function refreshState(): Promise<void> {
  try {
    const s = await invoke<ClientUiState>("get_ui_state");
    renderState(s);
  } catch (e) {
    showToast(`Состояние: ${String(e)}`);
  }
}

async function main(): Promise<void> {
  wireEvents();
  try {
    fillConfig(await invoke<ClientConfig>("get_config"));
  } catch (e) {
    showToast(`Конфиг: ${String(e)}`);
  }
  await refreshState();
  try {
    await loadDevices();
  } catch {
    /* devices may be unavailable until microphone permission */
  }

  await listen<ClientUiState>("client://state", (ev) => renderState(ev.payload));
  await listen<ClientConfig>("client://config", (ev) => fillConfig(ev.payload));
  await listen<number>("client://mic_level", (ev) => {
    const pct = Math.max(0, Math.min(100, Math.round(ev.payload * 100)));
    byId("mic-meter").style.width = `${pct}%`;
    byId("mic-hint").textContent = ev.payload > 0.015 ? "Звук есть" : "Тишина";
  });
  await listen<{ keycode: number; is_modifier: boolean; side: string | null; label: string }>(
    "client://hotkey_captured",
    (ev) => {
      byId("hotkey_label").textContent = ev.payload.label;
      showToast(`Хоткей: ${ev.payload.label}`);
    },
  );
  await listen<string>("client://toast", (ev) => showToast(ev.payload));

  window.setInterval(async () => {
    try {
      renderPermissions(await invoke<PermissionStatus>("get_permission_status"));
    } catch {
      /* ignore */
    }
  }, 3000);

  setTab("server");
}

void main();
