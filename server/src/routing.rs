use crate::config::RoutingConfig;
use voiceinput_protocol::ids::is_valid_uuid;
use voiceinput_protocol::msg::{
    PowerSource, SelectMode, SourceKind, TargetMode, TargetReason, TargetRef,
};

#[derive(Debug, Clone)]
pub struct RouteClient {
    pub id: String,
    pub name: String,
    pub os: String,
    pub zone: String,
    pub online: bool,
    pub last_active_ms: Option<u64>,
    pub activity_received_ms: Option<u64>,
    pub voice_commands_pref: Option<bool>,
    pub audio_capture: bool,
    pub last_seen_ms: u64,
}

#[derive(Debug, Clone)]
pub struct RoutePuck {
    pub id: String,
    pub zone: String,
    pub online: bool,
    pub muted: bool,
    pub power_source: PowerSource,
    pub voice_commands_pref: Option<bool>,
}

#[derive(Debug, Clone, Default)]
pub struct RoutingManager {
    pub mode: Option<TargetMode>,
    pub pinned_client_id: Option<String>,
    pub pinned_zone: Option<String>,
    pub pinned_reason: Option<TargetReason>,
    pub current_client_id: Option<String>,
    pub current_reason: Option<TargetReason>,
    pub debounce_until_ms: u64,
    pub last_switch_ms: u64,
    pub auto_enabled: bool,
}

#[derive(Debug, Clone)]
pub struct RouteOutcome {
    pub target: TargetRef,
    pub source: Option<(SourceKind, String)>,
    pub changed: bool,
    pub changed_reason: Option<String>,
    pub pinned_reset: bool,
}

#[derive(Debug, Clone)]
pub enum RecTrigger<'a> {
    Current,
    Button { puck_id: &'a str },
    Hotkey { client_id: &'a str },
}

#[derive(Debug, Clone)]
pub struct RecordingRoute {
    pub client_id: Option<String>,
    pub zone: Option<String>,
    pub target_reason: &'static str, // current | trigger
}

fn reason_wire(r: TargetReason) -> &'static str {
    match r {
        TargetReason::ManualSelf => "manual_self",
        TargetReason::ManualExplicit => "manual_explicit",
        TargetReason::ManualPuckReceiver => "manual_puck_receiver",
        TargetReason::ManualPuckZone => "manual_puck_zone",
        TargetReason::AutoActivity => "auto_activity",
        TargetReason::FallbackDefault => "fallback_default",
        TargetReason::TargetOffline => "target_offline",
        TargetReason::Unknown => "unknown",
    }
}

pub fn reason_to_wire(r: TargetReason) -> &'static str {
    reason_wire(r)
}

pub fn client_commands_enabled(c: &RouteClient, cfg: &crate::config::DictationConfig) -> bool {
    if !c.online || !c.audio_capture {
        return false;
    }
    c.voice_commands_pref
        .unwrap_or(cfg.listen_when_no_puck_commands_enabled)
}

pub fn puck_commands_enabled(p: &RoutePuck, _cfg: &crate::config::DictationConfig) -> bool {
    if !p.online || p.muted {
        return false;
    }
    match p.power_source {
        PowerSource::Usb => true,
        PowerSource::Battery => p.voice_commands_pref.unwrap_or(false),
    }
}

#[allow(clippy::too_many_arguments)]
impl RoutingManager {
    pub fn new(cfg: &RoutingConfig) -> Self {
        Self {
            mode: None,
            pinned_client_id: None,
            pinned_zone: None,
            pinned_reason: None,
            current_client_id: None,
            current_reason: None,
            debounce_until_ms: 0,
            last_switch_ms: 0,
            auto_enabled: cfg.auto_enabled_default,
        }
    }

    pub fn mode(&self) -> TargetMode {
        self.mode.unwrap_or(TargetMode::Auto)
    }

    pub fn is_pinned(&self) -> bool {
        self.mode() == TargetMode::Pinned
    }

