#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimedWord {
    pub text: String,
    pub start_sample: u64,
    pub end_sample: u64,
}

impl TimedWord {
    pub fn duration_ms(&self) -> u64 {
        self.end_sample.saturating_sub(self.start_sample) * 1000 / 16_000
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhraseKind {
    Start,
    Stop,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhraseMatch {
    pub kind: PhraseKind,
    pub phrase_index: usize,
    pub start_sample: u64,
    pub end_sample: u64,
    pub normalized_words: Vec<String>,
    pub auto_enter: bool,
}

/// Normalize a word: lowercase, ё→е, strip punctuation/symbols, keep alphanumeric.
pub fn normalize_word(w: &str) -> String {
    let mut out = String::new();
    for ch in w.chars() {
        let lc = ch.to_lowercase().next().unwrap_or(ch);
        let lc = match lc {
            'ё' => 'е',
            other => other,
        };
        if lc.is_alphanumeric() {
            out.push(lc);
        }
    }
    out
}

pub fn tokenize_phrase(phrase: &str) -> Vec<String> {
    phrase
        .split_whitespace()
        .map(normalize_word)
        .filter(|s| !s.is_empty())
        .collect()
}

pub fn levenshtein(a: &[char], b: &[char], max: usize) -> usize {
    let n = a.len();
    let m = b.len();
    if n.abs_diff(m) > max {
        return max + 1;
    }
    let mut prev: Vec<usize> = (0..=m).collect();
    let mut cur = vec![0usize; m + 1];
    for i in 1..=n {
        cur[0] = i;
        let mut row_min = cur[0];
        for j in 1..=m {
            let cost = if a[i - 1] == b[j - 1] { 0 } else { 1 };
            cur[j] = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + cost);
            row_min = row_min.min(cur[j]);
        }
        if row_min > max {
            return max + 1;
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[m]
}

pub fn token_matches(
    phrase_token: &str,
    text_token: &str,
    is_first: bool,
    fuzzy_max: usize,
) -> bool {
    if phrase_token == text_token {
        return true;
    }
    if is_first || fuzzy_max == 0 {
        return false;
    }
    let a: Vec<char> = phrase_token.chars().collect();
    let b: Vec<char> = text_token.chars().collect();
    if a.len().min(b.len()) < 4 {
        return false;
    }
    // quick length guard for bounded levenshtein
    if a.len().abs_diff(b.len()) > fuzzy_max {
        return false;
    }
    levenshtein(&a, &b, fuzzy_max) <= fuzzy_max
}

/// Commands detector with partial confirmation (2 consecutive partial updates or commit).
#[derive(Debug, Clone)]
pub struct CommandsMatcher {
    start_phrases: Vec<Vec<String>>,
    stop_phrases: Vec<Vec<String>>,
    stop_auto_enter: Vec<bool>,
    fuzzy_max: usize,
    window_tokens: usize,
    candidate: Option<Candidate>,
}

#[derive(Debug, Clone)]
struct Candidate {
    kind: PhraseKind,
    phrase_index: usize,
    end_sample: u64,
}

impl CommandsMatcher {
    pub fn new(
        start_phrases: &[String],
        stop_phrases: &[String],
        auto_enter_phrases: &[String],
        fuzzy_max: usize,
        window_tokens: usize,
    ) -> Self {
        let mut stop_tokens = Vec::new();
        let mut stop_auto = Vec::new();
        for p in stop_phrases {
            let toks = tokenize_phrase(p);
            if !toks.is_empty() {
                stop_tokens.push(toks);
                stop_auto.push(false);
            }
        }
        for p in auto_enter_phrases {
            let toks = tokenize_phrase(p);
            if !toks.is_empty() {
                stop_tokens.push(toks);
                stop_auto.push(true);
            }
        }
        Self {
            start_phrases: start_phrases
                .iter()
                .map(|p| tokenize_phrase(p))
                .filter(|p| !p.is_empty())
                .collect(),
            stop_phrases: stop_tokens,
            stop_auto_enter: stop_auto,
            fuzzy_max,
            window_tokens: window_tokens.max(2),
            candidate: None,
        }
    }

    pub fn reset(&mut self) {
        self.candidate = None;
    }

    pub fn from_dictation(cfg: &crate::config::DictationConfig) -> Self {
        Self::new(
            &cfg.commands,
            &cfg.stop_commands,
            &cfg.auto_enter_commands,
            cfg.command_fuzzy_max_distance,
            cfg.command_match_window_tokens,
        )
    }

    /// Detect phrase of `kind` in recent words. `is_commit=true` confirms immediately,
    /// partial updates require the same match (same kind, end sample within 1s) twice in a row.
    pub fn detect(
        &mut self,
        kind: PhraseKind,
        words: &[TimedWord],
        is_commit: bool,
    ) -> Option<PhraseMatch> {
        let _ = self.window_tokens;
        let phrases = match kind {
            PhraseKind::Start => &self.start_phrases,
            PhraseKind::Stop => &self.stop_phrases,
        };
        let max_phrase_len = phrases.iter().map(|p| p.len()).max().unwrap_or(0);
        let norm: Vec<(&TimedWord, String)> = words
            .iter()
            .filter_map(|w| {
                let n = normalize_word(&w.text);
                if n.is_empty() { None } else { Some((w, n)) }
            })
            .collect();
        let find_in_slice = |window_start: usize| -> Option<PhraseMatch> {
            let mut best: Option<PhraseMatch> = None;
            for i in window_start..norm.len() {
                for (pi, phrase) in phrases.iter().enumerate() {
                    let l = phrase.len();
                    if i + l > norm.len() {
                        continue;
                    }
                    let mut ok = true;
                    let mut start_sample = norm[i].0.start_sample;
                    let mut end_sample = norm[i + l - 1].0.end_sample;
                    for k in 0..l {
                        let phrase_tok = &phrase[k];
                        let (word, text_tok) = &norm[i + k];
                        // ENG-13: the first token must match exactly; later tokens may
                        // use bounded fuzzy matching.
                        if token_matches(phrase_tok, text_tok, k == 0, self.fuzzy_max) {
                            continue;
                        }
                        let plen = phrase_tok.chars().count();
                        let tlen = text_tok.chars().count();
                        let dur = word.end_sample.saturating_sub(word.start_sample);
                        // ENG-13: tolerate glued boundary words only when the remainder is
                        // a known separate command/glue word (e.g. "and"/"enter"), never a
                        // longer ordinary word like "prompting" or "prompts".
                        let glue_ok = ["and", "enter", "prompt", "prompts"];
                        if k == l - 1
                            && l > 1
                            && plen >= 3
                            && tlen > plen
                            && text_tok.starts_with(phrase_tok)
                        {
                            let rem = &text_tok[plen..];
                            if glue_ok.contains(&rem) || rem.is_empty() {
                                end_sample = word.start_sample + dur * plen as u64 / tlen as u64;
                                continue;
                            }
                        }
                        if kind == PhraseKind::Stop
                            && k == 0
                            && l > 1
                            && plen >= 3
                            && tlen > plen
                            && text_tok.ends_with(phrase_tok)
                        {
                            let prefix_len = tlen - plen;
                            let rem = &text_tok[..prefix_len];
                            if glue_ok.contains(&rem) || rem.is_empty() {
                                start_sample =
                                    word.start_sample + dur * prefix_len as u64 / tlen as u64;
                                continue;
                            }
                        }
                        ok = false;
                        break;
                    }
                    if ok {
                        // ENG-13: reject fuzzy matches crossing a sentence boundary.
                        let crosses_sentence = (i..i + l - 1).any(|j| {
                            let raw = norm[j].0.text.as_str();
                            raw.ends_with('.') || raw.ends_with('?') || raw.ends_with('!')
                        });
                        if crosses_sentence {
                            ok = false;
                        }
                    }
                    if ok && kind == PhraseKind::Stop {
                        // ENG-13: a stop phrase must end an utterance or be followed by a pause.
                        let after = i + l;
                        if after < norm.len() {
                            let prev_raw = norm[i + l - 1].0.text.as_str();
                            let punctuation_end = prev_raw.ends_with('.')
                                || prev_raw.ends_with('?')
                                || prev_raw.ends_with('!');
                            let gap = norm[after]
                                .0
                                .start_sample
                                .saturating_sub(norm[i + l - 1].0.end_sample);
                            if !punctuation_end && gap < 8_000 {
                                ok = false;
                            }
                        }
                    }
                    if ok {
                        let auto_enter = kind == PhraseKind::Stop
                            && self.stop_auto_enter.get(pi).copied().unwrap_or(false);
                        let m = PhraseMatch {
                            kind,
                            phrase_index: pi,
                            start_sample,
                            end_sample,
                            normalized_words: norm[i..i + l].iter().map(|x| x.1.clone()).collect(),
                            auto_enter,
                        };
                        // Prefer the latest-ending match; on a tie prefer auto-enter
                        // (longer stop phrase) so "конец промпта и ввод" wins over the short one.
                        let better = match &best {
                            None => true,
                            Some(b) => {
                                m.end_sample > b.end_sample
                                    || (m.end_sample == b.end_sample
                                        && m.auto_enter
                                        && !b.auto_enter)
                                    || (m.end_sample == b.end_sample
                                        && m.auto_enter == b.auto_enter
                                        && m.normalized_words.len() > b.normalized_words.len())
                            }
                        };
                        if better {
                            best = Some(m);
                        }
                    }
                }
            }
            best
        };
        let _ = max_phrase_len;
        let found = find_in_slice(0);

        match found {
            Some(m) => {
                if is_commit {
                    self.candidate = None;
                    Some(m)
                } else {
                    let confirmed = match &self.candidate {
                        Some(c) => {
                            c.kind == kind
                                && c.phrase_index == m.phrase_index
                                && c.end_sample.abs_diff(m.end_sample) <= 16_000
                        }
                        None => false,
                    };
                    if confirmed {
                        self.candidate = None;
                        Some(m)
                    } else {
                        self.candidate = Some(Candidate {
                            kind,
                            phrase_index: m.phrase_index,
                            end_sample: m.end_sample,
                        });
                        None
                    }
                }
            }
            None => {
                self.candidate = None;
                None
            }
        }
    }
}

/// Suffixes that turn a short stop phrase into an auto-enter stop phrase
/// (e.g. ["и","ввод"] for "конец промпта и ввод").
pub fn auto_enter_suffixes(
    stop_phrases: &[String],
    auto_enter_phrases: &[String],
) -> Vec<Vec<String>> {
    let stop_toks: Vec<Vec<String>> = stop_phrases
        .iter()
        .map(|p| tokenize_phrase(p))
        .filter(|p| !p.is_empty())
        .collect();
    let mut out: Vec<Vec<String>> = Vec::new();
    for phrase in auto_enter_phrases {
        let toks = tokenize_phrase(phrase);
        if toks.is_empty() {
            continue;
        }
        let mut best_prefix = 0usize;
        for stop in &stop_toks {
            if stop.len() < toks.len() && toks[..stop.len()] == stop[..] && stop.len() > best_prefix
            {
                best_prefix = stop.len();
            }
        }
        let suffix = if best_prefix > 0 {
            toks[best_prefix..].to_vec()
        } else {
            toks
        };
        if !suffix.is_empty() && !out.contains(&suffix) {
            out.push(suffix);
        }
    }
    out
}

/// Detect an auto-enter suffix immediately after `after_sample`.
/// Returns the suffix time span when found.
pub fn detect_auto_enter_suffix(
    words: &[TimedWord],
    after_sample: u64,
    suffixes: &[Vec<String>],
    fuzzy_max: usize,
) -> Option<(u64, u64)> {
    let norm: Vec<(&TimedWord, String)> = words
        .iter()
        .filter(|w| w.end_sample > after_sample)
        .filter_map(|w| {
            let n = normalize_word(&w.text);
            if n.is_empty() { None } else { Some((w, n)) }
        })
        .collect();
    for suffix in suffixes {
        let l = suffix.len();
        if l == 0 || norm.is_empty() {
            continue;
        }
        let joined_suffix: String = suffix.concat();
        if norm.len() < l {
            if norm[0].1 == joined_suffix {
                return Some((norm[0].0.start_sample, norm[0].0.end_sample));
            }
            continue;
        }
        let mut ok = true;
        for k in 0..l {
            let phrase_tok = &suffix[k];
            let text_tok = &norm[k].1;
            let short_exact = phrase_tok == text_tok;
            let fuzzy_ok = token_matches(phrase_tok, text_tok, false, fuzzy_max);
            if !short_exact && !fuzzy_ok {
                ok = false;
                break;
            }
        }
        if ok {
            return Some((norm[0].0.start_sample, norm[l - 1].0.end_sample));
        }
        // ASR may glue suffix tokens into one word: "and enter" -> "andenter".
        if norm[0].1 == joined_suffix {
            return Some((norm[0].0.start_sample, norm[0].0.end_sample));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(text: &str, start_ms: u64, end_ms: u64) -> TimedWord {
        TimedWord {
            text: text.into(),
            start_sample: start_ms * 16,
            end_sample: end_ms * 16,
        }
    }

    fn matcher() -> CommandsMatcher {
        let dc = crate::config::DictationConfig::default();
        CommandsMatcher::from_dictation(&dc)
    }

    #[test]
    fn normalization_and_fuzzy() {
        assert_eq!(normalize_word("Начало!"), "начало");
        assert_eq!(normalize_word("ПРОМПТА,"), "промпта");
        assert_eq!(normalize_word("ещё"), "еще");
        assert_eq!(normalize_word("—"), "");
        assert!(token_matches("промпта", "промпта", false, 1));
        assert!(token_matches("промпта", "промта", false, 1));
        assert!(token_matches("промпта", "промпта", false, 1));
        assert!(!token_matches("начало", "начала", true, 1));
        assert!(!token_matches("промпта", "промт", false, 1));
        assert!(token_matches("конец", "конец", true, 1));
    }

    #[test]
    fn commit_match_start_and_stop() {
        let mut m = matcher();
        let words = vec![w("Start", 100, 400), w("prompt", 450, 900)];
        let hit = m.detect(PhraseKind::Start, &words, true).unwrap();
        assert_eq!(hit.start_sample, 1600);
        assert_eq!(hit.end_sample, 14400);
        let stop = vec![w("end", 2000, 2300), w("prompt", 2350, 2700)];
        let hit2 = m.detect(PhraseKind::Stop, &stop, true).unwrap();
        assert_eq!(hit2.kind, PhraseKind::Stop);
    }

    #[test]
    fn partial_requires_confirmation() {
        let mut m = matcher();
        let words = vec![w("start", 100, 400), w("prompt", 500, 900)];
        assert!(m.detect(PhraseKind::Start, &words, false).is_none());
        let hit = m.detect(PhraseKind::Start, &words, false).unwrap();
        assert_eq!(hit.kind, PhraseKind::Start);
        // next partial without match resets candidate
        let words2 = vec![w("start", 100, 400), w("prompt", 500, 900)];
        assert!(
            m.detect(PhraseKind::Start, &[w("something", 1000, 1200)], false)
                .is_none()
        );
        assert!(m.detect(PhraseKind::Start, &words2, false).is_none());
    }

    #[test]
    fn wrong_first_token_not_matched_and_old_phrase_out_of_window() {
        let mut m = matcher();
        // ENG-13: first token must match exactly ("starts" is not "start").
        let words = vec![w("starts", 100, 400), w("prompt", 500, 900)];
        assert!(m.detect(PhraseKind::Start, &words, true).is_none());
        let variant = vec![w("start", 100, 400), w("prompt", 500, 900)];
        let hit_var = m.detect(PhraseKind::Start, &variant, true).unwrap();
        assert_eq!(hit_var.kind, PhraseKind::Start);
        let mut all = vec![w("start", 0, 300), w("prompt", 350, 700)];
        for i in 0..10 {
            all.push(w("word", 1000 + i * 300, 1200 + i * 300));
        }
        // caller passes recent window only; old phrase outside window is not seen
        assert!(m.detect(PhraseKind::Start, &all[4..], true).is_none());
        let hit = m.detect(PhraseKind::Start, &all[..2], true);
        assert!(hit.is_some());
    }

    #[test]
    fn glued_words_at_command_boundary() {
        let mut m = matcher();
        let words = vec![w("Start", 0, 300), w("promptand", 350, 950)];
        let hit = m.detect(PhraseKind::Start, &words, true).unwrap();
        assert_eq!(hit.kind, PhraseKind::Start);
        assert!(hit.end_sample > 350 * 16 && hit.end_sample < 950 * 16);
        let words2 = vec![w("andend", 1000, 1600), w("prompt", 1650, 2100)];
        let hit2 = m.detect(PhraseKind::Stop, &words2, true).unwrap();
        assert_eq!(hit2.kind, PhraseKind::Stop);
        assert!(hit2.start_sample > 1000 * 16 && hit2.start_sample < 1600 * 16);
    }

    #[test]
    fn eng13_false_positives_do_not_match() {
        let mut m = matcher();
        let w1 = vec![w("start", 100, 400), w("prompting", 450, 900)];
        assert!(m.detect(PhraseKind::Start, &w1, true).is_none());
        // stop phrase followed without pause by ordinary speech
        let w2 = vec![
            w("the", 100, 200),
            w("end", 250, 400),
            w("prompt", 420, 700),
            w("matters", 730, 900),
        ];
        assert!(m.detect(PhraseKind::Stop, &w2, true).is_none());
        // crossing sentence boundary
        let w3 = vec![w("the", 100, 200), w("end.", 250, 400), w("Prompt", 420, 700)];
        assert!(m.detect(PhraseKind::Stop, &w3, true).is_none());
        // pause/end of utterance is accepted
        let w4 = vec![w("end", 250, 400), w("prompt", 420, 700)];
        assert!(m.detect(PhraseKind::Stop, &w4, true).is_some());
    }

    #[test]
    fn english_and_uk_words_ignored() {
        let mut m = matcher();
        let text = vec![
            w("hello", 0, 100),
            w("world", 100, 200),
            w("start", 200, 300),
        ];
        assert!(m.detect(PhraseKind::Start, &text, true).is_none());
    }
}

#[cfg(test)]
mod auto_enter_tests {
    use super::*;

    fn w(text: &str, start_ms: u64, end_ms: u64) -> TimedWord {
        TimedWord {
            text: text.into(),
            start_sample: start_ms * 16,
            end_sample: end_ms * 16,
        }
    }

    #[test]
    fn long_stop_phrase_wins_and_marks_auto_enter() {
        let dc = crate::config::DictationConfig::default();
        let mut m = CommandsMatcher::from_dictation(&dc);
        let words = vec![
            w("end", 1000, 1300),
            w("prompt", 1350, 1700),
            w("and", 1750, 1800),
            w("enter", 1850, 2100),
        ];
        let hit = m.detect(PhraseKind::Stop, &words, true).unwrap();
        assert!(hit.auto_enter, "long phrase must set auto_enter");
        assert_eq!(hit.normalized_words, vec!["end", "prompt", "and", "enter"]);
        let short = vec![w("end", 1000, 1300), w("prompt", 1350, 1700)];
        let hit_short = m.detect(PhraseKind::Stop, &short, true).unwrap();
        assert!(!hit_short.auto_enter);
    }

    #[test]
    fn suffix_detection_accepts_overlapping_word_boundary() {
        let dc = crate::config::DictationConfig::default();
        let suffixes = auto_enter_suffixes(&dc.stop_commands, &dc.auto_enter_commands);
        let words = vec![w("and", 1590, 1650), w("enter", 1660, 1900)];
        let hit = detect_auto_enter_suffix(&words, 1600 * 16, &suffixes, 1);
        assert!(hit.is_some());
    }

    #[test]
    fn suffix_detection_handles_separate_and_glued_tokens() {
        let dc = crate::config::DictationConfig::default();
        let suffixes = auto_enter_suffixes(&dc.stop_commands, &dc.auto_enter_commands);
        assert!(suffixes.contains(&vec!["and".to_string(), "enter".to_string()]));
        let words = vec![w("and", 1800, 1900), w("enter", 1950, 2200)];
        let hit = detect_auto_enter_suffix(&words, 1600 * 16, &suffixes, 1).unwrap();
        assert_eq!(hit.0, 1800 * 16);
        assert_eq!(hit.1, 2200 * 16);
        let glued = vec![w("andenter", 1800, 2200)];
        let hit_glued = detect_auto_enter_suffix(&glued, 1600 * 16, &suffixes, 1);
        assert!(hit_glued.is_some());
    }
}
