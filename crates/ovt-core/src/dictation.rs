//! Framework-independent batch dictation, translation and selection-edit
//! pipeline. The host owns recording and delivery; this engine owns ASR,
//! prompting, history and timing.

use crate::config::Settings;
use crate::dictionary::Dictionary;
use crate::error::{Error, Result};
use crate::history::{HistoryEntry, HistoryRepo};
use crate::prompt::{self, Mode, PromptContext, EMPTY_SENTINEL};
use crate::providers::{AsrProvider, CleanupRequest, LlmProvider, TranscribeRequest};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tracing::{debug, warn};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DictationInput {
    /// 16-bit PCM mono WAV bytes.
    pub wav: Vec<u8>,
    pub sample_rate: u32,
    pub mode: Mode,
    pub app_name: Option<String>,
    pub window_title: Option<String>,
    pub caret_text: Option<String>,
    pub selection: Option<String>,
    pub target_language: Option<String>,
    /// Relative path in the app audio directory, when retention is enabled.
    pub audio_path: Option<String>,
    pub source_pending_id: Option<String>,
    /// Whether per-app rules (cleanup bypass) apply. History reprocessing is an
    /// explicit request and ignores them.
    pub apply_app_rules: bool,
    /// Let a take that is only "scratch that" / "撤销" undo the previous
    /// insertion instead of typing the words. The host only enables this when
    /// there is a recent insertion it can still take back safely.
    pub allow_scratch_command: bool,
}