    /// Select target mode (self/auto/explicit). Returns outcome after recompute.
    pub fn select(
        &mut self,
        mode: SelectMode,
        caller_client_id: &str,
        target_client_id: Option<&str>,
        cfg: &RoutingConfig,
        dict: &crate::config::DictationConfig,
        clients: &[RouteClient],
        pucks: &[RoutePuck],
        now_ms: u64,
    ) -> RouteOutcome {
        match mode {
            SelectMode::SelfTarget => {
                self.mode = Some(TargetMode::Pinned);
                self.pinned_client_id = Some(caller_client_id.to_string());
                self.pinned_zone = None;
                self.pinned_reason = Some(TargetReason::ManualSelf);
            }
            SelectMode::Explicit => {
                self.mode = Some(TargetMode::Pinned);
                self.pinned_client_id = target_client_id.map(|s| s.to_string());
                self.pinned_zone = clients
                    .iter()
                    .find(|c| Some(c.id.as_str()) == target_client_id)
                    .map(|c| c.zone.clone());
                self.pinned_reason = Some(TargetReason::ManualExplicit);
            }
            SelectMode::Auto => {
                self.mode = Some(TargetMode::Auto);
                self.pinned_client_id = None;
                self.pinned_zone = None;
                self.pinned_reason = None;
                self.debounce_until_ms = now_ms + cfg.debounce_ms;
            }
        }
        let mut out = self.recompute(cfg, dict, clients, pucks, now_ms);
        out.changed_reason = Some("manual_target".into());
        out.changed = true;
        out
    }

    /// Puck changed zone: pin to client of that zone (online preferred). If no client known yet, pin zone.
    pub fn on_puck_zone(
        &mut self,
        puck_id: &str,
        zone: &str,
        cfg: &RoutingConfig,
        dict: &crate::config::DictationConfig,
        clients: &[RouteClient],
        pucks: &[RoutePuck],
        now_ms: u64,
    ) -> RouteOutcome {
        let _ = puck_id;
        let in_zone: Vec<&RouteClient> = clients.iter().filter(|c| c.zone == zone).collect();
        let chosen = in_zone
            .iter()
            .filter(|c| c.online && c.activity_received_ms.is_some())
            .max_by(|a, b| a.last_active_ms.unwrap_or(0).cmp(&b.last_active_ms.unwrap_or(0)).then_with(|| a.last_seen_ms.cmp(&b.last_seen_ms)).then_with(|| b.id.cmp(&a.id)))
            .or_else(|| {
                in_zone
                    .iter()
                    .filter(|c| c.online)
                    .max_by(|a, b| a.activity_received_ms.unwrap_or(0).cmp(&b.activity_received_ms.unwrap_or(0)).then_with(|| a.last_seen_ms.cmp(&b.last_seen_ms)).then_with(|| b.id.cmp(&a.id)))
            });
        self.mode = Some(TargetMode::Pinned);
        self.pinned_client_id = chosen.map(|c| c.id.clone());
        self.pinned_zone = Some(zone.to_string());
        self.pinned_reason = Some(TargetReason::ManualPuckZone);
        let mut out = self.recompute(cfg, dict, clients, pucks, now_ms);
        out.changed = true;
        out.changed_reason = Some("manual_puck_zone".into());
        out
    }

    /// Client hello: adopt pinned zone if it was pinned without client.
    pub fn on_client_hello(
        &mut self,
        client_id: &str,
        zone: &str,
        cfg: &RoutingConfig,
        dict: &crate::config::DictationConfig,
        clients: &[RouteClient],
        pucks: &[RoutePuck],
        now_ms: u64,
    ) -> RouteOutcome {
        if self.is_pinned()
            && self.pinned_client_id.is_none()
            && self.pinned_zone.as_deref() == Some(zone)
        {
            self.pinned_client_id = Some(client_id.to_string());
            return self.recompute(cfg, dict, clients, pucks, now_ms);
        }
        self.recompute(cfg, dict, clients, pucks, now_ms)
    }

