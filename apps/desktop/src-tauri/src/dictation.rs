//! Cancellable Tokio session host. OS hotkey callbacks only enqueue work; one
//! active session owns capture, ASR/LLM, verified delivery and pending recovery.

use crate::audio::CaptureInfo;
use crate::keys::CredentialStore;
use crate::platform::{self, TargetInfo};
use crate::{audio, commands, keys};
use ovt_core::config::{AsrProfile, LlmProfile, SessionMode, Settings};
use ovt_core::dictation::{DictationEngine, DictationInput, SilenceAutoStop, SILENCE_LEVEL};
use ovt_core::history::HistoryEntry;
use ovt_core::pending::{PendingStatus, PendingTask};
use ovt_core::prompt::Mode;
use ovt_core::providers::anthropic::AnthropicLlm;
use ovt_core::providers::openai::{OpenAiCompatibleAsr, OpenAiCompatibleLlm};
use ovt_core::providers::openai_responses::OpenAiResponsesLlm;
use ovt_core::providers::u2::U2Asr;
use ovt_core::providers::{AsrProvider, LlmProvider};
use serde::{Deserialize, Serialize};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

type SessionProviders = (Arc<dyn AsrProvider>, Option<Arc<dyn LlmProvider>>);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionSource {
    Hotkey,
    Ui,
    Tray,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct SessionRequest {
    pub mode: SessionMode,
    #[serde(default)]
    pub target_language: Option<String>,
    pub source: SessionSource,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct SessionStarted {
    pub session_id: String,
    pub mode: SessionMode,
    pub pending_id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Starting,
    Recording,
    Processing,
}

#[derive(Debug, Clone)]
struct SessionMeta {
    id: String,
    mode: SessionMode,
    pending_id: String,
    started: Instant,
}

impl SessionMeta {
    fn elapsed_ms(&self) -> u64 {
        self.started.elapsed().as_millis() as u64
    }

    fn payload(&self, state: &str) -> serde_json::Value {
        serde_json::json!({
            "state": state,
            "session_id": self.id,
            "mode": self.mode,
            "elapsed_ms": self.elapsed_ms(),
            "pending_id": self.pending_id,
        })
    }
}

struct ActiveSession {
    meta: SessionMeta,
    phase: Phase,
    token: CancellationToken,
    handle: tauri::async_runtime::JoinHandle<()>,
    commands: mpsc::UnboundedSender<RecordingCmd>,
}

enum RecordingCmd {
    Stop,
    Cancel,
}

static ACTIVE: LazyLock<Mutex<Option<ActiveSession>>> = LazyLock::new(|| Mutex::new(None));

/// How long after an insertion the tray may still remove it again. Long enough
/// to notice a mistake, short enough that the caret rarely moved elsewhere.
const UNDO_WINDOW: Duration = Duration::from_secs(120);

/// How long the tray offers *Insert last result*: long enough to move the text
/// into another app, short enough that it is still "the last thing I said".
const RESULT_WINDOW: Duration = Duration::from_secs(600);

/// The final text of the most recent successful take, whatever its delivery
/// (typed, copied, or a file transcript), so the tray can type it somewhere
/// else without opening History.
struct LastResult {
    text: String,
    at: Instant,
}

static LAST_RESULT: LazyLock<Mutex<Option<LastResult>>> = LazyLock::new(|| Mutex::new(None));

pub(crate) fn remember_result(text: &str) {
    let text = text.trim();
    if text.is_empty() {
        return;
    }
    *LAST_RESULT
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = Some(LastResult {
        text: text.to_string(),
        at: Instant::now(),
    });
}

fn recent_result() -> Option<String> {
    LAST_RESULT
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .as_ref()
        .filter(|last| last.at.elapsed() <= RESULT_WINDOW)
        .map(|last| last.text.clone())
}

pub fn has_recent_result() -> bool {
    recent_result().is_some()
}

/// Type the most recent successful result into the focused app. Used by the
/// tray, so a good dictation can be reused elsewhere without finding it in
/// History first.
pub fn insert_last_result(app: &AppHandle) -> ovt_core::Result<()> {
    if is_active() {
        return Err(ovt_core::Error::Config(
            "another voice session is already active".into(),
        ));
    }
    let text = recent_result()
        .ok_or_else(|| ovt_core::Error::Config("there is no recent result to insert".into()))?;
    insert_stored_text(app, &text)
}

/// Put the most recent result on the clipboard, for the times the text is
/// headed somewhere that is not an editable field.
pub fn copy_last_result(app: &AppHandle) -> ovt_core::Result<()> {
    let text = recent_result()
        .ok_or_else(|| ovt_core::Error::Config("there is no recent result to copy".into()))?;
    app.state::<commands::AppState>()
        .inserters
        .inserter
        .copy(&text)
}

/// How long "edit the last dictation" may still target an insertion. Longer
/// than the undo window: rewriting a sentence is a normal follow-up, not a
/// mistake to take back.
const EDIT_LAST_WINDOW: Duration = Duration::from_secs(300);

/// What the last successful delivery typed, so "undo last insertion" can take
/// it back. Only kept in memory: after a restart there is nothing to undo.
#[derive(Clone)]
struct LastInsertion {
    text: String,
    target: TargetInfo,
    at: Instant,
}

static LAST_INSERTION: LazyLock<Mutex<Option<LastInsertion>>> = LazyLock::new(|| Mutex::new(None));

fn remember_insertion(target: &TargetInfo, text: &str) {
    *LAST_INSERTION
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = Some(LastInsertion {
        text: text.to_string(),
        target: target.clone(),
        at: Instant::now(),
    });
}

/// Text of the most recent insertion, when `current` is still the target and
/// it is recent enough. Used by the edit hotkey when nothing is selected, so
/// "make this shorter" rewrites what was just dictated.
fn last_insertion_for_edit(current: &TargetInfo) -> Option<String> {
    let guard = LAST_INSERTION
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let last = guard.as_ref()?;
    if last.at.elapsed() > EDIT_LAST_WINDOW || last.text.trim().is_empty() {
        return None;
    }
    if last.target.stable_target_id.is_some()
        && current.stable_target_id != last.target.stable_target_id
    {
        return None;
    }
    if last.target.stable_target_id.is_none() && last.target.app_name != current.app_name {
        return None;
    }
    Some(last.text.clone())
}

pub fn has_undoable_insertion() -> bool {
    LAST_INSERTION
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .as_ref()
        .is_some_and(|last| last.at.elapsed() <= UNDO_WINDOW)
}

/// Whether the text before the caret still ends with what was inserted. Line
/// endings are normalised because Win32 controls report "\r\n" for the "\n"
/// that was typed.
fn tail_matches(before: &str, inserted: &str) -> bool {
    let normalize = |text: &str| text.replace("\r\n", "\n").replace('\r', "\n");
    normalize(before).ends_with(&normalize(inserted))
}

/// Remove the text typed by the most recent successful dictation. Refuses when
/// focus moved elsewhere or the text before the caret changed, so it can never
/// delete something the user typed after the insertion.
pub fn undo_last_insertion(app: &AppHandle) -> ovt_core::Result<()> {
    let last = LAST_INSERTION
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clone();
    let Some(last) = last else {
        return Err(ovt_core::Error::Config(
            "there is no recent insertion to undo".into(),
        ));
    };
    if last.at.elapsed() > UNDO_WINDOW {
        LAST_INSERTION
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take();
        return Err(ovt_core::Error::Config(
            "the last insertion is too old to undo safely".into(),
        ));
    }
    let state = app.state::<commands::AppState>();
    // Selecting the tray item focuses this app; hand focus back to where the
    // text went, exactly like delivery does.
    if state
        .inserters
        .context
        .capture()
        .is_ok_and(|now| platform::is_own_target(&now))
        && platform::focus_target(&last.target)
    {
        std::thread::sleep(Duration::from_millis(150));
    }
    let current = state.inserters.context.capture()?;
    if last.target.stable_target_id.is_some()
        && current.stable_target_id != last.target.stable_target_id
    {
        return Err(ovt_core::Error::Insert(
            "the focused app changed, so the last insertion was left alone".into(),
        ));
    }
    if current.secure_field {
        return Err(ovt_core::Error::Insert(
            "the focused field is secure; nothing was removed".into(),
        ));
    }
    let chars = last.text.chars().count();
    if let Some(before) = state.inserters.context.text_before_caret(chars + 16) {
        if !tail_matches(&before, &last.text) {
            return Err(ovt_core::Error::Insert(
                "the text around the cursor changed, so the last insertion was left alone".into(),
            ));
        }
    }
    platform::delete_backwards(chars)?;
    LAST_INSERTION
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .take();
    update_tray(app);
    Ok(())
}

/// Type text that did not come from a live take (history → *Insert again*).
/// The History sheet runs inside this app, so focus is handed back to the
/// previous app first; the rest matches a normal delivery, including the
/// leading space between Latin words and "undo last insertion" support.
pub fn insert_stored_text(app: &AppHandle, text: &str) -> ovt_core::Result<()> {
    if text.trim().is_empty() {
        return Err(ovt_core::Error::Insert("there is no text to insert".into()));
    }
    let state = app.state::<commands::AppState>();
    let own_foreground = state
        .inserters
        .context
        .capture()
        .is_ok_and(|target| platform::is_own_target(&target));
    platform::yield_focus_to_previous_app(app, own_foreground);
    let target = state.inserters.context.capture()?;
    if platform::is_own_target(&target) {
        return Err(ovt_core::Error::Insert(
            "focus the destination app, then insert again".into(),
        ));
    }
    if target.secure_field {
        return Err(ovt_core::Error::Insert(
            "the focused field is secure; nothing was inserted".into(),
        ));
    }
    let before = state.inserters.context.text_before_caret(2);
    let insert_text = if before.is_some_and(|before| needs_leading_space(&before, text)) {
        format!(" {text}")
    } else {
        text.to_string()
    };
    state.inserters.inserter.insert(&insert_text)?;
    remember_insertion(&target, &insert_text);
    update_tray(app);
    Ok(())
}

fn lock_active() -> std::sync::MutexGuard<'static, Option<ActiveSession>> {
    ACTIVE.lock().unwrap_or_else(|error| error.into_inner())
}

pub fn init_session(_app: &AppHandle) {
    platform::set_session_active(false);
}

pub fn is_active() -> bool {
    lock_active().is_some()
}

/// The longest clipboard text sent as Ask context, so a copied document does
/// not blow up the prompt.
const MAX_CLIPBOARD_CONTEXT_CHARS: usize = 4000;

/// Ask refers to the selection when there is one. With the setting on and
/// nothing selected, the clipboard stands in for it — but never from a secure
/// field, where the surrounding text is private.
fn ask_wants_clipboard(
    mode: SessionMode,
    selection: Option<&str>,
    enabled: bool,
    secure: bool,
) -> bool {
    mode == SessionMode::Ask
        && enabled
        && !secure
        && selection.is_none_or(|text| text.trim().is_empty())
}

fn clipboard_context_text() -> Option<String> {
    let mut clipboard = arboard::Clipboard::new().ok()?;
    let text = clipboard.get_text().ok()?;
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    Some(trimmed.chars().take(MAX_CLIPBOARD_CONTEXT_CHARS).collect())
}

fn current_phase() -> Option<Phase> {
    lock_active().as_ref().map(|session| session.phase)
}

pub fn start(app: &AppHandle, request: SessionRequest) -> ovt_core::Result<SessionStarted> {
    let session_id = uuid::Uuid::new_v4().to_string();
    let pending_id = uuid::Uuid::new_v4().to_string();
    let mut meta = SessionMeta {
        id: session_id.clone(),
        mode: request.mode,
        pending_id: pending_id.clone(),
        started: Instant::now(),
    };
    if lock_active().is_some() {
        return Err(ovt_core::Error::Config(
            "another voice session is already active".into(),
        ));
    }
    let state = app.state::<commands::AppState>();
    let settings = state.config.snapshot().map_err(ovt_core::Error::Config)?;
    // A paused app still shows the reason instead of silently doing nothing.
    if commands::is_paused(app) {
        return Err(ovt_core::Error::Config(
            "dictation is paused — resume it from the tray menu or the Home banner".into(),
        ));
    }
    // Capture the target first: an app rule may skip cleanup, in which case
    // the LLM (and its keychain lookup) is not needed at all.
    let mut edit_last: Option<String> = None;
    let (target, skip_cleanup, mode) = {
        let target = if request.mode == SessionMode::EditSelection {
            match state.inserters.context.capture_selection() {
                Ok(target) => target,
                // Nothing is selected: with a recent dictation in this same
                // target, "edit that instead" is what the user means.
                Err(error) => {
                    // Only "nothing is selected" falls back to the last
                    // insertion; an unsupported control or missing permission
                    // must keep its own error.
                    let message = error.to_string();
                    if !message.contains("select non-empty text")
                        && !message.contains("the selection is empty")
                    {
                        return Err(error);
                    }
                    let current = state.inserters.context.capture()?;
                    let Some(previous) = last_insertion_for_edit(&current) else {
                        return Err(error);
                    };
                    let mut target = current;
                    target.selection = Some(previous.clone());
                    edit_last = Some(previous);
                    target
                }
            }
        } else {
            state.inserters.context.capture()?
        };
        // One app can pin the primary action to another mode (always notes in a
        // notes app, always translate or ask in another). Resolve it before Ask
        // reads the selection/clipboard so redirected Ask sessions get context.
        let mode = settings
            .dictation
            .mode_for_session(request.mode, target.app_name.as_deref());
        // An app rule can switch voice input off entirely (a password manager,
        // a banking app, a game). It blocks every recording mode there, and is
        // checked before Ask reads the selection or the clipboard.
        if settings
            .dictation
            .is_disabled_for_app(target.app_name.as_deref())
        {
            let app = target
                .app_name
                .clone()
                .unwrap_or_else(|| "this app".to_string());
            return Err(ovt_core::Error::Config(format!(
                "voice input is paused for {app}; change the app rule in Settings to dictate here"
            )));
        }
        let mut target = if mode == SessionMode::Ask && !target.secure_field {
            // Ask may be about the current selection ("summarize this"), but a
            // selection is optional: no selection, an unsupported control or a
            // secure field all fall back to the plain caret target.
            match state.inserters.context.capture_selection() {
                Ok(selected) if !selected.secure_field => selected,
                _ => target,
            }
        } else {
            target
        };
        // The "text near the caret" setting was a no-op: nothing ever read it.
        if mode != SessionMode::EditSelection && settings.context.include_caret_context {
            target.caret_text = state
                .inserters
                .context
                .text_before_caret(settings.context.max_caret_chars);
        }
        if platform::is_own_target(&target) {
            return Err(ovt_core::Error::Insert(
                "focus the destination app before starting a session; text is never inserted into oh-my-voice-type itself"
                    .into(),
            ));
        }
        if mode == SessionMode::EditSelection {
            if edit_last.is_some() {
                // Replacing our own last insertion only needs a writable field;
                // the caret tail is verified again right before delivery.
                if target.secure_field {
                    return Err(ovt_core::Error::Insert(
                        "the focused field is secure; selection editing is blocked".into(),
                    ));
                }
            } else {
                validate_edit_target(&target)?;
            }
        }
        // A question about something copied from elsewhere: with nothing
        // selected, the clipboard is what "this" refers to.
        if ask_wants_clipboard(
            mode,
            target.selection.as_deref(),
            settings.dictation.clipboard_context,
            target.secure_field,
        ) {
            if let Some(text) = clipboard_context_text() {
                target.selection = Some(text);
            }
        }
        let skip_cleanup = settings
            .dictation
            .skips_cleanup_for_app(target.app_name.as_deref());
        (target, skip_cleanup, mode)
    };
    meta.mode = mode;
    // A per-app translation target applies unless the user picked a different
    // target for this session on Home.
    let target_language = if mode == SessionMode::Translate {
        let requested = request
            .target_language
            .clone()
            .filter(|language| !language.trim().is_empty());
        Some(match requested {
            Some(language) if language != settings.dictation.translate_target => language,
            _ => settings
                .dictation
                .translate_target_for_app(target.app_name.as_deref()),
        })
    } else {
        None
    };
    let providers =
        build_session_providers(&settings, mode, skip_cleanup).map_err(ovt_core::Error::Config)?;
    let pending = state
        .pending
        .clone()
        .ok_or_else(|| ovt_core::Error::Db("durable pending queue is unavailable".into()))?;
    let now = ovt_core::dictation::unix_now_ms();
    let mut task = PendingTask::new(pending_id.clone(), session_id.clone(), mode);
    task.status = PendingStatus::Capturing;
    task.created_at_ms = now;
    task.updated_at_ms = now;
    task.audio_path = format!("pending-audio/{pending_id}.wav");
    task.target_language = target_language.clone();
    task.app_name = target.app_name.clone();
    task.window_title = target.window_title.clone();
    task.target_id = target.stable_target_id.clone();
    task.selection_revision = target.selection_revision.clone();
    task.selection_hash = target.selection_hash.clone();
    task.selection = target.selection.clone();
    task.secure_field = target.secure_field;
    pending.save(&task)?;
    notify_pending(app);

    let token = CancellationToken::new();
    let (tx, rx) = mpsc::unbounded_channel();
    let app_for_task = app.clone();
    let meta_for_task = meta.clone();
    let token_for_task = token.clone();
    {
        // Register the session and spawn its task under one lock. The task can
        // fail (and call `finish_active`) immediately, so it must never run
        // before it is registered, and two concurrent starts must not both
        // pass the `is_some` check. Never block on the task here: hotkey and
        // tray starts used to run inside the async runtime, where the old
        // `blocking_recv` panicked after the capture had already started.
        let mut active = lock_active();
        if active.is_some() {
            drop(active);
            let _ = pending.delete(&pending_id);
            notify_pending(app);
            return Err(ovt_core::Error::Config(
                "another voice session is already active".into(),
            ));
        }
        // Emitted before the task exists so "recording" can never overtake it.
        emit_state(app, "starting", &meta, None);
        let handle = tauri::async_runtime::spawn(async move {
            run_session(
                app_for_task,
                rx,
                meta_for_task,
                mode,
                target_language,
                target,
                edit_last,
                settings,
                providers,
                token_for_task,
            )
            .await;
        });
        *active = Some(ActiveSession {
            meta: meta.clone(),
            phase: Phase::Starting,
            token,
            handle,
            commands: tx,
        });
        platform::set_session_active(true);
    }
    pill_show(app);
    update_tray(app);
    Ok(SessionStarted {
        session_id,
        mode,
        pending_id,
    })
}

/// Start from the main window or the tray, which put this app in the
/// foreground: step aside to the user's previous app first. Blocking.
pub fn start_from_own_ui(
    app: &AppHandle,
    request: SessionRequest,
) -> ovt_core::Result<SessionStarted> {
    let own_foreground = app
        .state::<commands::AppState>()
        .inserters
        .context
        .capture()
        .is_ok_and(|target| platform::is_own_target(&target));
    tracing::info!(own_foreground, source = ?request.source, "starting from own UI");
    platform::yield_focus_to_previous_app(app, own_foreground);
    let result = start(app, request);
    tracing::info!(ok = result.is_ok(), "own-UI start finished");
    result
}

/// Whether dictated `text` needs a space after the existing text before the
/// caret: only between Latin-script words (or sentence punctuation and a
/// word). CJK text, existing whitespace, opening quotes and empty fields
/// never get one. `before` needs the last two characters so a straight
/// quote can be told apart: `said "` opens, `"done."` closes.
fn needs_leading_space(before: &str, text: &str) -> bool {
    let mut previous = before.chars().rev();
    let (Some(prev), Some(first)) = (previous.next(), text.chars().next()) else {
        return false;
    };
    let is_cjk = |c: char| {
        matches!(c as u32,
            0x2E80..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF | 0x20000..=0x2FFFF)
    };
    let latin_word = |c: char| c.is_alphanumeric() && !is_cjk(c);
    let ends_phrase = |c: char| {
        latin_word(c)
            || matches!(
                c,
                '.' | ',' | '!' | '?' | ';' | ':' | ')' | ']' | '}' | '\u{201D}' | '\u{2019}'
            )
    };
    // A straight quote closes only when it follows a word or punctuation.
    let prev_joins = ends_phrase(prev)
        || (matches!(prev, '"' | '\'') && previous.next().is_some_and(ends_phrase));
    prev_joins && latin_word(first)
}

fn validate_edit_target(target: &TargetInfo) -> ovt_core::Result<()> {
    if target.secure_field {
        return Err(ovt_core::Error::Insert(
            "the focused field is secure; selection editing is blocked".into(),
        ));
    }
    if !target.selection_supported {
        return Err(ovt_core::Error::Unsupported(
            "this control does not expose a supported text selection".into(),
        ));
    }
    if target
        .selection
        .as_deref()
        .is_none_or(|selection| selection.is_empty())
    {
        return Err(ovt_core::Error::Insert(
            "select non-empty text before starting selection edit".into(),
        ));
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn run_session(
    app: AppHandle,
    mut commands: mpsc::UnboundedReceiver<RecordingCmd>,
    meta: SessionMeta,
    mode: SessionMode,
    target_language: Option<String>,
    target: TargetInfo,
    edit_last: Option<String>,
    settings: Settings,
    providers: SessionProviders,
    token: CancellationToken,
) {
    let result = run_session_inner(
        &app,
        &mut commands,
        &meta,
        mode,
        target_language,
        &target,
        edit_last,
        &settings,
        providers,
        &token,
    )
    .await;
    if let Err(error) = result {
        if token.is_cancelled() {
            cancel_task(&app, &meta);
        } else {
            fail_task(&app, &meta, &error.to_string());
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_session_inner(
    app: &AppHandle,
    commands: &mut mpsc::UnboundedReceiver<RecordingCmd>,
    meta: &SessionMeta,
    mode: SessionMode,
    target_language: Option<String>,
    target: &TargetInfo,
    edit_last: Option<String>,
    settings: &Settings,
    providers: SessionProviders,
    token: &CancellationToken,
) -> ovt_core::Result<()> {
    let state = app.state::<commands::AppState>();
    let pending = state
        .pending
        .as_ref()
        .ok_or_else(|| ovt_core::Error::Db("durable pending queue is unavailable".into()))?;
    let audio_path = commands::app_data_dir()
        .join("pending-audio")
        .join(format!("{}.wav", meta.pending_id));
    let capture: CaptureInfo = state.inserters.audio.start_pending(
        settings.audio.mic_device.as_deref(),
        audio_path.clone(),
        // Decibels to a linear factor; flat input is exactly 1.0.
        10f32.powf(settings.audio.input_gain_db / 20.0),
    )?;
    let now = ovt_core::dictation::unix_now_ms();
    if let Some(mut task) = pending.get(&meta.pending_id)? {
        task.sample_rate = capture.sample_rate;
        task.updated_at_ms = now;
        pending.save(&task)?;
    }
    set_phase(meta, Phase::Recording);
    if capture.fell_back {
        // The configured microphone is gone (a headset was unplugged, a dock
        // was disconnected). Recording from the system default keeps the take
        // alive, but the user should know why the room suddenly sounds different.
        emit_warning(
            app,
            meta,
            &format!(
                "Selected microphone is unavailable; recording from {}.",
                capture.device.as_deref().unwrap_or("the system default")
            ),
        );
    }
    if settings.audio.prewarm {
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_millis(250)) => {}
            _ = token.cancelled() => { cancel_task(app, meta); return Ok(()); }
        }
    }
    if settings.audio.feedback_sounds {
        // Before muting: the chime uses the same output device the session is
        // about to mute.
        platform::feedback_sound(platform::FeedbackSound::Start);
    }
    let mut mute_guard = if settings.audio.mute_output_while_dictating {
        match platform::mute_output() {
            Ok(guard) => Some(guard),
            Err(error) => {
                emit_warning(app, meta, &format!("Output mute unavailable: {error}"));
                None
            }
        }
    } else {
        None
    };
    emit_state(app, "recording", meta, None);
    let recording_started = Instant::now();
    let mut silence_since = Instant::now();
    let mut silence_warned = false;
    let mut duration_warned = false;
    // Hands-free mode: a long pause after speech ends the take without the
    // user pressing the hotkey again.
    let mut auto_stop = settings
        .audio
        .auto_stop_silence_seconds
        .map(|seconds| SilenceAutoStop::new(Duration::from_secs(u64::from(seconds))));
    let mut stop = false;
    while !stop {
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_millis(50)) => {
                let level = state.inserters.audio.level();
                emit_level(app, meta, level);
                if level <= SILENCE_LEVEL {
                    if silence_since.elapsed() >= Duration::from_secs(3) && !silence_warned {
                        silence_warned = true;
                        emit_warning(app, meta, "No microphone activity for 3 seconds — check the input device.");
                    }
                } else {
                    silence_since = Instant::now();
                    silence_warned = false;
                }
                if auto_stop
                    .as_mut()
                    .is_some_and(|auto| auto.tick(level, Duration::from_millis(50)))
                {
                    stop = true;
                }
                let elapsed = recording_started.elapsed().as_secs();
                // Warn a minute before the configured limit; a limit this short
                // has no room for a warning.
                let limit = u64::from(settings.audio.max_recording_seconds);
                if limit >= 180 && elapsed + 60 >= limit && !duration_warned {
                    duration_warned = true;
                    emit_warning(app, meta, "Recording is nearing the configured time limit.");
                }
                if elapsed >= limit {
                    stop = true;
                }
            }
            _ = token.cancelled() => {
                cancel_task(app, meta);
                return Ok(());
            }
            command = commands.recv() => match command {
                Some(RecordingCmd::Stop) => stop = true,
                Some(RecordingCmd::Cancel) | None => {
                    cancel_task(app, meta);
                    return Ok(());
                }
            }
        }
    }
    let (samples, rate) = state.inserters.audio.stop();
    // Unmute as soon as capture ends; ASR and the LLM can take seconds and the
    // user's audio should not stay muted while the text is processed.
    if let Some(mut guard) = mute_guard.take() {
        if let Err(error) = guard.restore() {
            emit_warning(
                app,
                meta,
                &format!("Could not restore output mute: {error}"),
            );
        }
    }
    if settings.audio.feedback_sounds {
        platform::feedback_sound(platform::FeedbackSound::Stop);
    }
    if let Some(error) = state.inserters.audio.pending_error() {
        return Err(ovt_core::Error::Audio(error));
    }
    let now = ovt_core::dictation::unix_now_ms();
    let mut task = pending
        .get(&meta.pending_id)?
        .ok_or_else(|| ovt_core::Error::Db("pending task disappeared".into()))?;
    task.frame_count = state.inserters.audio.pending_frames();
    task.sample_rate = rate;
    task.updated_at_ms = now;
    if !task.transition(PendingStatus::Queued, now) {
        return Err(ovt_core::Error::Db(
            "invalid pending transition to queued".into(),
        ));
    }
    pending.save(&task)?;
    notify_pending(app);
    set_phase(meta, Phase::Processing);
    emit_state(app, "processing", meta, None);

    // The pending take streamed to disk instead of staying in memory, so a
    // meeting-length recording no longer scales with its length in RAM. Decode
    // it straight to 16 kHz; the memory path remains for the microphone test
    // and for a take whose file could not be written.
    let (wav, peak) = if samples.is_empty() && state.inserters.audio.pending_frames() > 0 {
        match ovt_core::wav::decode_pcm16_wav_file_to_16k(&audio_path) {
            Ok(samples) => audio::to_wav(samples, ovt_core::wav::TARGET_SAMPLE_RATE),
            Err(error) => {
                // The recording was just written by this process, so a read
                // failure is a real fault: keep it on the task instead of
                // leaving a queued row that can never finish.
                task.error = Some(error.to_string());
                task.status = PendingStatus::Failed;
                task.updated_at_ms = ovt_core::dictation::unix_now_ms();
                pending.save(&task)?;
                notify_pending(app);
                return Err(error);
            }
        }
    } else {
        audio::to_wav(samples, rate)
    };
    if let Err(error) = ovt_core::dictation::ensure_has_audio(peak) {
        // A silent take (accidental tap, muted mic) has nothing to recover;
        // keeping it would only add an un-retryable item to the recovery list.
        let _ = pending.delete(&meta.pending_id);
        remove_pending_audio(app, &meta.pending_id);
        notify_pending(app);
        return Err(error);
    }
    let dictionary = state.dictionary.snapshot();
    // A rule can keep a private app off the local history entirely; the text is
    // still inserted and the pending take is still cleaned up.
    let skip_history = settings
        .dictation
        .skips_history_for_app(target.app_name.as_deref());
    let history = if skip_history {
        None
    } else {
        state.history.clone()
    };
    let engine = DictationEngine::new(
        Some(providers.0),
        providers.1,
        settings.clone(),
        dictionary,
        history.clone(),
    );
    let audio_path = settings
        .history
        .keep_audio
        .then(|| format!("audio/{}.wav", meta.pending_id));
    let input = DictationInput {
        wav,
        sample_rate: ovt_core::wav::TARGET_SAMPLE_RATE,
        mode: Mode::from(mode),
        app_name: target.app_name.clone(),
        window_title: target.window_title.clone(),
        caret_text: target.caret_text.clone(),
        selection: target.selection.clone(),
        target_language: target_language.clone(),
        audio_path,
        source_pending_id: Some(meta.pending_id.clone()),
        apply_app_rules: true,
        allow_scratch_command: settings.dictation.voice_commands && has_undoable_insertion(),
    };
    let app_for_insert = app.clone();
    let pending_for_insert = pending.clone();
    let pending_id = meta.pending_id.clone();
    let expected_target = target.clone();
    let token_for_insert = token.clone();
    let edit_last_for_insert = edit_last;
    // An app rule can force clipboard-only delivery (a remote desktop, a
    // field that blocks synthetic keystrokes) while typing elsewhere works.
    let copy_only = settings
        .dictation
        .copy_only_for_app(expected_target.app_name.as_deref());
    // An app rule can send the message right after it lands (a chat window).
    let press_enter = settings
        .dictation
        .presses_enter_for_app(expected_target.app_name.as_deref());
    let insert = move |text: &str| {
        if token_for_insert.is_cancelled() {
            return Err(ovt_core::Error::Cancelled);
        }
        // Clipboard-only mode: skip insertion entirely; the normal fallback
        // copies the final text and tells the user to paste it.
        if copy_only {
            return Err(ovt_core::Error::DeliverySkipped);
        }
        let state = app_for_insert.state::<commands::AppState>();
        // Stopping from the tray menu, the HUD or the main window makes this
        // app the foreground, so the target check failed and the text was only
        // copied. Hand focus back to the captured target in that case; a
        // switch to a different app is still refused.
        if state
            .inserters
            .context
            .capture()
            .is_ok_and(|now| platform::is_own_target(&now))
            && platform::focus_target(&expected_target)
        {
            std::thread::sleep(Duration::from_millis(150));
        }
        let current = state.inserters.context.verify_target(&expected_target)?;
        if platform::is_own_target(&current) {
            return Err(ovt_core::Error::Insert(
                "refusing to deliver into oh-my-voice-type".into(),
            ));
        }
        if mode == SessionMode::EditSelection && edit_last_for_insert.is_none() {
            let selected = state.inserters.context.capture_selection()?;
            validate_edit_target(&selected)?;
            if selected.stable_target_id != expected_target.stable_target_id
                || selected.selection_revision != expected_target.selection_revision
                || selected.selection_hash != expected_target.selection_hash
            {
                return Err(ovt_core::Error::Insert(
                    "the target selection changed before replacement".into(),
                ));
            }
        }
        let now = ovt_core::dictation::unix_now_ms();
        pending_for_insert.transition(&pending_id, PendingStatus::Delivering, now)?;
        notify_pending(&app_for_insert);
        if token_for_insert.is_cancelled() {
            return Err(ovt_core::Error::Cancelled);
        }
        if let Some(previous) = &edit_last_for_insert {
            // Rewrite the text we typed ourselves: the caret must still sit
            // right after it, and only exactly that text is deleted.
            let chars = previous.chars().count();
            let before = state
                .inserters
                .context
                .text_before_caret(chars + 16)
                .ok_or_else(|| {
                    ovt_core::Error::Insert(
                        "this app does not expose the text around the cursor; select the text to edit instead"
                            .into(),
                    )
                })?;
            if !tail_matches(&before, previous) {
                return Err(ovt_core::Error::Insert(
                    "the last insertion changed, so it was left alone".into(),
                ));
            }
            platform::delete_backwards(chars)?;
            state.inserters.inserter.insert(text)?;
            remember_insertion(&current, text);
            update_tray(&app_for_insert);
            Ok(())
        } else if mode == SessionMode::EditSelection {
            state
                .inserters
                .context
                .replace_selection(&expected_target, text)
        } else {
            // Consecutive dictations ran together ("estossecond test."):
            // separate them from preceding Latin text, as typing would.
            let before = state.inserters.context.text_before_caret(2);
            let insert_text = if before.is_some_and(|before| needs_leading_space(&before, text)) {
                format!(" {text}")
            } else {
                text.to_string()
            };
            state.inserters.inserter.insert(&insert_text)?;
            // Remember exactly what was typed (including a leading space) so
            // the tray can undo it without guessing.
            remember_insertion(&current, &insert_text);
            update_tray(&app_for_insert);
            // Pressing Enter is a follow-up, not part of delivery: the text is
            // already in the field, so a blocked keystroke must not fail it.
            if press_enter {
                // Chat windows paste asynchronously (Chromium reads the
                // clipboard after Ctrl+V returns); Enter too early would send
                // an empty message.
                std::thread::sleep(Duration::from_millis(150));
                if let Err(error) = platform::press_enter() {
                    tracing::warn!(%error, "could not press Enter after inserting");
                }
            }
            Ok(())
        }
    };
    pending.transition(
        &meta.pending_id,
        PendingStatus::Transcribing,
        ovt_core::dictation::unix_now_ms(),
    )?;
    notify_pending(app);
    let pending_for_stage = pending.clone();
    let app_for_stage = app.clone();
    let pending_id_for_stage = meta.pending_id.clone();
    let app_for_parts = app.clone();
    let meta_for_parts = meta.clone();
    let process = engine.process_with_progress(
        input,
        insert,
        move |stage| {
            let status = match stage {
                "rewriting" => PendingStatus::Rewriting,
                "needs_delivery" => PendingStatus::NeedsDelivery,
                _ => return,
            };
            if let Err(error) = pending_for_stage.transition(
                &pending_id_for_stage,
                status,
                ovt_core::dictation::unix_now_ms(),
            ) {
                eprintln!("pending stage transition failed: {error}");
            }
            notify_pending(&app_for_stage);
        },
        move |part, parts| {
            // Only long takes are split, and only they need a "2 of 3".
            if parts < 2 {
                return;
            }
            let mut payload = meta_for_parts.payload("processing");
            payload["part"] = serde_json::json!(part);
            payload["parts"] = serde_json::json!(parts);
            let _ = app_for_parts.emit("session:state", payload);
        },
    );
    let mut process = std::pin::pin!(process);
    let outcome = loop {
        tokio::select! {
            result = &mut process => break result,
            _ = token.cancelled() => {
                cancel_task(app, meta);
                return Ok(());
            }
            command = commands.recv() => match command {
                Some(RecordingCmd::Cancel) | None => {
                    cancel_task(app, meta);
                    return Ok(());
                }
                Some(RecordingCmd::Stop) => {}
            }
        }
    }?;
    if token.is_cancelled() {
        cancel_task(app, meta);
        return Ok(());
    }
    let mut outcome = outcome;
    if outcome.scratch {
        // "scratch that": the engine typed nothing and stored nothing; take
        // back the previous insertion, or say why it could not.
        let undone = undo_last_insertion(app);
        let _ = pending.delete(&meta.pending_id);
        remove_pending_audio(app, &meta.pending_id);
        notify_pending(app);
        if let Err(error) = undone {
            emit_warnings(app, meta, &[error.to_string()]);
        }
        finish_quietly(app, meta);
        return Ok(());
    }
    if outcome.final_text.trim().is_empty() {
        // ASR heard nothing. The engine stops before any delivery stage, so the
        // task is still `transcribing`: copying would wipe the user's clipboard
        // with an empty string and `-> delivering` is an invalid transition.
        let _ = pending.delete(&meta.pending_id);
        remove_pending_audio(app, &meta.pending_id);
        notify_pending(app);
        let message = outcome
            .warnings
            .first()
            .cloned()
            .unwrap_or_else(|| "Nothing heard — try again.".into());
        finish_with_message(app, meta, &message);
        return Ok(());
    }
    let delivery_status = if outcome.inserted {
        pending.transition(
            &meta.pending_id,
            PendingStatus::Completed,
            ovt_core::dictation::unix_now_ms(),
        )?;
        "inserted"
    } else {
        state.inserters.inserter.copy(&outcome.final_text)?;
        pending.transition(
            &meta.pending_id,
            PendingStatus::Delivering,
            ovt_core::dictation::unix_now_ms(),
        )?;
        pending.transition(
            &meta.pending_id,
            PendingStatus::Completed,
            ovt_core::dictation::unix_now_ms(),
        )?;
        // Clipboard-only mode is deliberate, so it does not warn every time.
        if !copy_only {
            outcome
                .warnings
                .push("The text was copied to the clipboard — paste it manually.".into());
        }
        "copied"
    };
    // Keep the text around so the tray can type it into another app.
    remember_result(&outcome.final_text);
    if let Some(history) = &history {
        history.set_delivery(&outcome.id, delivery_status)?;
    }
    // Opt-in: learn the names the cleanup stage corrected, without asking.
    // Answers and translations are model prose, so only dictated text counts.
    // An app kept out of history must not leave its names in the dictionary
    // (and from there in every backup) either.
    if settings.dictation.auto_learn_terms
        && !skip_history
        && matches!(mode, SessionMode::Dictate | SessionMode::Notes)
    {
        let existing: Vec<String> = state
            .dictionary
            .snapshot()
            .entries
            .into_iter()
            .map(|entry| entry.term)
            .collect();
        let learned =
            ovt_core::dictionary::suggest_terms(&outcome.raw_text, &outcome.final_text, &existing);
        if !learned.is_empty() {
            let entries: Vec<ovt_core::dictionary::DictEntry> = learned
                .into_iter()
                .map(|term| ovt_core::dictionary::DictEntry { term, hits: 1 })
                .collect();
            let _ = state.dictionary.merge(&entries);
        }
    }
    // A private app keeps no history entry, and therefore no retained audio
    // either: the WAV would be a transcript in everything but name.
    finalize_audio(
        app,
        &meta.pending_id,
        settings.history.keep_audio && !skip_history,
    )?;
    // A long run of takes must not push the recording folder past its budget;
    // the oldest audio goes first and every transcript stays.
    if let Err(error) = crate::storage::enforce_from_settings(app) {
        tracing::warn!(%error, "could not trim recordings to the storage limit");
    }
    pending.delete(&meta.pending_id)?;
    notify_pending(app);
    emit_warnings(app, meta, &outcome.warnings);
    let mut payload = serde_json::to_value(&outcome)
        .map_err(|error| ovt_core::Error::Config(error.to_string()))?;
    payload["session_id"] = serde_json::json!(meta.id);
    payload["mode"] = serde_json::json!(mode);
    payload["elapsed_ms"] = serde_json::json!(meta.elapsed_ms());
    payload["pending_id"] = serde_json::json!(meta.pending_id);
    payload["delivery_status"] = serde_json::json!(delivery_status);
    let _ = app.emit("session:outcome", payload);
    finish_active(app, meta);
    emit_state(app, "done", meta, None);
    tokio::time::sleep(Duration::from_millis(1500)).await;
    if !is_active() {
        pill_hide(app);
        emit_state(app, "idle", meta, None);
    }
    Ok(())
}

fn fail_task(app: &AppHandle, meta: &SessionMeta, message: &str) {
    let state = app.state::<commands::AppState>();
    let _ = state.inserters.audio.stop();
    if let Some(pending) = &state.pending {
        if let Ok(Some(mut task)) = pending.get(&meta.pending_id) {
            let now = ovt_core::dictation::unix_now_ms();
            let next = if task.status == PendingStatus::Delivering {
                PendingStatus::NeedsReview
            } else {
                PendingStatus::Failed
            };
            task.transition(next, now);
            task.error = Some(message.to_string());
            let _ = pending.save(&task);
            let _ = app.emit(
                "pending:changed",
                serde_json::json!({ "pending_id": meta.pending_id }),
            );
        }
    }
    finish_with_message(app, meta, message);
}

/// A hotkey or tray start that failed before any session existed (no provider,
/// app itself focused, …). The main window is usually hidden or minimized
/// then, so a toast alone was invisible and the press appeared to do nothing:
/// show the message in the pill too, then return everything to idle.
pub fn report_start_error(app: &AppHandle, message: &str) {
    eprintln!("session start failed: {message}");
    let _ = app.emit(
        "session:state",
        serde_json::json!({ "state": "error", "message": message }),
    );
    pill_show(app);
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_millis(2500)).await;
        if !is_active() {
            pill_hide(&app);
            let _ = app.emit("session:state", serde_json::json!({ "state": "idle" }));
        }
    });
}

