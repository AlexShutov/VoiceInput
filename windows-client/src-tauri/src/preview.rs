//! Port of the macOS preview/insertion state (WIN-02/Q-26) with per-prompt slots
//! (MAC-01/02): final diff changes only the differing tail; new prompt starts empty.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviewSlot {
    pub prompt_id: String,
    pub inserted: String,
    pub submitted: bool,
    pub sent_text: String,
    pub last_target: String,
    pub focus_pid: Option<u32>,
    pub updated_at_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviewUpdate {
    pub prompt_id: String,
    pub delete_chars: usize,
    pub insert_text: String,
    pub effective: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FinalPlan {
    pub preview_submitted: bool,
    pub delete_chars: usize,
    pub text: String,
    pub promote: Option<PreviewUpdate>,
}

#[derive(Debug, Default)]
pub struct PreviewState {
    active: Option<PreviewSlot>,
    held: Vec<PreviewSlot>,
}

fn trim_continuation(text: &str) -> &str {
    text.trim_start_matches(|c: char| {
        c.is_whitespace() || matches!(c, ',' | '.' | ';' | ':' | '!' | '?' | '—' | '–' | '-')
    })
}

fn normalized_words(text: &str) -> Vec<(String, usize, usize)> {
    let mut out = Vec::new();
    let mut start: Option<usize> = None;
    let mut norm = String::new();
    for (idx, ch) in text.char_indices() {
        if ch.is_alphanumeric() {
            if start.is_none() {
                start = Some(idx);
            }
            for lower in ch.to_lowercase() {
                norm.push(lower);
            }
        } else if let Some(s) = start.take() {
            out.push((std::mem::take(&mut norm), s, idx));
        }
    }
    if let Some(s) = start {
        out.push((norm, s, text.len()));
    }
    out
}

/// Byte boundary where the text already submitted with Enter ends.
pub fn sent_boundary_byte_index(sent: &str, target: &str) -> usize {
    if sent.is_empty() {
        return 0;
    }
    if target.starts_with(sent) {
        return sent.len();
    }
    if sent.starts_with(target) {
        return target.len();
    }
    let a = normalized_words(sent);
    let b = normalized_words(target);
    if a.is_empty() || b.is_empty() {
        return target.len();
    }
    let n = a.len();
    let m = b.len();
    let mut prev: Vec<u32> = (0..=m as u32).collect();
    let mut cur = vec![0u32; m + 1];
    for i in 1..=n {
        cur[0] = i as u32;
        for j in 1..=m {
            let sub = prev[j - 1] + u32::from(a[i - 1].0 != b[j - 1].0);
            let del = prev[j] + 1;
            let ins = cur[j - 1] + 1;
            cur[j] = sub.min(del).min(ins);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    let mut best_j = 0usize;
    let mut best_cost = u32::MAX;
    for (j, &cost) in prev.iter().enumerate() {
        if cost <= best_cost {
            best_cost = cost;
            best_j = j;
        }
    }
    if best_j == 0 {
        0
    } else if best_j >= m {
        target.len()
    } else {
        b[best_j - 1].2
    }
}

/// Minimal tail replacement (WIN-02/Q-26): count of Backspaces equals changed tail chars.
pub fn tail_delta(old: &str, target: &str) -> (usize, String) {
    let old_chars: Vec<char> = old.chars().collect();
    let target_chars: Vec<char> = target.chars().collect();
    let common = old_chars
        .iter()
        .zip(target_chars.iter())
        .take_while(|(a, b)| a == b)
        .count();
    let delete = old_chars.len().saturating_sub(common);
    (delete, target_chars[common..].iter().collect())
}

impl PreviewSlot {
    fn new(prompt_id: &str, focus_pid: Option<u32>, now_ms: u64) -> Self {
        Self {
            prompt_id: prompt_id.into(),
            inserted: String::new(),
            submitted: false,
            sent_text: String::new(),
            last_target: String::new(),
            focus_pid,
            updated_at_ms: now_ms,
        }
    }
    pub fn effective_preview_text(&self, target: &str) -> String {
        if !self.submitted {
            return target.to_string();
        }
        let boundary = sent_boundary_byte_index(&self.sent_text, target);
        trim_continuation(&target[boundary..]).to_string()
    }
}

impl PreviewState {
    fn slot_mut(&mut self, prompt_id: &str) -> Option<&mut PreviewSlot> {
        if let Some(s) = self.active.as_mut() {
            if s.prompt_id == prompt_id {
                return Some(s);
            }
        }
        self.held.iter_mut().find(|s| s.prompt_id == prompt_id)
    }

    /// WIN-01: in hold mode drafts are shown in HUD only; `commit_to_field=false`
    /// keeps preview updates out of the caret until key release.
    pub fn update_preview(
        &mut self,
        prompt_id: &str,
        target: &str,
        focus_pid: Option<u32>,
        now_ms: u64,
    ) -> Option<PreviewUpdate> {
        if self.active.is_none() {
            let mut slot = PreviewSlot::new(prompt_id, focus_pid, now_ms);
            slot.last_target = target.to_string();
            let (delete_chars, insert_text) = tail_delta("", target);
            self.active = Some(slot);
            return Some(PreviewUpdate {
                prompt_id: prompt_id.into(),
                delete_chars,
                insert_text,
                effective: target.to_string(),
            });
        }
        if self.active.as_ref().unwrap().prompt_id != prompt_id {
            if let Some(slot) = self.held.iter_mut().find(|s| s.prompt_id == prompt_id) {
                slot.last_target = target.to_string();
                slot.updated_at_ms = now_ms;
            } else {
                let mut slot = PreviewSlot::new(prompt_id, focus_pid, now_ms);
                slot.last_target = target.to_string();
                self.held.push(slot);
            }
            return None;
        }
        let slot = self.active.as_mut().unwrap();
        slot.focus_pid = focus_pid.or(slot.focus_pid);
        slot.last_target = target.to_string();
        slot.updated_at_ms = now_ms;
        let effective = slot.effective_preview_text(target);
        if slot.inserted == effective {
            return None;
        }
        let (delete_chars, insert_text) = tail_delta(&slot.inserted, &effective);
        Some(PreviewUpdate {
            prompt_id: prompt_id.into(),
            delete_chars,
            insert_text,
            effective,
        })
    }

    pub fn confirm_preview(&mut self, prompt_id: &str, effective: &str) {
        if let Some(slot) = self.slot_mut(prompt_id) {
            slot.inserted = effective.to_string();
        }
    }

    pub fn mark_submitted(&mut self) -> Option<String> {
        let slot = self.active.as_mut()?;
        if slot.inserted.is_empty() {
            return None;
        }
        slot.submitted = true;
        slot.sent_text = if slot.last_target.is_empty() {
            slot.inserted.clone()
        } else {
            slot.last_target.clone()
        };
        slot.inserted.clear();
        Some(slot.prompt_id.clone())
    }

    fn promote(&mut self) -> Option<PreviewUpdate> {
        if self.active.is_some() || self.held.is_empty() {
            return None;
        }
        let mut slot = self.held.remove(0);
        let target = slot.last_target.clone();
        let effective = slot.effective_preview_text(&target);
        let (delete_chars, insert_text) = tail_delta("", &effective);
        slot.inserted.clear();
        let prompt_id = slot.prompt_id.clone();
        self.active = Some(slot);
        Some(PreviewUpdate {
            prompt_id,
            delete_chars,
            insert_text,
            effective,
        })
    }

    pub fn take_for_final(&mut self, prompt_id: &str, text: &str) -> FinalPlan {
        let active_matches = self
            .active
            .as_ref()
            .map(|s| s.prompt_id == prompt_id)
            .unwrap_or(false);
        if active_matches {
            let slot = self.active.take().unwrap();
            let (preview_submitted, delete_chars, final_text) = if slot.submitted {
                let delete = slot.inserted.chars().count();
                let final_trimmed = text.trim();
                let boundary = sent_boundary_byte_index(&slot.sent_text, final_trimmed);
                let suffix = trim_continuation(&final_trimmed[boundary..]).to_string();
                (true, delete, suffix)
            } else {
                // Q-26: replace only the differing tail of the draft.
                let (delete, suffix) = tail_delta(&slot.inserted, text);
                (false, delete, suffix)
            };
            let promote = self.promote();
            return FinalPlan {
                preview_submitted,
                delete_chars,
                text: final_text,
                promote,
            };
        }
        if let Some(pos) = self.held.iter().position(|s| s.prompt_id == prompt_id) {
            self.held.remove(pos);
            return FinalPlan {
                preview_submitted: false,
                delete_chars: 0,
                text: text.to_string(),
                promote: None,
            };
        }
        FinalPlan {
            preview_submitted: false,
            delete_chars: 0,
            text: text.to_string(),
            promote: None,
        }
    }

    pub fn reset_terminal(&mut self, prompt_id: &str) -> Option<PreviewUpdate> {
        let active_matches = self
            .active
            .as_ref()
            .map(|s| s.prompt_id == prompt_id)
            .unwrap_or(false);
        if active_matches {
            self.active = None;
            return self.promote();
        }
        if let Some(pos) = self.held.iter().position(|s| s.prompt_id == prompt_id) {
            self.held.remove(pos);
        }
        None
    }

    pub fn reset_all(&mut self) {
        self.active = None;
        self.held.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apply(field: &mut String, upd: &PreviewUpdate) {
        let mut chars: Vec<char> = field.chars().collect();
        chars.truncate(chars.len().saturating_sub(upd.delete_chars));
        field.clear();
        field.extend(chars);
        field.push_str(&upd.insert_text);
    }

    #[test]
    fn win02_enter_mid_preview_keeps_continuation() {
        let mut s = PreviewState::default();
        let u = s.update_preview("p1", "Hello world", None, 1).unwrap();
        s.confirm_preview("p1", &u.effective);
        assert_eq!(s.mark_submitted().as_deref(), Some("p1"));
        assert_eq!(s.update_preview("p1", "Hello world again", None, 2).unwrap().insert_text, "again");
        let plan = s.take_for_final("p1", "Hello world again!");
        assert!(plan.preview_submitted);
        assert_eq!(plan.text, "again!");
    }

    #[test]
    fn q26_final_changes_only_changed_tail() {
        let mut s = PreviewState::default();
        let u = s.update_preview("p1", "Hello wrld", None, 1).unwrap();
        s.confirm_preview("p1", &u.effective);
        let plan = s.take_for_final("p1", "Hello world");
        assert!(!plan.preview_submitted);
        assert_eq!(plan.delete_chars, 3); // "rld"
        assert_eq!(plan.text, "orld");
        let mut field = "Hello wrld".to_string();
        apply(&mut field, &PreviewUpdate { prompt_id: "p1".into(), delete_chars: 3, insert_text: "orld".into(), effective: "Hello world".into() });
        assert_eq!(field, "Hello world");
    }

    #[test]
    fn mac01_per_prompt_hold_and_mac02_zero_backspace_reset() {
        let mut s = PreviewState::default();
        let mut field = "existing paragraph".to_string();
        let u = s.update_preview("A", "Alpha", None, 1).unwrap();
        assert_eq!(u.delete_chars, 0);
        apply(&mut field, &u);
        s.confirm_preview("A", &u.effective);
        assert!(s.update_preview("B", "Beta", None, 2).is_none());
        let plan = s.take_for_final("A", "Alpha.");
        assert_eq!(plan.delete_chars, 0);
        field.push_str(&plan.text);
        if let Some(p) = plan.promote { apply(&mut field, &p); s.confirm_preview("B", &p.effective); }
        let plan_b = s.take_for_final("B", "Beta.");
        field.push_str(&plan_b.text);
        assert_eq!(field, "existing paragraphAlpha.Beta.");
        s.reset_all();
        let u2 = s.update_preview("C", "Gamma", None, 3).unwrap();
        assert_eq!(u2.delete_chars, 0);
    }
}