impl DictationInput {
    pub fn new(wav: Vec<u8>, mode: Mode) -> Self {
        Self {
            wav,
            sample_rate: crate::wav::TARGET_SAMPLE_RATE,
            mode,
            app_name: None,
            window_title: None,
            caret_text: None,
            selection: None,
            target_language: None,
            audio_path: None,
            source_pending_id: None,
            apply_app_rules: true,
            allow_scratch_command: false,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UiTimings {
    pub asr_ms: Option<u64>,
    pub cleanup_ms: Option<u64>,
    pub total_ms: u64,
}

#[derive(Debug, Clone, Default)]
pub struct AsrVocabulary {
    pub hotwords: Vec<String>,
    pub overflow: Vec<String>,
    pub context: Option<String>,
}

impl AsrVocabulary {
    pub fn pack(
        asr: &(dyn AsrProvider + '_),
        dictionary: &Dictionary,
        ctx: &PromptContext,
    ) -> Self {
        let caps = asr.capabilities();
        let (hotwords, overflow) = caps.hotwords.apply(dictionary.ranked_terms());
        let mut lines: Vec<String> = Vec::new();
        if let (Some(app), Some(title)) = (&ctx.app_name, &ctx.window_title) {
            if title.is_empty() {
                lines.push(format!("App: {app}"));
            } else {
                lines.push(format!("App: {app} — {title}"));
            }
        } else if let Some(app) = &ctx.app_name {
            lines.push(format!("App: {app}"));
        }
        if let Some(style) = &ctx.app_style {
            lines.push(format!("Writing style: {style}"));
        }
        if !overflow.is_empty() {
            lines.push(format!(
                "Vocabulary (use these exact spellings): {}",
                overflow.join(", ")
            ));
        }
        if let Some(caret) = &ctx.caret_text {
            if !caret.trim().is_empty() {
                lines.push(format!("Text near the caret:\n{}", caret.trim()));
            }
        }
        let mut context = lines.join("\n");
        if let Some(max) = caps.max_context_chars {
            if context.chars().count() > max {
                let truncated: String = context.chars().take(max.saturating_sub(1)).collect();
                context = format!("{truncated}…");
            }
        }
        Self {
            hotwords,
            overflow,
            context: if context.is_empty() {
                None
            } else {
                Some(context)
            },
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DictationOutcome {
    pub id: String,
    pub raw_text: String,
    pub final_text: String,
    pub mode: String,
    pub timings: UiTimings,
    pub inserted: bool,
    /// The take was a spoken "scratch that": nothing was typed, and the host
    /// should remove the previous insertion.
    #[serde(default)]
    pub scratch: bool,
    pub warnings: Vec<String>,
}

pub struct DictationEngine {
    /// `None` for flows that never record (history reprocessing), which then
    /// must not call [`Self::process`].
    pub asr: Option<Arc<dyn AsrProvider>>,
    pub llm: Option<Arc<dyn LlmProvider>>,
    pub settings: Settings,
    pub dictionary: Dictionary,
    pub history: Option<Arc<HistoryRepo>>,
}

impl DictationEngine {
    pub fn new(
        asr: Option<Arc<dyn AsrProvider>>,
        llm: Option<Arc<dyn LlmProvider>>,
        settings: Settings,
        dictionary: Dictionary,
        history: Option<Arc<HistoryRepo>>,
    ) -> Self {
        Self {
            asr,
            llm,
            settings,
            dictionary,
            history,
        }
    }

    pub async fn process(
        &self,
        input: DictationInput,
        insert: impl FnOnce(&str) -> Result<()>,
    ) -> Result<DictationOutcome> {
        self.process_observed(input, insert, |_| {}).await
    }

    /// Same pipeline with host-visible stage boundaries for durable queue
    /// transitions. Stage names are `rewriting` and `needs_delivery`.
    pub async fn process_observed(
        &self,
        input: DictationInput,
        insert: impl FnOnce(&str) -> Result<()>,
        on_stage: impl Fn(&'static str),
    ) -> Result<DictationOutcome> {
        self.process_with_progress(input, insert, on_stage, |_, _| {})
            .await
    }

    /// Same pipeline, plus `(part, total)` before each speech-recognition
    /// upload so a long take can show *2 of 3* instead of a blank spinner.
    pub async fn process_with_progress(
        &self,
        input: DictationInput,
        insert: impl FnOnce(&str) -> Result<()>,
        on_stage: impl Fn(&'static str),
        on_part: impl Fn(u32, u32),
    ) -> Result<DictationOutcome> {
        let started = std::time::Instant::now();
        let id = Uuid::new_v4().to_string();
        let asr = self.asr.as_deref().ok_or_else(|| {
            Error::Config("speech recognition is not available for this session".into())
        })?;
        let vocab = AsrVocabulary::pack(asr, &self.dictionary, &self.prompt_context(&input));
        // A per-app language rule (e.g. a Chinese chat window next to an
        // English editor) overrides the global picker for live sessions only.
        let language_setting = if input.apply_app_rules {
            self.settings
                .dictation
                .language_for_app(input.app_name.as_deref())
        } else {
            self.settings.dictation.language.clone()
        };
        let language = asr
            .capabilities()
            .resolve_language(language_setting.as_deref());
        let asr_start = std::time::Instant::now();
        debug!(
            ?input.mode,
            provider = asr.name(),
            bytes = input.wav.len(),
            hotwords = vocab.hotwords.len(),
            overflow = vocab.overflow.len(),
            "asr start"
        );
        // Providers with a documented upload ceiling get long takes in parts
        // instead of a rejected request; each part keeps the same language and
        // vocabulary, and a transient failure retries only that part.
        let parts = match asr.capabilities().max_audio_bytes {
            Some(max) if input.wav.len() > max => crate::wav::split_wav_chunks(&input.wav, max)?,
            _ => vec![input.wav.clone()],
        };
        let total_parts = parts.len();
        let mut transcripts = Vec::with_capacity(total_parts);
        for (index, audio) in parts.into_iter().enumerate() {
            on_part(index as u32 + 1, total_parts as u32);
            let part = TranscribeRequest {
                audio,
                language: language.clone(),
                hotwords: vocab.hotwords.clone(),
                context: vocab.context.clone(),
            };
            // One quick retry keeps a dropped connection from turning a
            // finished take into a recovery-queue item.
            let transcript = match asr.transcribe(part.clone()).await {
                Ok(transcript) => transcript,
                Err(error) if is_transient(&error) => {
                    debug!(
                        error = %error,
                        part = index + 1,
                        parts = total_parts,
                        "asr failed transiently; retrying once"
                    );
                    tokio::time::sleep(Duration::from_millis(600)).await;
                    asr.transcribe(part).await?
                }
                Err(error) => return Err(error),
            };
            transcripts.push(transcript.text);
        }
        let asr_ms = asr_start.elapsed().as_millis() as u64;
        let text = crate::postprocess::join_transcript_parts(&transcripts);
        self.finish(
            id,
            text.trim().to_string(),
            input,
            started,
            Some(asr_ms),
            insert,
            on_stage,
        )
        .await
    }

    /// Re-run cleanup/translation from a saved transcript without ASR or
    /// insertion side effects. Used by history and pending recovery.
    pub async fn rewrite_raw(
        &self,
        id: String,
        raw_text: String,
        input: DictationInput,
        insert: impl FnOnce(&str) -> Result<()>,
    ) -> Result<DictationOutcome> {
        self.finish(
            id,
            raw_text.trim().to_string(),
            input,
            std::time::Instant::now(),
            None,
            insert,
            |_| {},
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    async fn finish(
        &self,
        id: String,
        raw_text: String,
        input: DictationInput,
        started: std::time::Instant,
        asr_ms: Option<u64>,
        insert: impl FnOnce(&str) -> Result<()>,
        on_stage: impl Fn(&'static str),
    ) -> Result<DictationOutcome> {
        let mode_label = input.mode.as_str().to_string();
        if raw_text.is_empty() || raw_text == EMPTY_SENTINEL {
            return Ok(DictationOutcome {
                id,
                raw_text,
                final_text: String::new(),
                mode: mode_label,
                timings: UiTimings {
                    asr_ms,
                    cleanup_ms: None,
                    total_ms: started.elapsed().as_millis() as u64,
                },
                inserted: false,
                scratch: false,
                warnings: vec!["Nothing heard — try again.".into()],
            });
        }

        // A take that is only "scratch that" / "撤销" takes back the previous
        // insertion without spending an LLM round trip (and without Notes mode
        // wrapping it in a bullet).
        if input.allow_scratch_command
            && matches!(input.mode, Mode::Dictate | Mode::Notes)
            && crate::postprocess::is_scratch_command(&raw_text)
        {
            return self.deliver(
                id,
                raw_text.clone(),
                raw_text,
                input,
                started,
                asr_ms,
                None,
                Vec::new(),
                insert,
                on_stage,
            );
        }

        // A dictation that is only a snippet cue inserts the saved text as is,
        // without an LLM round trip that could reword the cue. Replacements and
        // placeholders still apply, so "today" can insert the date.
        if input.mode == Mode::Dictate {
            if let Some(text) =
                crate::postprocess::whole_snippet(&self.settings.dictation.snippets, &raw_text)
            {
                let replaced = crate::postprocess::apply_replacements(
                    &self.settings.dictation.replacements,
                    text,
                );
                let final_text = crate::postprocess::expand_placeholders(
                    &replaced,
                    &crate::postprocess::PlaceholderValues::now(),
                );
                return self.deliver(
                    id,
                    raw_text,
                    final_text,
                    input,
                    started,
                    asr_ms,
                    None,
                    Vec::new(),
                    insert,
                    on_stage,
                );
            }
        }

        // Spoken punctuation names become real marks before the LLM sees the
        // text, so it copies punctuation instead of deciding what to do with a
        // word like "逗号" (and the raw transcript still keeps the words for
        // the history diff).
        let prompt_text = if self.settings.dictation.spoken_punctuation
            && matches!(input.mode, Mode::Dictate | Mode::Translate | Mode::Notes)
        {
            crate::postprocess::apply_spoken_punctuation(&raw_text)
        } else {
            raw_text.clone()
        };
        let ctx = self.prompt_context(&input);
        let cleanup_start = std::time::Instant::now();
        let (system, user_prefix) = match input.mode {
            Mode::Translate => {
                let target = input
                    .target_language
                    .clone()
                    .unwrap_or_else(|| self.settings.dictation.translate_target.clone());
                prompt::build_translate_prompt(&target, &ctx)
            }
            Mode::EditSelection => prompt::build_edit_prompt(input.app_name.as_deref(), &ctx),
            Mode::Dictate => prompt::build_cleanup_prompt(&self.settings, &ctx),
            Mode::Ask => prompt::build_answer_prompt(&ctx),
            Mode::Notes => prompt::build_notes_prompt(&ctx),
        };
        let mut user = user_prefix;
        user.push_str(&prompt_text);

        // An app rule can opt out of rewriting (IDE, terminal) even when
        // cleanup is enabled globally.
        let skips_cleanup = input.apply_app_rules
            && input.mode == Mode::Dictate
            && self
                .settings
                .dictation
                .skips_cleanup_for_app(input.app_name.as_deref());
        let requires_llm = input.mode != Mode::Dictate;
        let llm = if requires_llm {
            Some(self.llm.as_ref().ok_or_else(|| {
                Error::Config(format!(
                    "{} requires a configured LLM before recording",
                    mode_label
                ))
            })?)
        } else if self.settings.dictation.cleanup_enabled && !skips_cleanup {
            self.llm.as_ref()
        } else {
            None
        };

        let mut warnings: Vec<String> = Vec::new();
        if llm.is_some() {
            on_stage("rewriting");
        }
        let mut cleanup_ms = None;
        let mut final_text = match llm {
            Some(llm) => {
                let request = CleanupRequest {
                    system,
                    user,
                    max_tokens: self.settings.cleanup.max_tokens,
                    temperature: self.settings.cleanup.temperature,
                };
                let mut result = llm.complete(request.clone()).await;
                // Same reasoning as the ASR retry: a momentary hiccup should
                // not cost the take its cleanup (or, for notes/translation,
                // the whole result).
                let transient = result
                    .as_ref()
                    .err()
                    .filter(|error| is_transient(error))
                    .map(ToString::to_string);
                if let Some(error) = transient {
                    debug!(error = %error, "cleanup failed transiently; retrying once");
                    tokio::time::sleep(Duration::from_millis(600)).await;
                    result = llm.complete(request).await;
                }
                cleanup_ms = Some(cleanup_start.elapsed().as_millis() as u64);
                let result = result.map(|text| strip_reasoning(&text));
                match result {
                    Ok(text) if !text.trim().is_empty() && text.trim() != EMPTY_SENTINEL => {
                        text.trim().to_string()
                    }
                    Ok(_) if requires_llm => {
                        return Err(Error::ProviderResponse(
                            "LLM returned an empty rewrite; source text was not inserted".into(),
                        ));
                    }
                    Ok(_) => prompt_text.clone(),
                    Err(error) if requires_llm => return Err(error),
                    Err(error) => {
                        warn!(error = %error, "dictation cleanup failed; using raw transcript");
                        warnings.push(format!(
                            "AI cleanup unavailable ({error}); used the raw transcript"
                        ));
                        prompt_text.clone()
                    }
                }
            }
            None if input.mode == Mode::Dictate
                && self.settings.dictation.cleanup_enabled
                && !skips_cleanup =>
            {
                warnings.push(
                    "AI cleanup is off (no cleanup provider available) — used the raw transcript."
                        .into(),
                );
                prompt_text.clone()
            }
            None => prompt_text.clone(),
        };
        if final_text.is_empty() {
            final_text = prompt_text;
        }
        // An answer is prose the model wrote, not a transcript: voice commands,
        // punctuation normalisation and snippet cues must not rewrite it. Notes
        // are still the user's own words, so the output formatting applies.
        if matches!(input.mode, Mode::Dictate | Mode::Translate | Mode::Notes) {
            // Output formatting can be tuned per app (a chat window wants no
            // final full stop, a document does). History reprocessing has no
            // app, so it always uses the global formatting.
            let formatting = if input.apply_app_rules {
                self.settings
                    .dictation
                    .formatting_for_app(input.app_name.as_deref())
            } else {
                self.settings.dictation.clone()
            };
            final_text = crate::postprocess::format_output(&formatting, &final_text);
        }
        if input.mode == Mode::Dictate {
            final_text =
                crate::postprocess::whole_snippet(&self.settings.dictation.snippets, &final_text)
                    .map(str::to_string)
                    .unwrap_or_else(|| {
                        crate::postprocess::expand_inline_snippets(
                            &self.settings.dictation.snippets,
                            &final_text,
                        )
                    });
        }
        // Deterministic corrections run last so they also see snippet output.
        // Answers and translations are prose the model wrote, not a transcript,
        // so they are left alone.
        if matches!(input.mode, Mode::Dictate | Mode::Notes) {
            final_text = crate::postprocess::apply_replacements(
                &self.settings.dictation.replacements,
                &final_text,
            );
            // {date} / {time} / {datetime} may come from a snippet, a
            // replacement or the user saying it literally; fill them in with
            // the local clock at insertion time.
            final_text = crate::postprocess::expand_placeholders(
                &final_text,
                &crate::postprocess::PlaceholderValues::now(),
            );
        }
        self.deliver(
            id, raw_text, final_text, input, started, asr_ms, cleanup_ms, warnings, insert,
            on_stage,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn deliver(
        &self,
        id: String,
        raw_text: String,
        final_text: String,
        input: DictationInput,
        started: std::time::Instant,
        asr_ms: Option<u64>,
        cleanup_ms: Option<u64>,
        mut warnings: Vec<String>,
        insert: impl FnOnce(&str) -> Result<()>,
        on_stage: impl Fn(&'static str),
    ) -> Result<DictationOutcome> {
        let mode_label = input.mode.as_str().to_string();
        on_stage("needs_delivery");
        // A take that is only "scratch that" types nothing: the host takes back
        // the previous insertion. It is never stored as a dictation either.
        let scratch = input.allow_scratch_command
            && matches!(input.mode, Mode::Dictate | Mode::Notes)
            && crate::postprocess::is_scratch_command(&final_text);
        let inserted = if scratch {
            false
        } else {
            match insert(&final_text) {
                Ok(()) => true,
                // Recovery/reprocessing: stored a "Could not insert text" warning
                // on every recovered entry although nothing went wrong.
                Err(Error::DeliverySkipped) => false,
                Err(error) => {
                    warn!(error = %error, "insertion failed");
                    warnings.push(format!("Could not insert text: {error}"));
                    false
                }
            }
        };
        let total_ms = started.elapsed().as_millis() as u64;
        if !scratch {
            if let Some(history) = &self.history {
                let entry = HistoryEntry {
                    id: id.clone(),
                    created_at_ms: unix_now_ms(),
                    mode: mode_label.clone(),
                    app_name: input.app_name.clone(),
                    raw_text: raw_text.clone(),
                    final_text: final_text.clone(),
                    asr_ms,
                    cleanup_ms,
                    insert_ok: inserted,
                    pinned: false,
                    target_language: input.target_language.clone(),
                    audio_path: input.audio_path.clone(),
                    delivery_status: if inserted { "inserted" } else { "failed" }.into(),
                    warnings_json: serde_json::to_string(&warnings).unwrap_or_else(|_| "[]".into()),
                    source_pending_id: input.source_pending_id.clone(),
                };
                if let Err(error) = history.insert(&entry) {
                    warn!(error = %error, "history save failed");
                    warnings.push("History could not save this dictation.".into());
                }
            }
        }
        Ok(DictationOutcome {
            id,
            raw_text,
            final_text,
            mode: mode_label,
            timings: UiTimings {
                asr_ms,
                cleanup_ms,
                total_ms,
            },
            inserted,
            scratch,
            warnings,
        })
    }

    fn prompt_context(&self, input: &DictationInput) -> PromptContext {
        PromptContext {
            app_name: if self.settings.context.include_app_context {
                input.app_name.clone()
            } else {
                None
            },
            window_title: if self.settings.context.include_app_context {
                input.window_title.clone()
            } else {
                None
            },
            caret_text: if self.settings.context.include_caret_context {
                input.caret_text.clone().map(|text| {
                    let max = self.settings.context.max_caret_chars;
                    text.chars()
                        .rev()
                        .take(max)
                        .collect::<Vec<_>>()
                        .into_iter()
                        .rev()
                        .collect()
                })
            } else {
                None
            },
            selection: input.selection.clone(),
            app_style: self.settings.dictation.tone_for_app(
                input
                    .apply_app_rules
                    .then_some(input.app_name.as_deref())
                    .flatten(),
            ),
            custom_instruction: Some(self.settings.dictation.custom_instruction.clone()),
            notes_template: Some(self.settings.dictation.notes_template.clone()),
            dictionary: self.dictionary.prompt_terms(),
            target_language: input.target_language.clone(),
            preserve_wording: self.settings.dictation.preserve_wording,
            no_list_formatting: self.settings.dictation.no_list_formatting,
        }
    }
}

/// Remove inline chain-of-thought that reasoning models served through
/// OpenAI-compatible gateways prepend to the answer (`<think>…</think>`), so it
/// is never typed into the user's document. An unterminated block means the
/// answer was cut off inside the reasoning: nothing usable remains.
pub fn strip_reasoning(text: &str) -> String {
    const OPEN: &str = "<think>";
    const CLOSE: &str = "</think>";
    let mut rest = text.trim_start();
    loop {
        let lower = rest.to_ascii_lowercase();
        if !lower.starts_with(OPEN) {
            return rest.trim().to_string();
        }
        match lower.find(CLOSE) {
            Some(end) => rest = rest[end + CLOSE.len()..].trim_start(),
            None => return String::new(),
        }
    }
}

/// Failures worth one immediate retry: a dropped connection, a timeout, rate
/// limiting or a provider-side 5xx. Authentication, configuration and invalid
/// response errors are permanent and surface at once.
pub fn is_transient(error: &Error) -> bool {
    match error {
        Error::Network(_) | Error::Timeout(_) => true,
        Error::Provider { status, .. } => *status == 429 || (500..=599).contains(status),
        _ => false,
    }
}

pub fn unix_now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

pub fn prepare_audio(samples: Vec<f32>, in_rate: u32) -> (Vec<u8>, f32) {
    let (trimmed, _) = crate::wav::trim_silence(samples, in_rate, -45.0);
    let resampled = if in_rate != crate::wav::TARGET_SAMPLE_RATE {
        crate::wav::resample(&trimmed, in_rate, crate::wav::TARGET_SAMPLE_RATE)
    } else {
        trimmed
    };
    let peak = crate::wav::peak_dbfs(&resampled);
    (
        crate::wav::encode_wav_mono(&resampled, crate::wav::TARGET_SAMPLE_RATE),
        peak,
    )
}

pub fn ensure_has_audio(peak_dbfs: f32) -> Result<()> {
    if peak_dbfs <= -90.0 {
        return Err(Error::Audio(
            "No sound from the microphone — check the device or permission.".into(),
        ));
    }
    Ok(())
}

/// Microphone level at or below which a tick counts as silence (the capture
/// backend's noise floor).
pub const SILENCE_LEVEL: f32 = 0.003;

/// Hands-free auto-stop: once speech has been heard, a long enough quiet
/// stretch ends the take, so the user does not have to press the hotkey a
/// second time.
#[derive(Debug, Clone)]
pub struct SilenceAutoStop {
    limit: Duration,
    speech: Duration,
    silence: Duration,
}

impl SilenceAutoStop {
    /// This much speech must be heard before the timer arms, so a click or a
    /// cough does not end the take immediately.
    const MIN_SPEECH: Duration = Duration::from_millis(400);

    pub fn new(limit: Duration) -> Self {
        Self {
            limit,
            speech: Duration::ZERO,
            silence: Duration::ZERO,
        }
    }

    /// Feed one microphone tick; returns true when the take should stop.
    pub fn tick(&mut self, level: f32, tick: Duration) -> bool {
        if level <= SILENCE_LEVEL {
            self.silence += tick;
        } else {
            self.speech += tick;
            self.silence = Duration::ZERO;
        }
        self.speech >= Self::MIN_SPEECH && self.silence >= self.limit
    }
}

#[cfg(test)]
mod tests {
    use super::SilenceAutoStop;
    use std::time::Duration;

    const TICK: Duration = Duration::from_millis(50);

    fn ticks(auto: &mut SilenceAutoStop, level: f32, count: usize) -> bool {
        let mut stop = false;
        for _ in 0..count {
            stop = auto.tick(level, TICK) || stop;
        }
        stop
    }

    #[test]
    fn auto_stop_waits_for_speech_then_a_full_pause() {
        let mut auto = SilenceAutoStop::new(Duration::from_secs(3));
        // Quiet from the start: no speech, so the take keeps running.
        assert!(!ticks(&mut auto, 0.0, 200));
        // Half a second of speech arms the timer…
        assert!(!ticks(&mut auto, 0.2, 10));
        // …and a pause shorter than the limit does not stop the take.
        assert!(!ticks(&mut auto, 0.0, 59));
        // Three seconds of silence does.
        assert!(ticks(&mut auto, 0.0, 1));
    }

    #[test]
    fn auto_stop_ignores_a_blip_and_restarts_the_pause_on_speech() {
        let mut auto = SilenceAutoStop::new(Duration::from_secs(2));
        // A single 50ms blip is not speech.
        assert!(!ticks(&mut auto, 0.4, 1));
        assert!(!ticks(&mut auto, 0.0, 100));
        // Real speech, then a pause long enough to stop.
        assert!(!ticks(&mut auto, 0.2, 20));
        assert!(!ticks(&mut auto, 0.0, 38));
        // Anything said during the pause restarts it.
        assert!(!ticks(&mut auto, 0.2, 1));
        assert!(!ticks(&mut auto, 0.0, 38));
        assert!(ticks(&mut auto, 0.0, 2));
    }
}