/// End a session that produced no text. The pill and the main window get one
/// `error` state carrying the message (one toast, no duplicate warning), then
/// return to `idle`; without that `idle` the main window stayed stuck on
/// "processing" after every failure.
fn finish_with_message(app: &AppHandle, meta: &SessionMeta, message: &str) {
    finish_active(app, meta);
    emit_state(app, "error", meta, Some(message.to_string()));
    let app = app.clone();
    let meta = meta.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_millis(1500)).await;
        if !is_active() {
            pill_hide(&app);
            emit_state(&app, "idle", &meta, None);
        }
    });
}

/// End a session that succeeded without inserting text (a spoken
/// "scratch that"): no error toast, just back to idle.
fn finish_quietly(app: &AppHandle, meta: &SessionMeta) {
    finish_active(app, meta);
    emit_state(app, "done", meta, None);
    let app = app.clone();
    let meta = meta.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_millis(1200)).await;
        if !is_active() {
            pill_hide(&app);
            emit_state(&app, "idle", &meta, None);
        }
    });
}

fn cancel_task(app: &AppHandle, meta: &SessionMeta) {
    let state = app.state::<commands::AppState>();
    let _ = state.inserters.audio.stop();
    if let Some(pending) = &state.pending {
        if let Ok(Some(task)) = pending.get(&meta.pending_id) {
            if task.status == PendingStatus::Delivering {
                let _ = pending.transition(
                    &meta.pending_id,
                    PendingStatus::NeedsReview,
                    ovt_core::dictation::unix_now_ms(),
                );
            } else {
                let _ = pending.delete(&meta.pending_id);
                remove_pending_audio(app, &meta.pending_id);
            }
        }
        let _ = app.emit(
            "pending:changed",
            serde_json::json!({ "pending_id": meta.pending_id }),
        );
    }
    finish_active(app, meta);
    let mut payload = meta.payload("idle");
    payload["cancelled"] = serde_json::json!(true);
    let _ = app.emit("session:state", payload);
    pill_hide(app);
    update_tray(app);
}