    /// Client offline: pinned target auto-resets on offline of pinned client.
    pub fn on_client_offline(
        &mut self,
        client_id: &str,
        cfg: &RoutingConfig,
        dict: &crate::config::DictationConfig,
        clients: &[RouteClient],
        pucks: &[RoutePuck],
        now_ms: u64,
    ) -> RouteOutcome {
        let mut pinned_reset = false;
        if self.is_pinned() && self.pinned_client_id.as_deref() == Some(client_id) {
            self.mode = Some(TargetMode::Auto);
            self.pinned_client_id = None;
            self.pinned_zone = None;
            self.pinned_reason = None;
            self.debounce_until_ms = now_ms + cfg.debounce_ms;
            pinned_reset = true;
        }
        let mut out = self.recompute(cfg, dict, clients, pucks, now_ms);
        out.pinned_reset = pinned_reset;
        if pinned_reset {
            out.changed_reason = Some("target_offline".into());
            out.changed = true;
        } else if out.changed && out.changed_reason.is_none() {
            out.changed_reason = Some("target_changed".into());
        }
        out
    }

    /// Recompute current target (auto rule with hysteresis; pinned rule).
    pub fn recompute(
        &mut self,
        cfg: &RoutingConfig,
        dict: &crate::config::DictationConfig,
        clients: &[RouteClient],
        pucks: &[RoutePuck],
        now_ms: u64,
    ) -> RouteOutcome {
        let prev_target = self.build_target(cfg, dict, clients, pucks);
        let prev_id = self.current_client_id.clone();
        let prev_mode = self.mode();
        let prev_reason = self.current_reason;
        let prev_source = prev_target.source_kind.zip(prev_target.source_id.clone());

        let mut changed_reason: Option<String> = None;
        let mut pinned_reset = false;

        match self.mode() {
            TargetMode::Pinned => {
                if self.pinned_client_id.is_some() {
                    let pid = self.pinned_client_id.clone().unwrap();
                    let online = clients
                        .iter()
                        .find(|c| c.id == pid)
                        .map(|c| c.online)
                        .unwrap_or(false);
                    if online {
                        self.current_client_id = Some(pid);
                        self.current_reason = self.pinned_reason.or(Some(TargetReason::ManualSelf));
                    } else {
                        // auto-reset on offline of pinned client
                        self.mode = Some(TargetMode::Auto);
                        self.pinned_client_id = None;
                        self.pinned_zone = None;
                        self.pinned_reason = None;
                        pinned_reset = true;
                        changed_reason = Some("target_offline".into());
                        self.auto_pick(cfg, clients, now_ms, &mut changed_reason);
                    }
                } else if let Some(zone) = self.pinned_zone.clone() {
                    // pinned by zone: choose best client in zone
                    let in_zone: Vec<&RouteClient> =
                        clients.iter().filter(|c| c.zone == zone).collect();
                    let chosen = in_zone
                        .iter()
                        .filter(|c| c.online && is_fresh(c, cfg, now_ms))
                        .max_by(|a, b| a.last_active_ms.unwrap_or(0).cmp(&b.last_active_ms.unwrap_or(0)).then_with(|| a.last_seen_ms.cmp(&b.last_seen_ms)).then_with(|| b.id.cmp(&a.id)))
                        .or_else(|| {
                            in_zone
                                .iter()
                                .filter(|c| c.online)
                                .max_by(|a, b| a.activity_received_ms.unwrap_or(0).cmp(&b.activity_received_ms.unwrap_or(0)).then_with(|| a.last_seen_ms.cmp(&b.last_seen_ms)).then_with(|| b.id.cmp(&a.id)))
                        })
                        .or_else(|| {
                            in_zone
                                .iter()
                                .max_by(|a, b| a.activity_received_ms.unwrap_or(0).cmp(&b.activity_received_ms.unwrap_or(0)).then_with(|| a.last_seen_ms.cmp(&b.last_seen_ms)).then_with(|| b.id.cmp(&a.id)))
                        });
                    self.current_client_id = chosen.map(|c| c.id.clone());
                    self.current_reason = Some(TargetReason::ManualPuckZone);
                } else {
                    self.current_client_id = None;
                    self.current_reason = Some(TargetReason::ManualPuckZone);
                }
            }
            TargetMode::Auto => {
                self.auto_pick(cfg, clients, now_ms, &mut changed_reason);
            }
        }

        let _ = prev_reason;
        let target = self.build_target(cfg, dict, clients, pucks);
        let source = target.source_kind.zip(target.source_id.clone());
        let changed = target != prev_target
            || prev_id != self.current_client_id
            || prev_mode != self.mode()
            || prev_source != source;
        if changed && changed_reason.is_none() {
            changed_reason = self.current_reason.map(|r| reason_wire(r).to_string());
        }
        RouteOutcome {
            target,
            source,
            changed,
            changed_reason,
            pinned_reset,
        }
    }

