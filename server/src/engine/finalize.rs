use super::{FinalizeDone, FinalizeOutcome, FinalizingMeta};
use crate::archive::{ArchiveAssets, ArchiveError, ArchiveManager};
use crate::asr::{AsrService, BiasContext, FileOptions, Word, words_from_text_span};
use crate::audio::commands::{normalize_word, token_matches, tokenize_phrase};
use crate::config::Config;
use crate::db::{ArchiveRecord, Db, FinalizeWrite, TranscriptWrite, WordRecord};
use crate::util::now_ms;
use std::sync::Arc;
use voiceinput_protocol::NewId;
use voiceinput_protocol::msg::{DeliveryStatus, ErrorDetail, PromptStatus};

#[allow(clippy::too_many_arguments)]
pub async fn finalize_task(
    cfg: Arc<Config>,
    db: Arc<Db>,
    archive: Arc<ArchiveManager>,
    asr: Arc<AsrService>,
    meta: FinalizingMeta,
    slice: crate::audio::recording::BufferSlice,
    pre_error: Option<(String, String)>,
    mut warnings: Vec<String>,
    skip_final_asr: bool,
) -> FinalizeDone {
    let now_run = now_ms();
    let duration_ms = slice.mono.len() as u64 * 1000 / 16_000;
    let mut meta = meta;
    meta.duration_ms = duration_ms;

    if duration_ms < cfg.dictation.min_prompt_ms {
        warnings.push("empty_audio".into());
        let error = ErrorDetail::new("empty_audio", "recording shorter than min_prompt_ms");
        let _ = db.mark_prompt_cancelled(&meta.prompt_id, "empty_audio", now_run);
        let outcome = FinalizeOutcome {
            status: PromptStatus::Cancelled,
            transcript_id: None,
            text: None,
            language: meta.language.clone(),
            duration_ms,
            archived: false,
            archive_upload_expected: false,
            error: Some(error),
            warnings,
            delivery_provisional: DeliveryStatus::NotRequired,
            ended_at_ms: now_run,
        };
        return FinalizeDone { meta, outcome };
    }

    // Archive (FLAC + asr_mono.wav) in blocking pool.
    let archive_clone = archive.clone();
    let prompt_id = meta.prompt_id.clone();
    let started_at_ms = meta.started_at_ms;
    let mono = slice.mono.clone();
    let stereo = slice.stereo.clone();
    let keep_asr = cfg.storage.keep_asr_audio;
    let archive_res = tokio::task::spawn_blocking(move || {
        archive_clone.write_stream_archive(
            &prompt_id,
            started_at_ms,
            &mono,
            stereo.as_deref(),
            keep_asr,
        )
    })
    .await
    .unwrap_or_else(|e| Err(ArchiveError::Storage(format!("archive task join: {e}"))));

    let assets: Option<ArchiveAssets> = match archive_res {
        Ok(a) => Some(a),
        Err(e) => {
            warnings.push(format!("archive_error:{e}"));
            tracing::warn!(prompt_id = %meta.prompt_id, error = %e, "archive write failed");
            None
        }
    };

    if assets.is_none() {
        let error = ErrorDetail::new("storage_error", "failed to write archive");
        let _ = db.mark_prompt_failed(&meta.prompt_id, "storage_error", now_run);
        let outcome = FinalizeOutcome {
            status: PromptStatus::Failed,
            transcript_id: None,
            text: None,
            language: meta.language.clone(),
            duration_ms,
            archived: false,
            archive_upload_expected: false,
            error: Some(error),
            warnings,
            delivery_provisional: DeliveryStatus::NotRequired,
            ended_at_ms: now_run,
        };
        return FinalizeDone { meta, outcome };
    }
    let assets = assets.unwrap();
    let archive_record = ArchiveRecord {
        source: assets.archive.source.clone(),
        path_rel: assets.archive.path_rel.clone(),
        codec: assets.archive.codec.clone(),
        sample_rate: assets.archive.sample_rate,
        channels: assets.archive.channels,
        bits: assets.archive.bits,
        duration_ms: assets.archive.duration_ms,
        size_bytes: assets.archive.size_bytes,
        sha256: assets.archive.sha256.clone(),
    };
    let asr_audio_path = assets.asr_mono.as_ref().map(|m| m.path_rel.clone());

    // Final ASR pass with retries (skipped on graceful shutdown for a bounded 2 s finalize).
    let pcm: Arc<[f32]> = Arc::from(slice.mono.clone());
    let opts = FileOptions {
        language: meta.language.clone(),
        beam: cfg.asr.final_beam,
        context: BiasContext {
            keywords: cfg.asr.bias.keywords.clone(),
            score: cfg.asr.bias.score,
        },
    };
    let mut final_result: Option<crate::asr::FileTranscript> = None;
    let mut last_err = String::new();
    for attempt in 0..if skip_final_asr { 0 } else { 3 } {
        let timeout_ms = cfg
            .asr
            .mlx_request_timeout_ms
            .max(5_000)
            .saturating_add(duration_ms.min(60_000));
        let res = tokio::time::timeout(
            std::time::Duration::from_millis(timeout_ms),
            asr.transcribe_file(pcm.clone(), opts.clone()),
        )
        .await;
        match res {
            Ok(Ok(ft)) if !ft.text.trim().is_empty() || !ft.words.is_empty() => {
                final_result = Some(ft);
                break;
            }
            Ok(Ok(_)) => {
                last_err = "empty transcript".into();
            }
            Ok(Err(e)) => {
                last_err = e.message;
            }
            Err(_) => {
                last_err = "asr timeout".into();
            }
        }
        if attempt < 2 {
            tokio::time::sleep(std::time::Duration::from_millis(300 * (attempt as u64 + 1))).await;
        }
    }

    let (text, words, transcript_source, status, error, transcript_id) = match final_result {
        Some(ft) => {
            let (cleaned_text, cleaned_words) = clean_final_words(
                &ft.text,
                &ft.words,
                &meta.start_phrase_span,
                &meta.stop_phrase_span,
                &cfg.dictation.commands,
                &cfg.dictation.all_stop_phrases(),
                cfg.dictation.command_fuzzy_max_distance,
            );
            if cleaned_text.trim().is_empty() {
                // Try live fallback if any.
                if let Some((fb_text, fb_words)) = meta
                    .live_fallback
                    .clone()
                    .filter(|(t, _)| !t.trim().is_empty())
                {
                    warnings.push("asr_empty_fallback_live".into());
                    let tid = NewId::generate().to_string();
                    (
                        fb_text,
                        records_to_words(&fb_words),
                        "live_fallback".to_string(),
                        PromptStatus::Ready,
                        pre_error.map(|(c, m)| ErrorDetail::new(c, m)),
                        Some(tid),
                    )
                } else {
                    warnings.push(format!("asr_error:{last_err}"));
                    (
                        String::new(),
                        Vec::new(),
                        "final_pass".to_string(),
                        PromptStatus::Failed,
                        Some(ErrorDetail::new(
                            "asr_error",
                            format!("empty transcript: {last_err}"),
                        )),
                        None,
                    )
                }
            } else {
                let tid = NewId::generate().to_string();
                (
                    cleaned_text,
                    cleaned_words,
                    "final_pass".to_string(),
                    PromptStatus::Ready,
                    pre_error.map(|(c, m)| ErrorDetail::new(c, m)),
                    Some(tid),
                )
            }
        }
        None => {
            if skip_final_asr {
                if let Some((fb_text, fb_words)) = meta
                    .live_fallback
                    .clone()
                    .filter(|(t, _)| !t.trim().is_empty())
                {
                    warnings.push("shutdown_live_fallback".into());
                    let tid = NewId::generate().to_string();
                    (
                        fb_text,
                        records_to_words(&fb_words),
                        "live_fallback".to_string(),
                        PromptStatus::Ready,
                        pre_error.map(|(c, m)| ErrorDetail::new(c, m)),
                        Some(tid),
                    )
                } else {
                    warnings.push("shutdown_no_asr".into());
                    (
                        String::new(),
                        Vec::new(),
                        "shutdown".to_string(),
                        PromptStatus::Ready,
                        pre_error.map(|(c, m)| ErrorDetail::new(c, m)),
                        None,
                    )
                }
            } else if let Some((fb_text, fb_words)) = meta
                .live_fallback
                .clone()
                .filter(|(t, _)| !t.trim().is_empty())
            {
                warnings.push("asr_error_fallback_live".into());
                warnings.push(format!("asr_error:{last_err}"));
                let tid = NewId::generate().to_string();
                (
                    fb_text,
                    records_to_words(&fb_words),
                    "live_fallback".to_string(),
                    PromptStatus::Ready,
                    pre_error.map(|(c, m)| ErrorDetail::new(c, m)),
                    Some(tid),
                )
            } else {
                warnings.push(format!("asr_error:{last_err}"));
                (
                    String::new(),
                    Vec::new(),
                    "final_pass".to_string(),
                    PromptStatus::Failed,
                    Some(ErrorDetail::new("asr_error", last_err)),
                    None,
                )
            }
        }
    };

    let mut word_records: Vec<WordRecord> = words_to_records(&words, duration_ms);
    if word_records.is_empty() && !text.is_empty() {
        word_records = words_from_text_span(&text, 0, (duration_ms * 16).max(1600), 16_000)
            .into_iter()
            .map(|w| WordRecord {
                text: w.text,
                start_ms: (w.start_s * 1000.0).round().max(0.0) as u64,
                end_ms: (w.end_s * 1000.0).round().max(0.0) as u64,
            })
            .collect();
    }

    let delivery_status = if status == PromptStatus::Ready {
        if meta.target_client_id.is_some() {
            DeliveryStatus::Pending
        } else {
            DeliveryStatus::NoTarget
        }
    } else {
        DeliveryStatus::NotRequired
    };
    let error_code = error.as_ref().map(|e| e.code.clone());
    let transcript = if status == PromptStatus::Ready && transcript_id.is_some() {
        Some(TranscriptWrite {
            id: transcript_id.clone().unwrap(),
            prompt_id: meta.prompt_id.clone(),
            model: asr.info().model_name,
            language: meta.language.clone(),
            text: text.clone(),
            words: word_records,
            source: transcript_source.clone(),
            created_at_ms: now_run,
            updated_at_ms: now_run,
        })
    } else {
        None
    };
    let warnings_json = if warnings.is_empty() {
        None
    } else {
        serde_json::to_string(&warnings).ok()
    };
    let metadata_json = serde_json::to_string(&serde_json::json!({
        "target_reason": meta.target_reason,
        "started_by": meta.started_by_name,
        "trim_warnings": meta.trim_warnings,
    }))
    .ok();
    let finalize_write = FinalizeWrite {
        id: meta.prompt_id.clone(),
        status,
        truncated: meta.truncated,
        ended_at_ms: now_run,
        duration_ms,
        delivery_status,
        delivery_error: match delivery_status {
            DeliveryStatus::NoTarget => Some("no_target".into()),
            _ => None,
        },
        archive: Some(archive_record),
        archive_mismatch: false,
        asr_audio_path,
        asr_model: Some(asr.info().model_name),
        asr_transcript_source: Some(transcript_source.clone()),
        error_code,
        warnings_json,
        metadata_json,
        transcript,
        updated_at_ms: now_run,
    };
    if let Err(e) = db.finalize_prompt(&finalize_write) {
        tracing::error!(prompt_id = %meta.prompt_id, error = %e, "db finalize failed");
    }
    let daily_text = if status == PromptStatus::Ready {
        Some(text.clone())
    } else {
        None
    };
    let daily_error = error.as_ref().map(|e| e.code.clone());
    let archive_for_log = archive.clone();
    let daily_started = meta.started_at_ms;
    if let Err(e) = tokio::task::spawn_blocking(move || {
        archive_for_log.append_daily_transcript(
            daily_started,
            daily_text.as_deref(),
            daily_error.as_deref(),
        )
    })
    .await
    .unwrap_or_else(|e| Err(ArchiveError::Storage(format!("daily log join: {e}"))))
    {
        tracing::warn!(prompt_id = %meta.prompt_id, error = %e, "daily transcript write failed");
    }
    let outcome = FinalizeOutcome {
        status,
        transcript_id,
        text: if status == PromptStatus::Ready {
            Some(text)
        } else {
            None
        },
        language: meta.language.clone(),
        duration_ms,
        archived: true,
        archive_upload_expected: status == PromptStatus::Ready && meta.archive_upload_expected,
        error,
        warnings,
        delivery_provisional: delivery_status,
        ended_at_ms: now_run,
    };
    FinalizeDone { meta, outcome }
}