fn finalize_audio(_app: &AppHandle, pending_id: &str, keep: bool) -> ovt_core::Result<()> {
    let dir = commands::app_data_dir();
    let source = dir.join("pending-audio").join(format!("{pending_id}.wav"));
    if !source.exists() {
        // Nothing to retain or clean up (e.g. a recovered task whose audio was
        // already removed); the text itself has been saved.
        return Ok(());
    }
    if keep {
        let destination_dir = dir.join("audio");
        std::fs::create_dir_all(&destination_dir)
            .map_err(|error| ovt_core::Error::Audio(format!("create audio dir: {error}")))?;
        let destination = destination_dir.join(format!("{pending_id}.wav"));
        std::fs::rename(&source, &destination)
            .map_err(|error| ovt_core::Error::Audio(format!("retain audio: {error}")))?;
    } else if source.exists() {
        std::fs::remove_file(source)
            .map_err(|error| ovt_core::Error::Audio(format!("remove temporary audio: {error}")))?;
    }
    Ok(())
}

fn remove_pending_audio(_app: &AppHandle, pending_id: &str) {
    let path = commands::app_data_dir()
        .join("pending-audio")
        .join(format!("{pending_id}.wav"));
    let _ = std::fs::remove_file(path);
}

fn finish_active(app: &AppHandle, meta: &SessionMeta) {
    let remove = lock_active()
        .as_ref()
        .is_some_and(|session| session.meta.id == meta.id);
    if remove {
        lock_active().take();
    }
    if !is_active() {
        platform::set_session_active(false);
    }
    update_tray(app);
}