    fn auto_pick(
        &mut self,
        cfg: &RoutingConfig,
        clients: &[RouteClient],
        now_ms: u64,
        changed_reason: &mut Option<String>,
    ) {
        let prev_id = self.current_client_id.clone();
        let prev_reason = self.current_reason;
        let current = self
            .current_client_id
            .as_ref()
            .and_then(|id| clients.iter().find(|c| &c.id == id && c.online));
        if let Some(cur) = current {
            // current is online; switch only to a fresh candidate with hysteresis + debounce
            let cur_id = cur.id.clone();
            let mut fresh: Vec<&RouteClient> = clients
                .iter()
                .filter(|c| c.online && is_fresh(c, cfg, now_ms) && c.id != cur_id)
                .collect();
            fresh.sort_by(|a, b| {
                b.last_active_ms
                    .unwrap_or(0)
                    .cmp(&a.last_active_ms.unwrap_or(0))
                    .then_with(|| a.id.cmp(&b.id))
            });
            let cur_last_active = cur.last_active_ms;
            let cur_is_fresh = is_fresh(cur, cfg, now_ms);
            let cur_idle_now = if cur_is_fresh {
                now_ms.saturating_sub(cur_last_active.unwrap_or(0))
            } else {
                u64::MAX / 4
            };
            let mut switched = false;
            if let Some(best) = fresh.first() {
                let b_active = best.last_active_ms.unwrap_or(0);
                let idle_ok = !cur_is_fresh || cur_idle_now >= cfg.current_idle_before_switch_ms;
                let diff_ok = match cur_last_active {
                    Some(ca) => b_active >= ca && b_active - ca >= cfg.switch_hysteresis_ms,
                    None => true,
                };
                let debounce_ok = now_ms >= self.debounce_until_ms;
                if idle_ok && diff_ok && debounce_ok {
                    self.current_client_id = Some(best.id.clone());
                    self.current_reason = Some(TargetReason::AutoActivity);
                    self.last_switch_ms = now_ms;
                    self.debounce_until_ms = now_ms + cfg.debounce_ms;
                    switched = true;
                    *changed_reason = Some("auto_activity".into());
                }
            }
            if !switched {
                // reason normalization: fresh current => auto_activity; stale current keeps previous fallback if any
                if cur_is_fresh {
                    self.current_reason = Some(TargetReason::AutoActivity);
                } else if prev_reason == Some(TargetReason::FallbackDefault) {
                    self.current_reason = Some(TargetReason::FallbackDefault);
                } else {
                    self.current_reason = Some(TargetReason::AutoActivity);
                }
                let _ = prev_id;
            }
            return;
        }
        // current missing or offline: choose by auto_activity > fallback_default (zone) > any online
        let mut fresh: Vec<&RouteClient> = clients
            .iter()
            .filter(|c| c.online && is_fresh(c, cfg, now_ms))
            .collect();
        fresh.sort_by(|a, b| {
            b.last_active_ms
                .unwrap_or(0)
                .cmp(&a.last_active_ms.unwrap_or(0))
                .then_with(|| a.id.cmp(&b.id))
        });
        let (chosen, reason) = if let Some(c) = fresh.first() {
            (Some(*c), TargetReason::AutoActivity)
        } else {
            let zone_default: Vec<&RouteClient> = clients
                .iter()
                .filter(|c| c.online && c.zone == cfg.default_zone)
                .collect();
            if let Some(c) = zone_default
                .iter()
                .max_by(|a, b| a.activity_received_ms.unwrap_or(0).cmp(&b.activity_received_ms.unwrap_or(0)).then_with(|| a.last_seen_ms.cmp(&b.last_seen_ms)).then_with(|| b.id.cmp(&a.id)))
            {
                (Some(*c), TargetReason::FallbackDefault)
            } else {
                let any: Vec<&RouteClient> = clients.iter().filter(|c| c.online).collect();
                if let Some(c) = any.iter().max_by(|a, b| {
                    a.zone
                        .eq(&cfg.default_zone)
                        .cmp(&b.zone.eq(&cfg.default_zone))
                        .then_with(|| a.id.cmp(&b.id))
                }) {
                    (Some(*c), TargetReason::FallbackDefault)
                } else {
                    (None, TargetReason::FallbackDefault)
                }
            }
        };
        let new_id = chosen.map(|c| c.id.clone());
        self.current_client_id = new_id;
        self.current_reason = Some(reason);
        if *changed_reason != Some("target_offline".into()) {
            let _ = prev_id;
            if reason == TargetReason::AutoActivity {
                *changed_reason = Some("auto_activity".into());
            } else {
                *changed_reason = Some("fallback_default".into());
            }
        }
        self.debounce_until_ms = now_ms + cfg.debounce_ms;
    }

