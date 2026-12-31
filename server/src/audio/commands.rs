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
        fuzzy_max: usize,
        window_tokens: usize,
    ) -> Self {
        Self {
            start_phrases: start_phrases
                .iter()
                .map(|p| tokenize_phrase(p))
                .filter(|p| !p.is_empty())
                .collect(),
            stop_phrases: stop_phrases
                .iter()
                .map(|p| tokenize_phrase(p))
                .filter(|p| !p.is_empty())
                .collect(),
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
                        // Allow one-edit fuzzy mistakes even in the first command word
                        // (real live ASR may hear "кондец промпта" instead of "конец промпта").
                        if token_matches(phrase_tok, text_tok, false, self.fuzzy_max) {
                            continue;
                        }
                        let plen = phrase_tok.chars().count();
                        let tlen = text_tok.chars().count();
                        let dur = word.end_sample.saturating_sub(word.start_sample);
                        // Live ASR may glue a boundary word to the command: "промпта" + "тест"
                        // becomes "промптатест". Accept a command-word prefix of the last
                        // token (start phrases) or a suffix of the first token (stop phrases)
                        // and estimate the phrase boundary inside that token.
                        if k == l - 1
                            && l > 1
                            && plen >= 4
                            && tlen > plen
                            && text_tok.starts_with(phrase_tok)
                        {
                            end_sample = word.start_sample + dur * plen as u64 / tlen as u64;
                            continue;
                        }
                        if kind == PhraseKind::Stop
                            && k == 0
                            && l > 1
                            && plen >= 4
                            && tlen > plen
                            && text_tok.ends_with(phrase_tok)
                        {
                            let prefix_len = tlen - plen;
                            start_sample =
                                word.start_sample + dur * prefix_len as u64 / tlen as u64;
                            continue;
                        }
                        ok = false;
                        break;
                    }
                    if ok {
                        let m = PhraseMatch {
                            kind,
                            phrase_index: pi,
                            start_sample,
                            end_sample,
                            normalized_words: norm[i..i + l].iter().map(|x| x.1.clone()).collect(),
                        };
                        // choose match with latest end
                        if best
                            .as_ref()
                            .map(|b| m.end_sample > b.end_sample)
                            .unwrap_or(true)
                        {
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
        let words = vec![w("Начало", 100, 400), w("промпта!", 450, 900)];
        let hit = m.detect(PhraseKind::Start, &words, true).unwrap();
        assert_eq!(hit.start_sample, 1600);
        assert_eq!(hit.end_sample, 14400);
        let stop = vec![w("конец", 2000, 2300), w("промта", 2350, 2700)];
        let hit2 = m.detect(PhraseKind::Stop, &stop, true).unwrap();
        assert_eq!(hit2.kind, PhraseKind::Stop);
        assert!(hit2.phrase_index < 4);
    }

    #[test]
    fn partial_requires_confirmation() {
        let mut m = matcher();
        let words = vec![w("начало", 100, 400), w("промпта", 500, 900)];
        assert!(m.detect(PhraseKind::Start, &words, false).is_none());
        let hit = m.detect(PhraseKind::Start, &words, false).unwrap();
        assert_eq!(hit.kind, PhraseKind::Start);
        // next partial without match resets candidate
        let words2 = vec![w("начало", 100, 400), w("промпта", 500, 900)];
        assert!(
            m.detect(PhraseKind::Start, &[w("что-то", 1000, 1200)], false)
                .is_none()
        );
        assert!(m.detect(PhraseKind::Start, &words2, false).is_none());
    }

    #[test]
    fn wrong_first_token_not_matched_and_old_phrase_out_of_window() {
        let mut m = matcher();
        let words = vec![w("начнем", 100, 400), w("промпта", 500, 900)];
        assert!(m.detect(PhraseKind::Start, &words, true).is_none());
        // вариант "начала промпта" поддержан явно в списке фраз
        let variant = vec![w("начала", 100, 400), w("промпта", 500, 900)];
        let hit_var = m.detect(PhraseKind::Start, &variant, true).unwrap();
        assert_eq!(hit_var.kind, PhraseKind::Start);
        let mut all = vec![w("начало", 0, 300), w("промпта", 350, 700)];
        for i in 0..10 {
            all.push(w("слово", 1000 + i * 300, 1200 + i * 300));
        }
        // caller passes recent window only; old phrase outside window is not seen
        assert!(m.detect(PhraseKind::Start, &all[4..], true).is_none());
        let hit = m.detect(PhraseKind::Start, &all[..2], true);
        assert!(hit.is_some());
    }

    #[test]
    fn glued_words_at_command_boundary() {
        let mut m = matcher();
        // "начало промпта" + "тест" слились в "промптатест"
        let words = vec![w("Начало", 0, 300), w("промптатест", 350, 950)];
        let hit = m.detect(PhraseKind::Start, &words, true).unwrap();
        assert_eq!(hit.kind, PhraseKind::Start);
        // phrase end estimated inside the glued token, not at its end
        assert!(hit.end_sample > 350 * 16 && hit.end_sample < 950 * 16);
        // "тест" слился с "конец" перед стоп-фразой
        let words2 = vec![w("тестконец", 1000, 1600), w("промпта", 1650, 2100)];
        let hit2 = m.detect(PhraseKind::Stop, &words2, true).unwrap();
        assert_eq!(hit2.kind, PhraseKind::Stop);
        assert!(hit2.start_sample > 1000 * 16 && hit2.start_sample < 1600 * 16);
    }

    #[test]
    fn fuzzy_misrecognized_first_command_word() {
        let mut m = matcher();
        let words = vec![w("Кондец", 100, 400), w("промпта", 450, 900)];
        let hit = m.detect(PhraseKind::Stop, &words, true).unwrap();
        assert_eq!(hit.kind, PhraseKind::Stop);
        // start phrase with the same kind of ASR typo also works
        let words2 = vec![w("Начяло", 100, 400), w("промпта", 450, 900)];
        let hit2 = m.detect(PhraseKind::Start, &words2, true).unwrap();
        assert_eq!(hit2.kind, PhraseKind::Start);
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