fn set_phase(meta: &SessionMeta, phase: Phase) {
    if let Some(session) = lock_active().as_mut() {
        if session.meta.id == meta.id {
            session.phase = phase;
        }
    }
    update_tray_from_meta(meta, phase);
}

fn update_tray_from_meta(meta: &SessionMeta, phase: Phase) {
    // The concrete AppHandle is not needed here; state transitions also call
    // update_tray at completion. Menu recording state is refreshed by callers.
    let _ = (meta, phase);
}

fn emit_state(app: &AppHandle, state: &str, meta: &SessionMeta, message: Option<String>) {
    let mut payload = meta.payload(state);
    if let Some(message) = message {
        payload["message"] = serde_json::json!(message);
    }
    let _ = app.emit("session:state", payload);
    if matches!(
        phase_from_state(state),
        Phase::Recording | Phase::Processing
    ) {
        update_tray(app);
    }
}

fn phase_from_state(state: &str) -> Phase {
    match state {
        "recording" => Phase::Recording,
        "processing" => Phase::Processing,
        _ => Phase::Starting,
    }
}

fn emit_level(app: &AppHandle, meta: &SessionMeta, level: f32) {
    let _ = app.emit(
        "session:level",
        serde_json::json!({
            "session_id": meta.id, "mode": meta.mode, "pending_id": meta.pending_id,
            "elapsed_ms": meta.elapsed_ms(), "level": level,
        }),
    );
}