    fn build_target(
        &self,
        cfg: &RoutingConfig,
        dict: &crate::config::DictationConfig,
        clients: &[RouteClient],
        pucks: &[RoutePuck],
    ) -> TargetRef {
        let mode = self.mode();
        let client = self
            .current_client_id
            .as_ref()
            .and_then(|id| clients.iter().find(|c| &c.id == id));
        let online = client.map(|c| c.online).unwrap_or(false);
        let zone = client
            .map(|c| c.zone.clone())
            .or_else(|| self.pinned_zone.clone());
        let reason = self.current_reason.or(match mode {
            TargetMode::Pinned => Some(TargetReason::ManualSelf),
            TargetMode::Auto => Some(TargetReason::FallbackDefault),
        });
        let (source_kind, source_id) = if online {
            resolve_source(client, clients, pucks, cfg, dict)
                .map(|(k, id)| (Some(k), Some(id)))
                .unwrap_or((None, None))
        } else {
            (None, None)
        };
        TargetRef {
            mode: Some(mode),
            client_id: self.current_client_id.clone(),
            name: client.map(|c| c.name.clone()),
            zone,
            source_kind,
            source_id,
            reason,
        }
    }

    /// Target for recording start: does not mutate routing (one-shot trigger).
    pub fn recording_route(
        &self,
        trigger: RecTrigger<'_>,
        clients: &[RouteClient],
        pucks: &[RoutePuck],
    ) -> RecordingRoute {
        match trigger {
            RecTrigger::Current => RecordingRoute {
                client_id: self.current_client_id.clone(),
                zone: self
                    .current_client_id
                    .as_ref()
                    .and_then(|id| clients.iter().find(|c| &c.id == id))
                    .map(|c| c.zone.clone())
                    .or_else(|| self.pinned_zone.clone()),
                target_reason: "current",
            },
            RecTrigger::Button { puck_id } => {
                let zone = pucks
                    .iter()
                    .find(|p| p.id == puck_id)
                    .map(|p| p.zone.clone());
                let chosen = pick_client_in_zone(clients, zone.as_deref());
                RecordingRoute {
                    client_id: chosen.map(|c| c.id.clone()),
                    zone: zone.or_else(|| chosen.map(|c| c.zone.clone())),
                    target_reason: "trigger",
                }
            }
            RecTrigger::Hotkey { client_id } => {
                let c = clients.iter().find(|c| c.id == client_id);
                RecordingRoute {
                    client_id: Some(client_id.to_string()),
                    zone: c.map(|c| c.zone.clone()),
                    target_reason: "trigger",
                }
            }
        }
    }
}