fn records_to_words(recs: &[WordRecord]) -> Vec<Word> {
    recs.iter()
        .map(|r| Word {
            text: r.text.clone(),
            start_s: r.start_ms as f32 / 1000.0,
            end_s: r.end_ms as f32 / 1000.0,
        })
        .collect()
}

fn words_to_records(words: &[Word], duration_ms: u64) -> Vec<WordRecord> {
    words
        .iter()
        .map(|w| {
            let start = (w.start_s.max(0.0) * 1000.0).round() as u64;
            let mut end = (w.end_s.max(0.0) * 1000.0).round() as u64;
            if end < start {
                end = start;
            }
            let end_clamped = end.min(duration_ms.max(start));
            WordRecord {
                text: w.text.trim().to_string(),
                start_ms: start.min(duration_ms),
                end_ms: end_clamped,
            }
        })
        .filter(|w| !w.text.is_empty())
        .collect()
}

/// Strip start command phrase words from the beginning and stop phrase words from the end
/// of the final transcript (guards against slight trim leaks on MLX streaming timestamps).
pub fn clean_final_words(
    text: &str,
    words: &[Word],
    start_span: &Option<(u64, u64)>,
    stop_span: &Option<(u64, u64)>,
    start_phrases: &[String],
    stop_phrases: &[String],
    fuzzy: usize,
) -> (String, Vec<Word>) {
    let start_toks: Vec<Vec<String>> = start_phrases
        .iter()
        .map(|p| tokenize_phrase(p))
        .filter(|p| !p.is_empty())
        .collect();
    let stop_toks: Vec<Vec<String>> = stop_phrases
        .iter()
        .map(|p| tokenize_phrase(p))
        .filter(|p| !p.is_empty())
        .collect();
    let stop_firsts: Vec<&str> = stop_toks
        .iter()
        .filter_map(|p| p.first().map(String::as_str))
        .collect();
    let stop_lasts: Vec<&str> = stop_toks
        .iter()
        .filter_map(|p| p.last().map(String::as_str))
        .collect();
    let mut ws: Vec<Word> = words.to_vec();
    // Also fallback: if no words provided but text has tokens, synthesize placeholder words
    if ws.is_empty() && !text.trim().is_empty() {
        let n = text.split_whitespace().count();
        if n > 0 {
            for (i, t) in text.split_whitespace().enumerate() {
                ws.push(Word {
                    text: t.to_string(),
                    start_s: i as f32 * 0.1,
                    end_s: (i + 1) as f32 * 0.1,
                });
            }
        }
    }
    let norm = |w: &Word| normalize_word(&w.text);
    // strip leading start phrases (at most 2 repeats)
    for _ in 0..2 {
        let mut matched_len = 0usize;
        for phrase in &start_toks {
            if phrase.len() <= ws.len() && phrase_matches_at(&ws, 0, phrase, fuzzy, &norm) {
                matched_len = phrase.len();
                break;
            }
        }
        if matched_len == 0 {
            break;
        }
        ws.drain(..matched_len);
    }
    // strip trailing stop phrases
    for _ in 0..2 {
        let mut matched_len = 0usize;
        for phrase in &stop_toks {
            if phrase.len() <= ws.len() {
                let start = ws.len() - phrase.len();
                if phrase_matches_at(&ws, start, phrase, fuzzy, &norm) {
                    matched_len = matched_len.max(phrase.len());
                }
            }
        }
        if matched_len == 0 {
            break;
        }
        let new_len = ws.len() - matched_len;
        ws.truncate(new_len);
    }
    // In commands mode strip full activation/stop phrases wherever the ASR produced them
    // (after a missed stop/pause commands can appear at the start or in the middle of the
    // trimmed audio slice). Hotkey/button prompts (spans None) keep such words untouched.
    if start_span.is_some() || stop_span.is_some() {
        for _ in 0..8 {
            let mut found: Option<(usize, usize)> = None;
            // Strip leaked stop phrases anywhere (timestamps near boundary), but keep
            // repeated start phrases inside the dictation text untouched: "начало промпта"
            // said during recording is content, not a new start command, and the FSM
            // ignores Start events while Recording.
            for phrase in stop_toks.iter() {
                if phrase.len() <= ws.len() {
                    for start_at in 0..=ws.len() - phrase.len() {
                        if phrase_matches_at(&ws, start_at, phrase, fuzzy, &norm) {
                            found = Some((start_at, phrase.len()));
                            break;
                        }
                    }
                }
                if found.is_some() {
                    break;
                }
            }
            let Some((start_at, len)) = found else {
                break;
            };
            ws.drain(start_at..start_at + len);
        }
    }
    // Approximate live timestamps can leave a prefix or suffix of a command phrase at the
    // trimmed boundary (e.g. "конец", "промпта" or truncated "конец про"). Strip those
    // partial leaks too; only when the command span is present so auto-stop prompts keep
    // legitimate edge words.
    if start_span.is_some() {
        for _ in 0..2 {
            let mut matched_len = 0usize;
            for phrase in &start_toks {
                if phrase.len() <= 1 || ws.is_empty() {
                    continue;
                }
                for k in 1..=phrase.len().min(ws.len()) {
                    let prefix = (0..k).all(|j| {
                        let text_tok = norm(&ws[j]);
                        partial_token_matches(
                            &phrase[j],
                            &text_tok,
                            fuzzy,
                            if k == 1 { 4 } else { 2 },
                        )
                    });
                    let suffix_phrase = &phrase[phrase.len() - k..];
                    let suffix = (0..k).all(|j| {
                        let text_tok = norm(&ws[j]);
                        partial_token_matches(
                            &suffix_phrase[j],
                            &text_tok,
                            fuzzy,
                            if k == 1 { 4 } else { 2 },
                        )
                    });
                    if prefix || suffix {
                        matched_len = matched_len.max(k);
                    }
                }
            }
            if matched_len == 0 {
                break;
            }
            ws.drain(..matched_len);
        }
    }
    if stop_span.is_some() {
        for _ in 0..2 {
            let mut matched_len = 0usize;
            for phrase in &stop_toks {
                if phrase.len() <= 1 || ws.is_empty() {
                    continue;
                }
                for k in 1..=phrase.len().min(ws.len()) {
                    let tail_start = ws.len() - k;
                    if k == 1 {
                        let text_tok = norm(&ws[tail_start]);
                        // Single leaked token: only stop-phrase first words ("конец", "коне")
                        // or *truncated* forms of the last word ("пром", "прмп"), never a
                        // complete last-word variant like "промпт"/"промпта" — the user may
                        // legitimately dictate that word at the end of the prompt.
                        let first_match = stop_firsts
                            .iter()
                            .any(|f| partial_token_matches(f, &text_tok, fuzzy, 4));
                        let is_full_last = stop_lasts.iter().any(|l| *l == text_tok);
                        let last_match = !is_full_last
                            && stop_lasts
                                .iter()
                                .any(|l| partial_token_matches(l, &text_tok, fuzzy, 4));
                        if first_match || last_match {
                            matched_len = matched_len.max(1);
                        }
                        continue;
                    }
                    let min_prefix = 2;
                    let prefix = (0..k).all(|j| {
                        let text_tok = norm(&ws[tail_start + j]);
                        partial_token_matches(&phrase[j], &text_tok, fuzzy, min_prefix)
                    });
                    let suffix_phrase = &phrase[phrase.len() - k..];
                    let suffix = (0..k).all(|j| {
                        let text_tok = norm(&ws[tail_start + j]);
                        partial_token_matches(&suffix_phrase[j], &text_tok, fuzzy, min_prefix)
                    });
                    if prefix || suffix {
                        matched_len = matched_len.max(k);
                    }
                }
            }
            if matched_len == 0 {
                break;
            }
            let new_len = ws.len() - matched_len;
            ws.truncate(new_len);
        }
    }
    let cleaned_text = ws
        .iter()
        .map(|w| w.text.trim())
        .filter(|t| !t.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    (cleaned_text, ws)
}

fn partial_token_matches(
    phrase_tok: &str,
    text_tok: &str,
    fuzzy: usize,
    min_prefix_len: usize,
) -> bool {
    if phrase_tok == text_tok || token_matches(phrase_tok, text_tok, false, fuzzy) {
        return true;
    }
    let plen = phrase_tok.chars().count();
    let tlen = text_tok.chars().count();
    // ASR may cut a command word short at the boundary: "про" вместо "промпта".
    if tlen >= min_prefix_len && plen > tlen && phrase_tok.starts_with(text_tok) {
        return true;
    }
    // Or mis-recognize a short ending on an otherwise complete command word.
    if plen >= 4 && tlen > plen && tlen <= plen + 2 && text_tok.starts_with(phrase_tok) {
        return true;
    }
    false
}

fn phrase_matches_at<F: Fn(&Word) -> String>(
    ws: &[Word],
    start: usize,
    phrase: &[String],
    fuzzy: usize,
    norm: &F,
) -> bool {
    for (k, pt) in phrase.iter().enumerate() {
        let text_tok = norm(&ws[start + k]);
        if !token_matches(pt, &text_tok, k == 0, fuzzy) {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(text: &str) -> Word {
        Word {
            text: text.into(),
            start_s: 0.0,
            end_s: 0.1,
        }
    }

    #[test]
    fn clean_final_strips_full_and_partial_stop_leak() {
        let starts = vec!["начало промпта".to_string()];
        let stops = vec!["конец промпта".to_string(), "конец промта".to_string()];
        let words = vec![w("Открой"), w("файл"), w("настроек."), w("конец")];
        let (text, cleaned) = clean_final_words(
            "Открой файл настроек. конец",
            &words,
            &Some((0, 100)),
            &Some((200, 300)),
            &starts,
            &stops,
            1,
        );
        assert_eq!(text, "Открой файл настроек.");
        assert_eq!(cleaned.len(), 3);
    }

    #[test]
    fn clean_final_keeps_legit_trailing_word_without_stop_span() {
        let starts = vec!["начало промпта".to_string()];
        let stops = vec!["конец промпта".to_string()];
        let words = vec![w("Это"), w("конец")];
        let (text, _) = clean_final_words("Это конец", &words, &None, &None, &starts, &stops, 1);
        assert_eq!(text, "Это конец");
    }

    #[test]
    fn clean_final_strips_command_phrases_anywhere() {
        let starts = vec!["начала промпта".to_string(), "начало промпта".to_string()];
        let stops = vec!["конец промпта".to_string()];
        let words = vec![
            w("Конец"),
            w("промпта"),
            w("начала"),
            w("промпта"),
            w("1,"),
            w("2,"),
            w("3,"),
            w("тест,"),
            w("тест."),
        ];
        let (text, _) = clean_final_words(
            "Конец промпта начала промпта 1, 2, 3, тест, тест.",
            &words,
            &Some((0, 100)),
            &Some((200, 300)),
            &starts,
            &stops,
            1,
        );
        assert_eq!(text, "1, 2, 3, тест, тест.");
    }

    #[test]
    fn clean_final_keeps_repeated_start_phrase_inside_text() {
        let starts = vec!["начало промпта".to_string()];
        let stops = vec!["конец промпта".to_string()];
        let words = vec![
            w("Открой"),
            w("начало"),
            w("промпта"),
            w("файл"),
            w("конец"),
            w("промпта"),
        ];
        let (text, _) = clean_final_words(
            "Открой начало промпта файл конец промпта",
            &words,
            &Some((0, 100)),
            &Some((200, 300)),
            &starts,
            &stops,
            1,
        );
        assert_eq!(text, "Открой начало промпта файл");
    }

    #[test]
    fn clean_final_strips_auto_enter_stop_phrase() {
        let starts = vec!["начало промпта".to_string()];
        let stops = vec![
            "конец промпта".to_string(),
            "конец промпта и ввод".to_string(),
        ];
        let words = vec![
            w("Открой"),
            w("файл"),
            w("конец"),
            w("промпта"),
            w("и"),
            w("ввод"),
        ];
        let (text, _) = clean_final_words(
            "Открой файл конец промпта и ввод",
            &words,
            &Some((0, 100)),
            &Some((200, 300)),
            &starts,
            &stops,
            1,
        );
        assert_eq!(text, "Открой файл");
    }

    #[test]
    fn clean_final_strips_truncated_stop_words() {
        let starts = vec!["начало промпта".to_string(), "начала промпта".to_string()];
        let stops = vec!["конец промпта".to_string(), "конец промта".to_string()];
        let words = vec![w("Тест"), w("конец"), w("про")];
        let (text, _) = clean_final_words(
            "Тест конец про",
            &words,
            &Some((0, 100)),
            &Some((200, 300)),
            &starts,
            &stops,
            1,
        );
        assert_eq!(text, "Тест");
    }

    #[test]
    fn clean_final_strips_partial_start_suffix_but_keeps_short_legit_word() {
        let starts = vec!["начала промпта".to_string()];
        let stops = vec!["конец промпта".to_string()];
        let words = vec![w("промпта"), w("Привет"), w("мир")];
        let (text, _) = clean_final_words(
            "промпта Привет мир",
            &words,
            &Some((0, 100)),
            &Some((200, 300)),
            &starts,
            &stops,
            1,
        );
        assert_eq!(text, "Привет мир");
        let words2 = vec![w("на"), w("столе"), w("привет")];
        let (text2, _) = clean_final_words(
            "на столе привет",
            &words2,
            &Some((0, 100)),
            &Some((200, 300)),
            &starts,
            &stops,
            1,
        );
        assert_eq!(text2, "на столе привет");
    }

    #[test]
    fn clean_final_strips_partial_stop_suffix() {
        let starts = vec!["начало промпта".to_string()];
        let stops = vec!["конец промпта".to_string()];
        let words = vec![w("Привет"), w("мир"), w("пром")];
        let (text, _) = clean_final_words(
            "Привет мир пром",
            &words,
            &Some((0, 100)),
            &Some((200, 300)),
            &starts,
            &stops,
            1,
        );
        assert_eq!(text, "Привет мир");
    }

    #[test]
    fn clean_final_keeps_dictated_final_word_promt() {
        let starts = vec!["начала промпта".to_string(), "начало промпта".to_string()];
        let stops = vec![
            "конец промпта".to_string(),
            "конец промта".to_string(),
            "конец промт".to_string(),
            "конец промпт".to_string(),
        ];
        let words = vec![w("в"), w("сам"), w("промпт")];
        let (text, _) = clean_final_words(
            "в сам промпт",
            &words,
            &Some((0, 100)),
            &Some((200, 300)),
            &starts,
            &stops,
            1,
        );
        assert_eq!(text, "в сам промпт");
        let words2 = vec![w("в"), w("сам"), w("промпта")];
        let (text2, _) = clean_final_words(
            "в сам промпта",
            &words2,
            &Some((0, 100)),
            &Some((200, 300)),
            &starts,
            &stops,
            1,
        );
        assert_eq!(text2, "в сам промпта");
    }
}