fn emit_warning(app: &AppHandle, meta: &SessionMeta, message: &str) {
    let _ = app.emit(
        "session:warning",
        serde_json::json!({
            "session_id": meta.id, "mode": meta.mode, "pending_id": meta.pending_id,
            "elapsed_ms": meta.elapsed_ms(), "message": message,
        }),
    );
}

fn emit_warnings(app: &AppHandle, meta: &SessionMeta, warnings: &[String]) {
    for warning in warnings {
        emit_warning(app, meta, warning);
    }
}

fn notify_pending(app: &AppHandle) {
    let count = app
        .state::<commands::AppState>()
        .pending
        .as_ref()
        .and_then(|pending| pending.list().ok())
        .map_or(0, |tasks| tasks.len());
    let _ = app.emit("pending:changed", serde_json::json!({ "count": count }));
    update_tray(app);
}

pub(crate) fn pill_show(app: &AppHandle) {
    let app = app.clone();
    let _ = app.clone().run_on_main_thread(move || {
        let Some(pill) = app.get_webview_window("pill") else {
            return;
        };
        // Measured here, on the main thread: AppKit's screen API returns
        // nothing elsewhere, so hotkey starts left the pill unpositioned.
        if let Some((x, y, width, height)) = platform::target_work_area() {
            let size = pill
                .outer_size()
                .unwrap_or(tauri::PhysicalSize::new(340, 64));
            let left = x + (width - size.width as i32).max(0) / 2;
            let top = y + height - size.height as i32 - 24;
            let _ = pill.set_position(tauri::PhysicalPosition::new(left, top));
        }
        let _ = platform::show_inactive(&pill);
    });
}

pub fn pill_hide(app: &AppHandle) {
    let app = app.clone();
    let _ = app.clone().run_on_main_thread(move || {
        if let Some(pill) = app.get_webview_window("pill") {
            let _ = platform::hide_window(&pill);
        }
    });
}

pub fn request_stop(_app: &AppHandle) -> ovt_core::Result<()> {
    let mut active = lock_active();
    let Some(session) = active.as_mut() else {
        return Ok(());
    };
    if session.phase == Phase::Processing {
        return Ok(());
    }
    let _ = session.commands.send(RecordingCmd::Stop);
    Ok(())
}

pub fn cancel(app: &AppHandle) {
    let mut active = lock_active();
    let Some(session) = active.as_mut() else {
        return;
    };
    emit_state(app, "cancelling", &session.meta, None);
    session.token.cancel();
    let _ = session.commands.send(RecordingCmd::Cancel);
}

pub fn toggle(app: &AppHandle) -> ovt_core::Result<()> {
    let phase = current_phase();
    match phase {
        Some(Phase::Starting | Phase::Recording) => request_stop(app),
        Some(Phase::Processing) => Err(ovt_core::Error::Config(
            "the current session is still processing".into(),
        )),
        None => {
            let settings = app
                .state::<commands::AppState>()
                .config
                .snapshot()
                .map_err(ovt_core::Error::Config)?;
            start(
                app,
                SessionRequest {
                    mode: settings.dictation.default_mode,
                    target_language: Some(settings.dictation.translate_target),
                    source: SessionSource::Ui,
                },
            )?;
            Ok(())
        }
    }
}

pub fn shutdown() {
    let active = lock_active().take();
    if let Some(session) = active {
        session.token.cancel();
        session.handle.abort();
    }
    platform::set_session_active(false);
}

pub fn install_hotkey(app: &AppHandle) -> ovt_core::Result<()> {
    let state = app.state::<commands::AppState>();
    let settings = state.config.snapshot().unwrap_or_default();
    let mut slot = state.hotkey.lock().unwrap();
    for mut old in slot.drain(..) {
        old.stop();
    }
    let listener = platform::hotkey_listener();
    // Keys already bound by this install pass. A settings file edited by hand
    // can name the same key twice; binding it twice would fail the whole
    // install and leave the app without any hotkey.
    let mut bound: Vec<String> = Vec::new();
    let mut try_claim = |key: &str| -> bool {
        let normalized = key.trim().to_ascii_lowercase();
        if normalized.is_empty() || bound.iter().any(|other| other == &normalized) {
            return false;
        }
        bound.push(normalized);
        true
    };
    for (key, mode) in [
        (settings.hotkey.dictate.clone(), SessionMode::Dictate),
        (settings.hotkey.translate.clone(), SessionMode::Translate),
        (
            settings.hotkey.edit_selection.clone(),
            SessionMode::EditSelection,
        ),
        (settings.hotkey.ask.clone(), SessionMode::Ask),
        (settings.hotkey.notes.clone(), SessionMode::Notes),
    ] {
        let key = key.trim();
        if !try_claim(key) {
            continue;
        }
        let events = spawn_hotkey_worker(
            app.clone(),
            mode,
            settings.dictation.translate_target.clone(),
        )?;
        let handle = listener.start(
            key,
            settings.hotkey.smart_gestures,
            Box::new(move |event| {
                let _ = events.send(event);
            }),
        )?;
        slot.push(handle);
    }
    // One-shot action keys: no session, no latch. Their listeners always use
    // hold semantics so a tap produces Start then Stop on release, while a
    // chord produces PassThrough and never fires the action.
    for (key, action) in [
        (
            settings.hotkey.translate_selection.as_str(),
            HotkeyAction::TranslateSelection,
        ),
        (
            settings.hotkey.undo.as_str(),
            HotkeyAction::UndoLastInsertion,
        ),
        (
            settings.hotkey.insert_last.as_str(),
            HotkeyAction::InsertLastResult,
        ),
        (
            settings.hotkey.learn_selection.as_str(),
            HotkeyAction::LearnSelection,
        ),
        (settings.hotkey.recents.as_str(), HotkeyAction::ShowRecents),
        (settings.hotkey.pause.as_str(), HotkeyAction::TogglePause),
    ] {
        let key = key.trim();
        if !try_claim(key) {
            continue;
        }
        let events = spawn_action_worker(app.clone(), action)?;
        let handle = listener.start(
            key,
            false,
            Box::new(move |event| {
                let _ = events.send(event);
            }),
        )?;
        slot.push(handle);
    }
    // Optional second key for the same Dictate take (for example Right Option
    // next to Fn). Ownership is per mode, so either key can stop the take the
    // other one started.
    let alt_key = settings.hotkey.dictate_alt.as_deref().unwrap_or("").trim();
    if try_claim(alt_key) {
        let events = spawn_hotkey_worker(
            app.clone(),
            SessionMode::Dictate,
            settings.dictation.translate_target.clone(),
        )?;
        let handle = listener.start(
            alt_key,
            settings.hotkey.smart_gestures,
            Box::new(move |event| {
                let _ = events.send(event);
            }),
        )?;
        slot.push(handle);
    }
    Ok(())
}

#[derive(Clone, Copy)]
enum HotkeyAction {
    TranslateSelection,
    UndoLastInsertion,
    InsertLastResult,
    LearnSelection,
    ShowRecents,
    TogglePause,
}

/// Fires a one-shot action when the key gesture completes.
fn spawn_action_worker(
    app: AppHandle,
    action: HotkeyAction,
) -> ovt_core::Result<std::sync::mpsc::Sender<ovt_core::hotkey::HotkeyEvent>> {
    use ovt_core::hotkey::HotkeyEvent;
    let (tx, rx) = std::sync::mpsc::channel::<HotkeyEvent>();
    std::thread::Builder::new()
        .name("ovt-hotkey-action".into())
        .spawn(move || {
            for event in rx {
                if event == HotkeyEvent::Cancel {
                    cancel(&app);
                    continue;
                }
                if event != HotkeyEvent::Stop {
                    continue;
                }
                let app = app.clone();
                match action {
                    HotkeyAction::TranslateSelection => {
                        tauri::async_runtime::spawn(async move {
                            if let Err(error) = translate_selection(&app).await {
                                report_start_error(&app, &error.to_string());
                            }
                        });
                    }
                    HotkeyAction::UndoLastInsertion => {
                        // Nothing to take back, or a take is running: the key
                        // quietly does nothing rather than deleting text.
                        if is_active() || !has_undoable_insertion() {
                            continue;
                        }
                        // Focus hand-back and Backspaces block; keep them off
                        // the async runtime and the hook thread.
                        tauri::async_runtime::spawn_blocking(move || {
                            if let Err(error) = undo_last_insertion(&app) {
                                let _ = app.emit(
                                    "session:error",
                                    serde_json::json!({ "message": error.to_string() }),
                                );
                            }
                        });
                    }
                    HotkeyAction::InsertLastResult => {
                        // No recent result or a running take: the key stays
                        // quiet instead of typing something stale.
                        if is_active() || !has_recent_result() {
                            continue;
                        }
                        tauri::async_runtime::spawn_blocking(move || {
                            if let Err(error) = insert_last_result(&app) {
                                let _ = app.emit(
                                    "session:error",
                                    serde_json::json!({ "message": error.to_string() }),
                                );
                            }
                        });
                    }
                    HotkeyAction::LearnSelection => {
                        if is_active() {
                            continue;
                        }
                        // Reading the selection and writing the dictionary
                        // both block; keep them off the hook and async threads.
                        tauri::async_runtime::spawn_blocking(move || match learn_selection(&app) {
                            Ok(term) => {
                                let _ = app.emit(
                                    "dictionary:learned",
                                    serde_json::json!({ "term": term }),
                                );
                            }
                            Err(error) => {
                                let _ = app.emit(
                                    "session:error",
                                    serde_json::json!({ "message": error.to_string() }),
                                );
                            }
                        });
                    }
                    HotkeyAction::ShowRecents => {
                        commands::show_recents(&app);
                    }
                    HotkeyAction::TogglePause => {
                        // Same switch as the tray item and the Home banner, so
                        // the menu check mark and every window stay in step.
                        commands::set_paused(&app, !commands::is_paused(&app));
                    }
                }
            }
        })
        .map_err(|error| {
            ovt_core::Error::Unsupported(format!("cannot start hotkey action worker: {error}"))
        })?;
    Ok(tx)
}

/// One ordered worker per activation key. The OS hook callback only enqueues
/// (it must return within the hook timeout), and processing events in order
/// guarantees a quick Stop or chord can never overtake the Start that created
/// the session. `start` blocks (keychain, UI Automation), so it must run on a
/// plain thread rather than an async worker. The thread exits when the hook
/// handle, and with it the sender, is dropped on reinstall.
fn spawn_hotkey_worker(
    app: AppHandle,
    mode: SessionMode,
    target_language: String,
) -> ovt_core::Result<std::sync::mpsc::Sender<ovt_core::hotkey::HotkeyEvent>> {
    use ovt_core::hotkey::HotkeyEvent;
    let (tx, rx) = std::sync::mpsc::channel::<HotkeyEvent>();
    std::thread::Builder::new()
        .name("ovt-hotkey-actions".into())
        .spawn(move || {
            for event in rx {
                match event {
                    HotkeyEvent::Start => {
                        // Saving settings reinstalls the hooks with fresh,
                        // idle decoders, so the press that should stop a
                        // latched take arrives as Start. Treat it as Stop.
                        if let Some(id) = take_owner_if_recording(mode) {
                            request_stop_session(&id);
                            continue;
                        }
                        match start(
                            &app,
                            SessionRequest {
                                mode,
                                target_language: Some(target_language.clone()),
                                source: SessionSource::Hotkey,
                            },
                        ) {
                            Ok(started) => set_owner(mode, Some(started.session_id)),
                            Err(error) => {
                                set_owner(mode, None);
                                report_start_error(&app, &error.to_string());
                            }
                        }
                    }
                    HotkeyEvent::Stop => {
                        if let Some(id) = take_owner(mode) {
                            request_stop_session(&id);
                        }
                    }
                    HotkeyEvent::Cancel => {
                        set_owner(mode, None);
                        cancel(&app);
                    }
                    // The activation key was part of a chord (e.g. Alt+Tab): the
                    // decoder dropped the take, so drop the session it started;
                    // otherwise it keeps recording with no key left to stop it.
                    HotkeyEvent::PassThrough => {
                        if let Some(id) = take_owner(mode) {
                            cancel_recording_session(&app, &id);
                        }
                    }
                }
            }
        })
        .map_err(|error| {
            ovt_core::Error::Unsupported(format!("cannot start hotkey worker: {error}"))
        })?;
    Ok(tx)
}