pub fn pick_client_in_zone<'a>(
    clients: &'a [RouteClient],
    zone: Option<&str>,
) -> Option<&'a RouteClient> {
    let zone = zone?;
    let in_zone: Vec<&RouteClient> = clients.iter().filter(|c| c.zone == zone).collect();
    in_zone
        .iter()
        .filter(|c| c.online && is_fresh_generic(c))
        .max_by(|a, b| a.last_active_ms.unwrap_or(0).cmp(&b.last_active_ms.unwrap_or(0)).then_with(|| a.last_seen_ms.cmp(&b.last_seen_ms)).then_with(|| b.id.cmp(&a.id)))
        .or_else(|| {
            in_zone
                .iter()
                .filter(|c| c.online)
                .max_by(|a, b| a.activity_received_ms.unwrap_or(0).cmp(&b.activity_received_ms.unwrap_or(0)).then_with(|| a.last_seen_ms.cmp(&b.last_seen_ms)).then_with(|| b.id.cmp(&a.id)))
        })
        .or_else(|| {
            in_zone
                .iter()
                .max_by(|a, b| a.activity_received_ms.unwrap_or(0).cmp(&b.activity_received_ms.unwrap_or(0)).then_with(|| a.last_seen_ms.cmp(&b.last_seen_ms)).then_with(|| b.id.cmp(&a.id)))
        })
        .copied()
}

fn is_fresh_generic(c: &RouteClient) -> bool {
    c.activity_received_ms.is_some()
}

fn is_fresh(c: &RouteClient, cfg: &RoutingConfig, now_ms: u64) -> bool {
    match c.activity_received_ms {
        Some(t) => {
            now_ms.saturating_sub(t) <= cfg.activity_heartbeat_timeout_ms
                && c.last_active_ms.is_some()
        }
        None => false,
    }
}

pub fn resolve_source(
    client: Option<&RouteClient>,
    _clients: &[RouteClient],
    pucks: &[RoutePuck],
    cfg: &RoutingConfig,
    dict: &crate::config::DictationConfig,
) -> Option<(SourceKind, String)> {
    let client = client?;
    if !client.online {
        return None;
    }
    let zone = client.zone.as_str();
    if cfg.prefer_puck_for_matching_zone {
        let mut z: Vec<&RoutePuck> = pucks
            .iter()
            .filter(|p| p.zone == zone && puck_commands_enabled(p, dict))
            .collect();
        z.sort_by(|a, b| a.id.cmp(&b.id));
        // prefer USB puck if several (deterministic)
        z.sort_by_key(|p| match p.power_source {
            PowerSource::Usb => 0,
            PowerSource::Battery => 1,
        });
        if let Some(p) = z.first() {
            return Some((SourceKind::Puck, p.id.clone()));
        }
    }
    if client_commands_enabled(client, dict) {
        let kind = if client.os == "windows" {
            SourceKind::WinMic
        } else {
            SourceKind::MacMic
        };
        return Some((kind, client.id.clone()));
    }
    None
}