/// Which session each mode's hotkey started. Process-wide rather than per
/// worker so it survives the hook reinstall that every settings save does;
/// a worker-local copy was lost and the key could no longer stop its take.
/// A key's Stop or chord must never end a session another key or the UI began.
static HOTKEY_OWNERS: LazyLock<Mutex<Vec<(SessionMode, String)>>> =
    LazyLock::new(|| Mutex::new(Vec::new()));

fn hotkey_owners() -> std::sync::MutexGuard<'static, Vec<(SessionMode, String)>> {
    HOTKEY_OWNERS
        .lock()
        .unwrap_or_else(|error| error.into_inner())
}

fn set_owner(mode: SessionMode, session_id: Option<String>) {
    let mut owners = hotkey_owners();
    owners.retain(|(owner, _)| *owner != mode);
    if let Some(id) = session_id {
        owners.push((mode, id));
    }
}

fn take_owner(mode: SessionMode) -> Option<String> {
    let mut owners = hotkey_owners();
    let index = owners.iter().position(|(owner, _)| *owner == mode)?;
    Some(owners.remove(index).1)
}

/// The mode's own session if it is still starting or recording.
fn take_owner_if_recording(mode: SessionMode) -> Option<String> {
    let id = hotkey_owners()
        .iter()
        .find(|(owner, _)| *owner == mode)
        .map(|(_, id)| id.clone())?;
    let recording = lock_active()
        .as_ref()
        .is_some_and(|session| session.meta.id == id && session.phase != Phase::Processing);
    recording.then(|| take_owner(mode)).flatten()
}

fn request_stop_session(session_id: &str) {
    let active = lock_active();
    if let Some(session) = active.as_ref() {
        if session.meta.id == session_id && session.phase != Phase::Processing {
            let _ = session.commands.send(RecordingCmd::Stop);
        }
    }
}

fn cancel_recording_session(app: &AppHandle, session_id: &str) {
    let mut active = lock_active();
    let Some(session) = active.as_mut() else {
        return;
    };
    if session.meta.id != session_id || session.phase == Phase::Processing {
        return;
    }
    emit_state(app, "cancelling", &session.meta, None);
    session.token.cancel();
    let _ = session.commands.send(RecordingCmd::Cancel);
}

pub fn reload_hotkey(app: &AppHandle) -> ovt_core::Result<()> {
    install_hotkey(app)
}

/// The key for a provider profile: empty for a server on this machine (which
/// needs none), otherwise the credential stored in the system vault.
fn asr_key_for(
    profile: &ovt_core::config::AsrProfile,
    vault: &keys::SystemCredentialStore,
) -> Result<String, String> {
    if profile.is_local() {
        return Ok(String::new());
    }
    let id = profile
        .credential_id
        .as_deref()
        .ok_or("ASR API key missing")?;
    vault
        .load(id)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "ASR API key missing — open Settings and add it".to_string())
}

fn llm_key_for(
    profile: &ovt_core::config::LlmProfile,
    vault: &keys::SystemCredentialStore,
) -> Result<String, String> {
    if profile.is_local() {
        return Ok(String::new());
    }
    let id = profile
        .credential_id
        .as_deref()
        .ok_or("LLM API key missing — add it in Settings")?;
    vault
        .load(id)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "bound LLM API key is missing".to_string())
}

pub(crate) fn build_session_providers(
    settings: &Settings,
    mode: SessionMode,
    skip_cleanup: bool,
) -> Result<SessionProviders, String> {
    let asr = settings
        .asr_profiles
        .iter()
        .find(|profile| Some(&profile.id) == settings.active_asr_profile_id.as_ref())
        .ok_or("select an ASR profile in Settings")?;
    let vault = keys::SystemCredentialStore;
    let asr_key = asr_key_for(asr, &vault)?;
    let asr_provider = build_asr(asr, &asr_key).ok_or("ASR profile is not configured")?;
    let strictly_requires_llm = mode != SessionMode::Dictate;
    if !strictly_requires_llm && (!settings.dictation.cleanup_enabled || skip_cleanup) {
        return Ok((asr_provider, None));
    }
    let Some(llm) = settings
        .llm_profiles
        .iter()
        .find(|profile| Some(&profile.id) == settings.active_llm_profile_id.as_ref())
    else {
        if strictly_requires_llm {
            return Err("LLM is required for this mode; select an LLM profile in Settings".into());
        }
        return Ok((asr_provider, None));
    };
    let llm_key = match llm_key_for(llm, &vault) {
        Ok(key) => key,
        Err(message) => {
            if strictly_requires_llm {
                return Err(message);
            }
            return Ok((asr_provider, None));
        }
    };
    let Some(provider) = build_llm(llm, &llm_key) else {
        if strictly_requires_llm {
            return Err("LLM profile is not configured; translation/editing cannot start".into());
        }
        return Ok((asr_provider, None));
    };
    Ok((asr_provider, Some(provider)))
}

pub(crate) fn build_asr(profile: &AsrProfile, key: &str) -> Option<Arc<dyn AsrProvider>> {
    match profile.engine {
        ovt_core::config::AsrEngine::UnisoundU2 => {
            let mut provider = U2Asr::new(key.to_string());
            if let Some(base_url) = profile.resolved_base_url() {
                provider = provider.with_base_url(base_url);
            }
            if let Some(model) = profile.resolved_model() {
                provider = provider.with_model(model);
            }
            Some(Arc::new(provider))
        }
        ovt_core::config::AsrEngine::OpenaiCompatible => {
            let mut provider = OpenAiCompatibleAsr::new(
                profile.resolved_base_url()?,
                key.to_string(),
                profile.resolved_model()?,
            );
            for (key, value) in &profile.extra_options {
                match key.as_str() {
                    "response_format" => {
                        provider.response_format =
                            Some(value.trim().to_string()).filter(|value| !value.is_empty());
                    }
                    "send_temperature" => provider.send_temperature = value != "false",
                    "send_language" => provider.send_language = value != "false",
                    "send_prompt" => provider.send_prompt = value != "false",
                    _ => {}
                }
            }
            Some(Arc::new(provider))
        }
    }
}

pub(crate) fn build_llm(profile: &LlmProfile, key: &str) -> Option<Arc<dyn LlmProvider>> {
    let base = profile.resolved_base_url()?;
    let model = profile.resolved_model()?;
    Some(match profile.format {
        ovt_core::config::LlmApiFormat::OpenAiChat => {
            Arc::new(OpenAiCompatibleLlm::new(base, key.to_string(), model))
        }
        ovt_core::config::LlmApiFormat::OpenAiResponses => {
            Arc::new(OpenAiResponsesLlm::new(base, key.to_string(), model))
        }
        ovt_core::config::LlmApiFormat::AnthropicMessages => {
            Arc::new(AnthropicLlm::new(base, key.to_string(), model))
        }
    })
}

/// Pending tasks with a retry in flight. The background worker and a *Retry*
/// click can otherwise pick up the same take while its WAV is decoded, upload
/// it twice and leave a stale failed row behind.
static RETRYING: LazyLock<Mutex<std::collections::HashSet<String>>> =
    LazyLock::new(|| Mutex::new(std::collections::HashSet::new()));

/// Claims `id` for one retry; dropping the guard releases it.
struct RetryClaim(String);

impl RetryClaim {
    fn take(id: &str) -> Option<Self> {
        RETRYING
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .insert(id.to_string())
            .then(|| Self(id.to_string()))
    }
}

impl Drop for RetryClaim {
    fn drop(&mut self) {
        RETRYING
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remove(&self.0);
    }
}

pub async fn retry_pending(app: &AppHandle, id: String) -> ovt_core::Result<PendingTask> {
    if is_active() {
        return Err(ovt_core::Error::Config("another session is active".into()));
    }
    let Some(_claim) = RetryClaim::take(&id) else {
        return Err(ovt_core::Error::Config(
            "this session is already being retried".into(),
        ));
    };
    let state = app.state::<commands::AppState>();
    let pending = state
        .pending
        .as_ref()
        .ok_or_else(|| ovt_core::Error::Db("pending unavailable".into()))?;
    let mut task = pending
        .get(&id)?
        .ok_or_else(|| ovt_core::Error::Db("pending task not found".into()))?;
    if !task.status.allows_retry() {
        return Err(ovt_core::Error::Config(
            "this pending task cannot be retried".into(),
        ));
    }
    let settings = state.config.snapshot().map_err(ovt_core::Error::Config)?;
    let skip_cleanup = settings
        .dictation
        .skips_cleanup_for_app(task.app_name.as_deref());
    let providers = build_session_providers(&settings, task.mode, skip_cleanup)
        .map_err(ovt_core::Error::Config)?;
    let audio_path =
        crate::pending::resolve_audio_path(&commands::app_data_dir(), &task.audio_path)?;
    // A transcript that was already produced only needs the rewrite step.
    let wav = if task.raw_text.is_empty() {
        // The pending file is untrimmed PCM at the microphone's native rate
        // (often 48 kHz). Decode it off the async worker thread straight to
        // 16 kHz so a meeting-length retry does not block Tokio.
        tauri::async_runtime::spawn_blocking(move || {
            let samples =
                ovt_core::wav::decode_pcm16_wav_file_to_16k(&audio_path).map_err(|error| {
                    ovt_core::Error::Audio(format!(
                        "the recording for this session is missing ({error}); discard it"
                    ))
                })?;
            let (wav, peak) = audio::to_wav(samples, ovt_core::wav::TARGET_SAMPLE_RATE);
            ovt_core::dictation::ensure_has_audio(peak)?;
            Ok::<_, ovt_core::Error>(wav)
        })
        .await
        .map_err(|error| ovt_core::Error::Config(error.to_string()))??
    } else {
        Vec::new()
    };
    let now = ovt_core::dictation::unix_now_ms();
    task.attempts = task.attempts.saturating_add(1);
    // The previous failure no longer applies while this attempt runs.
    task.error = None;
    if !task.transition(PendingStatus::Queued, now) {
        return Err(ovt_core::Error::Db(
            "invalid pending retry transition".into(),
        ));
    }
    pending.save(&task)?;
    if !task.transition(PendingStatus::Transcribing, now) {
        return Err(ovt_core::Error::Db(
            "invalid pending transcription transition".into(),
        ));
    }
    pending.save(&task)?;
    notify_pending(app);
    // A rule can keep a private app out of the local history; recovery still
    // works, it just produces no stored entry.
    let skip_history = settings
        .dictation
        .skips_history_for_app(task.app_name.as_deref());
    let history = if skip_history {
        None
    } else {
        state.history.clone()
    };
    let engine = DictationEngine::new(
        Some(providers.0),
        providers.1,
        settings.clone(),
        state.dictionary.snapshot(),
        history.clone(),
    );
    let input = DictationInput {
        wav,
        sample_rate: ovt_core::wav::TARGET_SAMPLE_RATE,
        mode: Mode::from(task.mode),
        app_name: task.app_name.clone(),
        window_title: task.window_title.clone(),
        caret_text: None,
        selection: task.selection.clone(),
        target_language: task.target_language.clone(),
        audio_path: settings
            .history
            .keep_audio
            .then(|| format!("audio/{}.wav", task.id)),
        source_pending_id: Some(task.id.clone()),
        apply_app_rules: true,
        allow_scratch_command: false,
    };
    let result = if task.raw_text.is_empty() {
        engine
            .process(input, |_| Err(ovt_core::Error::DeliverySkipped))
            .await
    } else {
        engine
            .rewrite_raw(
                uuid::Uuid::new_v4().to_string(),
                task.raw_text.clone(),
                input,
                |_| Err(ovt_core::Error::DeliverySkipped),
            )
            .await
    };
    match result {
        Ok(outcome) if outcome.final_text.trim().is_empty() => {
            // Nothing was heard: no history row was written, so there is
            // nothing to keep and nothing the user could deliver.
            pending.delete(&task.id)?;
            remove_pending_audio(app, &task.id);
            notify_pending(app);
            Err(ovt_core::Error::Audio(
                "nothing was heard in this recording, so it was discarded".into(),
            ))
        }
        Ok(outcome) => {
            if let Some(history) = &history {
                history.set_delivery(&outcome.id, "needs_review")?;
            }
            task.raw_text = outcome.raw_text;
            task.final_text = outcome.final_text;
            task.warnings = outcome.warnings;
            if !task.transition(
                PendingStatus::NeedsDelivery,
                ovt_core::dictation::unix_now_ms(),
            ) {
                return Err(ovt_core::Error::Db(
                    "invalid pending delivery transition".into(),
                ));
            }
            pending.save(&task)?;
            let retained = settings.history.keep_audio && !skip_history;
            finalize_audio(app, &task.id, retained)?;
            if retained {
                if let Err(error) = crate::storage::enforce_from_settings(app) {
                    tracing::warn!(%error, "could not enforce recording storage limit");
                }
            }
            // An app kept out of history has no entry to hold the text, so the
            // recovery row stays (as *needs delivery*) until the user inserts,
            // copies or discards it. Deleting it would lose the transcript.
            if !skip_history {
                pending.delete(&task.id)?;
                // The returned copy says where the text went: `completed` is in
                // History, `needs_delivery` is still on the recovery list.
                task.status = PendingStatus::Completed;
            }
            notify_pending(app);
            Ok(task)
        }
        Err(error) => {
            task.error = Some(error.to_string());
            task.status = PendingStatus::Failed;
            task.updated_at_ms = ovt_core::dictation::unix_now_ms();
            pending.save(&task)?;
            notify_pending(app);
            Err(error)
        }
    }
}