/// Helper for validating explicit target client id strings.
pub fn valid_client_id(s: &str) -> bool {
    is_valid_uuid(s)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::DictationConfig;

    fn cfg() -> RoutingConfig {
        RoutingConfig {
            default_zone: "mac".into(),
            auto_enabled_default: true,
            activity_heartbeat_timeout_ms: 5000,
            switch_hysteresis_ms: 800,
            current_idle_before_switch_ms: 2000,
            debounce_ms: 500,
            activity_fresh_ms: 5000,
            ..Default::default()
        }
    }

    fn client(id: &str, zone: &str, online: bool) -> RouteClient {
        RouteClient {
            id: id.into(),
            name: format!("Client {id}"),
            os: "macos".into(),
            zone: zone.into(),
            online,
            last_active_ms: None,
            activity_received_ms: None,
            voice_commands_pref: Some(true),
            audio_capture: true,
            last_seen_ms: 0,
        }
    }

    fn puck(id: &str, zone: &str, online: bool) -> RoutePuck {
        RoutePuck {
            id: id.into(),
            zone: zone.into(),
            online,
            muted: false,
            power_source: PowerSource::Usb,
            voice_commands_pref: Some(true),
        }
    }

    #[test]
    fn auto_picks_fresh_then_hysteresis_and_debounce() {
        let rc = cfg();
        let dc = DictationConfig::default();
        let mut m = RoutingManager::new(&rc);
        let mut cs = vec![client("a", "mac", true), client("b", "mac", true)];
        let ps: Vec<RoutePuck> = vec![];
        let now = 100_000;
        cs[0].last_active_ms = Some(now - 300);
        cs[0].activity_received_ms = Some(now);
        cs[1].last_active_ms = Some(now - 5000);
        cs[1].activity_received_ms = Some(now - 4500); // stale but online
        let o = m.recompute(&rc, &dc, &cs, &ps, now);
        assert_eq!(o.target.client_id.as_deref(), Some("a"));
        assert_eq!(o.target.reason, Some(TargetReason::AutoActivity));

        // b becomes active more recent; a still idle only 500ms (<2000) => no switch
        cs[1].last_active_ms = Some(now + 200);
        cs[1].activity_received_ms = Some(now + 300);
        let o2 = m.recompute(&rc, &dc, &cs, &ps, now + 300);
        assert_eq!(o2.target.client_id.as_deref(), Some("a"));

        // later a idle enough (>2000) and b more active by >=800, debounce elapsed => switch
        cs[0].last_active_ms = Some(now + 300);
        cs[1].last_active_ms = Some(now + 3000);
        cs[1].activity_received_ms = Some(now + 3000);
        let o3 = m.recompute(&rc, &dc, &cs, &ps, now + 3000);
        assert_eq!(o3.target.client_id.as_deref(), Some("b"));
        assert_eq!(o3.changed_reason.as_deref(), Some("auto_activity"));

        // immediately c more active but debounce (500ms) prevents switch
        cs.push(client("c", "mac", true));
        cs[2].last_active_ms = Some(now + 3100);
        cs[2].activity_received_ms = Some(now + 3100);
        let o4 = m.recompute(&rc, &dc, &cs, &ps, now + 3200);
        assert_eq!(o4.target.client_id.as_deref(), Some("b"));
        // b idle > 2000ms, c more active by >= 800ms, debounce elapsed => switch
        cs[1].last_active_ms = Some(now + 3000);
        cs[2].last_active_ms = Some(now + 4500);
        cs[2].activity_received_ms = Some(now + 4500);
        let o5 = m.recompute(&rc, &dc, &cs, &ps, now + 5300);
        assert_eq!(o5.target.client_id.as_deref(), Some("c"));
    }

    #[test]
    fn fallback_default_zone_when_no_fresh() {
        let rc = cfg();
        let dc = DictationConfig::default();
        let mut m = RoutingManager::new(&rc);
        let cs = vec![client("win1", "win", true), client("mac1", "mac", true)];
        let ps = vec![];
        let o = m.recompute(&rc, &dc, &cs, &ps, 1000);
        assert_eq!(o.target.client_id.as_deref(), Some("mac1"));
        assert_eq!(o.target.reason, Some(TargetReason::FallbackDefault));
    }

    #[test]
    fn pinned_modes_and_reset_on_offline() {
        let rc = cfg();
        let dc = DictationConfig::default();
        let mut m = RoutingManager::new(&rc);
        let cs = vec![client("a", "mac", true), client("b", "win", true)];
        let ps = vec![];
        let o = m.select(SelectMode::SelfTarget, "a", None, &rc, &dc, &cs, &ps, 1000);
        assert_eq!(o.target.mode, Some(TargetMode::Pinned));
        assert_eq!(o.target.client_id.as_deref(), Some("a"));
        assert_eq!(o.target.reason, Some(TargetReason::ManualSelf));

        let o2 = m.select(
            SelectMode::Explicit,
            "a",
            Some("b"),
            &rc,
            &dc,
            &cs,
            &ps,
            2000,
        );
        assert_eq!(o2.target.client_id.as_deref(), Some("b"));
        assert_eq!(o2.changed_reason.as_deref(), Some("manual_target"));

        let o3 = m.select(SelectMode::Auto, "a", None, &rc, &dc, &cs, &ps, 3000);
        assert_eq!(o3.target.mode, Some(TargetMode::Auto));
        assert!(o3.target.client_id.is_some());

        // pin to a, then a goes offline -> auto reset
        m.select(SelectMode::SelfTarget, "a", None, &rc, &dc, &cs, &ps, 4000);
        let mut cs2 = cs.clone();
        cs2[0].online = false;
        let o4 = m.on_client_offline("a", &rc, &dc, &cs2, &ps, 5000);
        assert_eq!(o4.target.mode, Some(TargetMode::Auto));
        assert_eq!(o4.target.client_id.as_deref(), Some("b"));
        assert_eq!(o4.changed_reason.as_deref(), Some("target_offline"));
        assert!(o4.pinned_reset);
    }

    #[test]
    fn one_shot_button_hotkey_does_not_change_mode_or_target() {
        let rc = cfg();
        let dc = DictationConfig::default();
        let mut m = RoutingManager::new(&rc);
        let cs = vec![client("a", "mac", true), client("b", "win", true)];
        let ps = vec![puck("p1", "win", true), puck("p2", "mac", true)];
        m.select(SelectMode::SelfTarget, "a", None, &rc, &dc, &cs, &ps, 100);
        let target_before = m.recompute(&rc, &dc, &cs, &ps, 200).target;
        let r = m.recording_route(RecTrigger::Button { puck_id: "p1" }, &cs, &ps);
        assert_eq!(r.client_id.as_deref(), Some("b"));
        assert_eq!(r.zone.as_deref(), Some("win"));
        assert_eq!(r.target_reason, "trigger");
        let h = m.recording_route(RecTrigger::Hotkey { client_id: "b" }, &cs, &ps);
        assert_eq!(h.client_id.as_deref(), Some("b"));
        let cur = m.recording_route(RecTrigger::Current, &cs, &ps);
        assert_eq!(cur.client_id.as_deref(), Some("a"));
        assert_eq!(cur.target_reason, "current");
        let target_after = m.recompute(&rc, &dc, &cs, &ps, 300).target;
        assert_eq!(target_before.client_id, target_after.client_id);
        assert_eq!(m.mode(), TargetMode::Pinned);
    }

    #[test]
    fn puck_zone_and_source_priority() {
        let rc = cfg();
        let dc = DictationConfig::default();
        let mut m = RoutingManager::new(&rc);
        let mut cs = vec![client("a", "mac", true)];
        cs[0].last_active_ms = Some(900);
        cs[0].activity_received_ms = Some(1000);
        let ps = vec![puck("p1", "mac", true)];
        let o = m.recompute(&rc, &dc, &cs, &ps, 1000);
        assert_eq!(o.target.source_kind, Some(SourceKind::Puck));
        assert_eq!(o.target.source_id.as_deref(), Some("p1"));
        // muted puck -> client mic
        let mut ps2 = ps.clone();
        ps2[0].muted = true;
        let o2 = m.recompute(&rc, &dc, &cs, &ps2, 1100);
        assert_eq!(o2.target.source_kind, Some(SourceKind::MacMic));
        assert_eq!(o2.target.source_id.as_deref(), Some("a"));
        // puck zone set pins to win client
        let mut cs2 = vec![client("a", "mac", true), client("b", "win", true)];
        cs2[0].activity_received_ms = Some(1200);
        cs2[1].activity_received_ms = Some(1200);
        let o3 = m.on_puck_zone("p1", "win", &rc, &dc, &cs2, &ps, 1300);
        assert_eq!(o3.target.mode, Some(TargetMode::Pinned));
        assert_eq!(o3.target.client_id.as_deref(), Some("b"));
        assert_eq!(o3.target.reason, Some(TargetReason::ManualPuckZone));
    }
}