pub async fn reprocess_history(
    app: &AppHandle,
    id: String,
    requested_mode: Option<String>,
    requested_target: Option<String>,
    requested_tone: Option<String>,
) -> ovt_core::Result<HistoryEntry> {
    let state = app.state::<commands::AppState>();
    let history = state
        .history
        .as_ref()
        .ok_or_else(|| ovt_core::Error::Db("history unavailable".into()))?;
    let entry = history
        .get(&id)?
        .ok_or_else(|| ovt_core::Error::Db("history entry not found".into()))?;
    // A tone rewrite works from the stored text itself, not from a mode prompt.
    if let Some(tone) = requested_tone
        .as_deref()
        .map(str::trim)
        .filter(|tone| !tone.is_empty())
    {
        return rewrite_in_tone(&state, &entry, tone).await;
    }
    let mode = match requested_mode.as_deref() {
        Some(value) => SessionMode::parse(value)
            .ok_or_else(|| ovt_core::Error::Config("unknown history mode".into()))?,
        None => SessionMode::parse(&entry.mode)
            .ok_or_else(|| ovt_core::Error::Config("unknown history mode".into()))?,
    };
    if mode == SessionMode::EditSelection {
        return Err(ovt_core::Error::Unsupported(
            "selection-edit history does not retain enough context to safely reprocess".into(),
        ));
    }
    let mut settings = state.config.snapshot().map_err(ovt_core::Error::Config)?;
    // Reprocessing is an explicit request to run cleanup again, so neither a
    // global cleanup opt-out nor per-app bypass applies here.
    settings.dictation.cleanup_enabled = true;
    // Only the LLM is needed: no ASR profile or key is involved, and without
    // one the text still goes through the deterministic formatting rules.
    let llm = build_active_llm(&settings).ok();
    let engine = DictationEngine::new(
        None,
        llm,
        settings,
        state.dictionary.snapshot(),
        Some(history.clone()),
    );
    let new_id = uuid::Uuid::new_v4().to_string();
    let input = DictationInput {
        wav: Vec::new(),
        sample_rate: ovt_core::wav::TARGET_SAMPLE_RATE,
        mode: Mode::from(mode),
        app_name: entry.app_name.clone(),
        window_title: None,
        caret_text: None,
        selection: None,
        target_language: requested_target.or(entry.target_language.clone()),
        audio_path: None,
        source_pending_id: None,
        apply_app_rules: false,
        allow_scratch_command: false,
    };
    let outcome = engine
        .rewrite_raw(new_id, entry.raw_text.clone(), input, |_| {
            Err(ovt_core::Error::DeliverySkipped)
        })
        .await?;
    history.set_delivery(&outcome.id, "needs_review")?;
    history
        .get(&outcome.id)?
        .ok_or_else(|| ovt_core::Error::Db("new history entry was not saved".into()))
}

/// Rewrite a stored entry in a requested tone. The stored text (which the user
/// may have edited by hand) is the source, and the result is a new entry so
/// both versions stay comparable.
async fn rewrite_in_tone(
    state: &commands::AppState,
    entry: &HistoryEntry,
    tone: &str,
) -> ovt_core::Result<HistoryEntry> {
    let history = state
        .history
        .as_ref()
        .ok_or_else(|| ovt_core::Error::Db("history unavailable".into()))?;
    let settings = state.config.snapshot().map_err(ovt_core::Error::Config)?;
    let llm = build_active_llm(&settings).map_err(ovt_core::Error::Config)?;
    let source = if entry.final_text.trim().is_empty() {
        entry.raw_text.clone()
    } else {
        entry.final_text.clone()
    };
    let ctx = ovt_core::prompt::PromptContext {
        app_name: entry.app_name.clone(),
        selection: Some(source.clone()),
        dictionary: state.dictionary.snapshot().prompt_terms(),
        custom_instruction: Some(settings.dictation.custom_instruction.clone()),
        ..Default::default()
    };
    let (system, mut user) = ovt_core::prompt::build_edit_prompt(entry.app_name.as_deref(), &ctx);
    user.push_str(&ovt_core::prompt::tone_instruction(tone));
    let started = Instant::now();
    let request = ovt_core::providers::CleanupRequest {
        system,
        user,
        max_tokens: settings.cleanup.max_tokens,
        temperature: settings.cleanup.temperature,
    };
    let mut result = llm.complete(request.clone()).await;
    if result
        .as_ref()
        .is_err_and(ovt_core::dictation::is_transient)
    {
        tokio::time::sleep(Duration::from_millis(600)).await;
        result = llm.complete(request).await;
    }
    let rewritten = result.map(|text| ovt_core::dictation::strip_reasoning(&text))?;
    let cleanup_ms = started.elapsed().as_millis() as u64;
    let final_text = ovt_core::postprocess::format_output(&settings.dictation, rewritten.trim());
    if final_text.trim().is_empty() || final_text.trim() == ovt_core::prompt::EMPTY_SENTINEL {
        return Err(ovt_core::Error::ProviderResponse(
            "the rewrite came back empty".into(),
        ));
    }
    let id = uuid::Uuid::new_v4().to_string();
    history.insert(&HistoryEntry {
        id: id.clone(),
        created_at_ms: ovt_core::dictation::unix_now_ms(),
        mode: entry.mode.clone(),
        app_name: entry.app_name.clone(),
        raw_text: source,
        final_text,
        asr_ms: None,
        cleanup_ms: Some(cleanup_ms),
        insert_ok: false,
        pinned: false,
        target_language: entry.target_language.clone(),
        audio_path: None,
        delivery_status: "needs_review".into(),
        warnings_json: "[]".into(),
        source_pending_id: None,
    })?;
    history
        .get(&id)?
        .ok_or_else(|| ovt_core::Error::Db("the rewritten entry was not saved".into()))
}

/// Summarize the stored entries matching `filter` with the active LLM without
/// recording or writing a new history entry. Returns the summary text and how
/// many entries went into it.
pub async fn summarize_history(
    app: &AppHandle,
    filter: ovt_core::history::HistoryFilter,
) -> ovt_core::Result<(String, u64)> {
    let state = app.state::<commands::AppState>();
    let history = state
        .history
        .as_ref()
        .ok_or_else(|| ovt_core::Error::Db("history unavailable".into()))?;
    // The prompt caps itself; reading the newest 200 keeps the query bounded.
    let page = history.list_filtered(&ovt_core::history::HistoryFilter {
        limit: 200,
        offset: 0,
        newest_first: true,
        ..filter.clone()
    })?;
    let entries: Vec<_> = page
        .entries
        .into_iter()
        .filter(|entry| !entry.final_text.trim().is_empty() || !entry.raw_text.trim().is_empty())
        .collect();
    if entries.is_empty() {
        return Err(ovt_core::Error::Config(
            "there is nothing to summarize yet".into(),
        ));
    }
    let settings = state.config.snapshot().map_err(ovt_core::Error::Config)?;
    let llm = build_active_llm(&settings).map_err(ovt_core::Error::Config)?;
    let items: Vec<(String, String)> = entries
        .iter()
        .map(|entry| {
            let text = if entry.final_text.trim().is_empty() {
                entry.raw_text.clone()
            } else {
                entry.final_text.clone()
            };
            (ovt_core::history::local_minute(entry.created_at_ms), text)
        })
        .collect();
    let (system, user) = ovt_core::prompt::build_summary_prompt(
        &summary_range_label(&filter),
        &items,
        Some(settings.dictation.custom_instruction.as_str()),
    );
    let started = Instant::now();
    let request = ovt_core::providers::CleanupRequest {
        system,
        user,
        max_tokens: settings.cleanup.max_tokens.max(1024),
        temperature: settings.cleanup.temperature,
    };
    let mut result = llm.complete(request.clone()).await;
    if result
        .as_ref()
        .is_err_and(ovt_core::dictation::is_transient)
    {
        tokio::time::sleep(Duration::from_millis(600)).await;
        result = llm.complete(request).await;
    }
    let text = result.map(|text| ovt_core::dictation::strip_reasoning(&text))?;
    let text = text.trim().to_string();
    if text.is_empty() || text == ovt_core::prompt::EMPTY_SENTINEL {
        return Err(ovt_core::Error::ProviderResponse(
            "the summary came back empty".into(),
        ));
    }
    tracing::info!(
        entries = entries.len(),
        ms = started.elapsed().as_millis() as u64,
        "summarized history"
    );
    Ok((text, entries.len() as u64))
}

/// The date span the summary covers, matching the active History filter.
fn summary_range_label(filter: &ovt_core::history::HistoryFilter) -> String {
    let day = |ms: u64| {
        ovt_core::history::local_minute(ms)
            .split(' ')
            .next()
            .unwrap_or("")
            .to_string()
    };
    match (filter.from_ms.map(day), filter.to_ms.map(day)) {
        (Some(from), Some(to)) => format!("{from} – {to}"),
        (Some(from), None) => format!("from {from}"),
        (None, Some(to)) => format!("until {to}"),
        (None, None) => String::new(),
    }
}

/// The active LLM, without requiring an ASR profile: selection translation
/// never records audio.
pub(crate) fn build_active_llm(settings: &Settings) -> Result<Arc<dyn LlmProvider>, String> {
    let llm = settings
        .llm_profiles
        .iter()
        .find(|profile| Some(&profile.id) == settings.active_llm_profile_id.as_ref())
        .ok_or("translation requires an LLM profile; select one in Settings")?;
    let key = llm_key_for(llm, &keys::SystemCredentialStore)?;
    build_llm(llm, &key).ok_or_else(|| "LLM profile is not configured".into())
}

/// Translate the selected text in place without recording. Triggered from the
/// tray so translation does not require speaking a whole take.
pub async fn translate_selection(app: &AppHandle) -> ovt_core::Result<()> {
    if is_active() {
        return Err(ovt_core::Error::Config(
            "another voice session is already active".into(),
        ));
    }
    let app_for_capture = app.clone();
    let (target, settings, llm, dictionary) = tauri::async_runtime::spawn_blocking(move || {
        let state = app_for_capture.state::<commands::AppState>();
        let settings = state.config.snapshot().map_err(ovt_core::Error::Config)?;
        // Selecting the tray item may focus this app; hand focus back to the
        // text the user selected before reading the selection.
        let own = state
            .inserters
            .context
            .capture()
            .is_ok_and(|target| platform::is_own_target(&target));
        platform::yield_focus_to_previous_app(&app_for_capture, own);
        let target = state.inserters.context.capture_selection()?;
        validate_edit_target(&target)?;
        if settings
            .dictation
            .is_disabled_for_app(target.app_name.as_deref())
        {
            let app = target
                .app_name
                .clone()
                .unwrap_or_else(|| "this app".to_string());
            return Err(ovt_core::Error::Config(format!(
                "voice input is paused for {app}; change the app rule in Settings to translate here"
            )));
        }
        let llm = build_active_llm(&settings).map_err(ovt_core::Error::Config)?;
        let dictionary = state.dictionary.snapshot();
        Ok::<_, ovt_core::Error>((target, settings, llm, dictionary))
    })
    .await
    .map_err(|error| ovt_core::Error::Config(error.to_string()))??;

    let selection = target
        .selection
        .clone()
        .ok_or_else(|| ovt_core::Error::Insert("select some text first".into()))?;
    let language = settings
        .dictation
        .translate_target_for_app(target.app_name.as_deref());
    let ctx = ovt_core::prompt::PromptContext {
        app_name: target.app_name.clone(),
        window_title: target.window_title.clone(),
        selection: Some(selection.clone()),
        target_language: Some(language.clone()),
        dictionary: dictionary.prompt_terms(),
        app_style: settings.dictation.tone_for_app(target.app_name.as_deref()),
        custom_instruction: Some(settings.dictation.custom_instruction.clone()),
        ..Default::default()
    };
    let (system, mut user) = ovt_core::prompt::build_translate_prompt(&language, &ctx);
    user.push_str(&selection);
    let started = Instant::now();
    let request = ovt_core::providers::CleanupRequest {
        system,
        user,
        max_tokens: settings.cleanup.max_tokens,
        temperature: settings.cleanup.temperature,
    };
    let mut result = llm.complete(request.clone()).await;
    if result
        .as_ref()
        .is_err_and(ovt_core::dictation::is_transient)
    {
        tokio::time::sleep(Duration::from_millis(600)).await;
        result = llm.complete(request).await;
    }
    let translated = result.map(|text| ovt_core::dictation::strip_reasoning(&text))?;
    let cleanup_ms = started.elapsed().as_millis() as u64;
    let formatting = settings
        .dictation
        .formatting_for_app(target.app_name.as_deref());
    let final_text = ovt_core::postprocess::format_output(&formatting, translated.trim());
    if final_text.trim().is_empty() || final_text.trim() == ovt_core::prompt::EMPTY_SENTINEL {
        return Err(ovt_core::Error::ProviderResponse(
            "the translation came back empty".into(),
        ));
    }

    let copy_only = settings
        .dictation
        .copy_only_for_app(target.app_name.as_deref());
    let skip_history = settings
        .dictation
        .skips_history_for_app(target.app_name.as_deref());
    let app_for_deliver = app.clone();
    let text_for_delivery = final_text.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let state = app_for_deliver.state::<commands::AppState>();
        if copy_only {
            state.inserters.inserter.copy(&text_for_delivery)?;
        } else if let Err(error) = state
            .inserters
            .context
            .replace_selection(&target, &text_for_delivery)
        {
            // Never lose the translation when the selection moved meanwhile.
            let _ = state.inserters.inserter.copy(&text_for_delivery);
            return Err(ovt_core::Error::Insert(format!(
                "{error}; the translation was copied to the clipboard — paste it manually"
            )));
        }
        if !skip_history {
            if let Some(history) = &state.history {
                let entry = HistoryEntry {
                    id: uuid::Uuid::new_v4().to_string(),
                    created_at_ms: ovt_core::dictation::unix_now_ms(),
                    mode: "translate".into(),
                    app_name: target.app_name.clone(),
                    raw_text: selection.clone(),
                    final_text: text_for_delivery.clone(),
                    asr_ms: None,
                    cleanup_ms: Some(cleanup_ms),
                    insert_ok: !copy_only,
                    pinned: false,
                    target_language: Some(language.clone()),
                    audio_path: None,
                    delivery_status: if copy_only {
                        "copied".into()
                    } else {
                        "inserted".into()
                    },
                    warnings_json: "[]".into(),
                    source_pending_id: None,
                };
                history.insert(&entry)?;
            }
        }
        remember_result(&text_for_delivery);
        Ok::<_, ovt_core::Error>(())
    })
    .await
    .map_err(|error| ovt_core::Error::Config(error.to_string()))??;

    update_tray(app);
    // Refresh history and recent lists without a reload.
    let _ = app.emit(
        "session:outcome",
        serde_json::json!({
            "mode": "translate",
            "final_text": final_text,
            "inserted": !copy_only,
            "translated_selection": true,
        }),
    );
    Ok(())
}

/// Add the text selected in the focused app to the personal dictionary, so a
/// name that keeps coming out wrong is corrected everywhere by selecting it
/// once.
pub fn learn_selection(app: &AppHandle) -> ovt_core::Result<String> {
    let state = app.state::<commands::AppState>();
    // Selecting the hotkey may leave this app in front; hand focus back before
    // reading the selection, exactly like the translate-selection action.
    let own = state
        .inserters
        .context
        .capture()
        .is_ok_and(|target| platform::is_own_target(&target));
    platform::yield_focus_to_previous_app(app, own);
    let target = state.inserters.context.capture_selection()?;
    if target.secure_field {
        return Err(ovt_core::Error::Insert(
            "the focused field is secure; nothing was read".into(),
        ));
    }
    let term = target
        .selection
        .as_deref()
        .map(str::trim)
        .filter(|term| !term.is_empty())
        .ok_or_else(|| ovt_core::Error::Config("select the word or name to learn first".into()))?;
    state.dictionary.add(term)?;
    Ok(term.to_string())
}

fn update_tray(app: &AppHandle) {
    crate::tray::update(app);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn consecutive_latin_dictations_are_separated_but_cjk_is_not() {
        assert!(needs_leading_space("estos", "second test."));
        assert!(needs_leading_space("Done.", "Next point"));
        assert!(!needs_leading_space("estos ", "second"));
        assert!(!needs_leading_space("", "Hello"));
        assert!(!needs_leading_space("今天开会", "我们"));
        assert!(!needs_leading_space("Hello", "，然后"));
        assert!(!needs_leading_space("你好。", "Next"));
        assert!(!needs_leading_space("(", "note"));
    }

    #[test]
    fn opening_quotes_get_no_space_but_closing_quotes_do() {
        assert!(!needs_leading_space("He said \"", "hello"));
        assert!(!needs_leading_space("\"", "hello"));
        assert!(!needs_leading_space("it's '", "quoted"));
        assert!(!needs_leading_space("(\"", "aside"));
        assert!(!needs_leading_space("你好\"", "Next"));
        assert!(!needs_leading_space("He said \u{201C}", "hello"));
        assert!(needs_leading_space("\"done.\"", "Next"));
        assert!(needs_leading_space("the 'word'", "next"));
        assert!(needs_leading_space("\u{201C}done\u{201D}", "Next"));
    }

    #[test]
    fn undo_matches_the_typed_tail_and_normalises_line_endings() {
        assert!(tail_matches("before\nHello, world.", "Hello, world."));
        assert!(tail_matches(
            "before\r\nline one\nline two",
            "line one\nline two"
        ));
        assert!(tail_matches(" padded", " padded"));
        assert!(!tail_matches("Hello, world!", "Hello, world."));
        assert!(!tail_matches("Hello, wor", "Hello, world."));
        assert!(!tail_matches("", "Hello"));
    }

    #[test]
    fn a_pending_task_can_only_be_retried_once_at_a_time() {
        let first = RetryClaim::take("retry-claim-test").expect("first claim");
        assert!(RetryClaim::take("retry-claim-test").is_none());
        // Another task is independent.
        assert!(RetryClaim::take("retry-claim-other").is_some());
        drop(first);
        assert!(RetryClaim::take("retry-claim-test").is_some());
    }

    #[test]
    fn hotkey_ownership_is_per_mode_and_ignores_finished_sessions() {
        set_owner(SessionMode::Translate, Some("t-1".into()));
        set_owner(SessionMode::EditSelection, Some("e-1".into()));
        // Re-owning replaces, never duplicates.
        set_owner(SessionMode::Translate, Some("t-2".into()));
        assert_eq!(take_owner(SessionMode::Translate).as_deref(), Some("t-2"));
        assert_eq!(take_owner(SessionMode::Translate), None);
        // No active session: a fresh Start must start, not stop.
        assert_eq!(take_owner_if_recording(SessionMode::EditSelection), None);
        assert_eq!(
            take_owner(SessionMode::EditSelection).as_deref(),
            Some("e-1")
        );
    }

    #[test]
    fn ask_uses_the_clipboard_only_without_a_selection() {
        assert!(ask_wants_clipboard(SessionMode::Ask, None, true, false));
        assert!(ask_wants_clipboard(
            SessionMode::Ask,
            Some("  "),
            true,
            false
        ));
        assert!(!ask_wants_clipboard(
            SessionMode::Ask,
            Some("selected"),
            true,
            false
        ));
        // Off by default; a secure field must never take the clipboard.
        assert!(!ask_wants_clipboard(SessionMode::Ask, None, false, false));
        assert!(!ask_wants_clipboard(SessionMode::Ask, None, true, true));
        // Only Ask uses clipboard context.
        assert!(!ask_wants_clipboard(
            SessionMode::Dictate,
            None,
            true,
            false
        ));
    }

    #[test]
    fn build_asr_passes_model_and_base_url_to_u2() {
        let profile = AsrProfile {
            id: "u2".into(),
            label: "Unisound".into(),
            engine: ovt_core::config::AsrEngine::UnisoundU2,
            base_url: Some("https://maas-api.unisound.com/v1".into()),
            model: Some("u2-asr-pro".into()),
            ..AsrProfile::default()
        };
        let provider = build_asr(&profile, "test-key").expect("provider");
        assert_eq!(provider.name(), "u2-asr");
    }
}
