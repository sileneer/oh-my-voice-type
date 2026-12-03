use crate::audio::AudioHandle;
use crate::config_store::{ConfigStore, ProfileRole};
use crate::dictation;
use crate::keys::{CredentialStore, SystemCredentialStore};
use crate::platform::{self, HotkeyHandle};
use ovt_core::config::{AsrProfile, LlmProfile, Settings};
use ovt_core::history::{HistoryEntry, HistoryFilter};
use ovt_core::providers::{CleanupRequest, TranscribeRequest};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, State};

pub struct AppState {
    pub config: Arc<ConfigStore>,
    pub history: Option<Arc<ovt_core::history::HistoryRepo>>,
    pub pending: Option<Arc<crate::pending::PendingRepo>>,
    pub dictionary: Arc<crate::personalization::DictionaryStore>,
    pub hotkey: std::sync::Mutex<Vec<Box<dyn HotkeyHandle + Send + Sync>>>,
    pub inserters: platform::Inserters,
    /// Runtime "pause dictation" switch (tray item and Home banner). Not
    /// persisted: a restart is a clean slate, and a pause that outlives a
    /// restart is a common reason people think dictation is broken.
    pub paused: AtomicBool,
}

/// Deadline of a timed pause, in Unix milliseconds. 0 for an indefinite pause
/// or once the user resumed by hand. Wall-clock time on purpose: the Home
/// banner shows it, and a monotonic clock stops while a Mac sleeps, which kept
/// a "1 hour" pause going long after the time the banner promised.
static PAUSE_UNTIL_MS: AtomicU64 = AtomicU64::new(0);

/// How often a timed pause compares its deadline with the clock. Short enough
/// that waking a laptop after the deadline resumes almost at once.
const PAUSE_POLL: Duration = Duration::from_secs(15);

/// Whether the timed pause that set `mine` is over. A manual pause or resume,
/// or a newer timed pause, replaced the deadline and owns the switch instead.
fn timed_pause_over(current_until_ms: u64, mine: u64, now_ms: u64) -> bool {
    current_until_ms == mine && now_ms >= mine
}

/// Entries removed by the most recent deletion, so the toast can put them
/// back. Memory only: after a restart a deletion is final.
static LAST_DELETE: std::sync::Mutex<Vec<HistoryEntry>> = std::sync::Mutex::new(Vec::new());

/// Undo is bounded: deleting a huge history should not pin every transcript
/// in memory for the rest of the session.
const MAX_UNDO_ENTRIES: u32 = 5000;

fn remember_deleted(entries: Vec<HistoryEntry>) {
    *LAST_DELETE
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = entries;
}

/// The entries a deletion is about to remove, for its Undo. A deletion larger
/// than the cap keeps nothing, so Undo reports that it cannot restore it
/// instead of quietly bringing back only part of the batch.
fn entries_matching(
    history: &ovt_core::history::HistoryRepo,
    filter: &HistoryFilter,
) -> Vec<HistoryEntry> {
    history
        .all_matching(filter, MAX_UNDO_ENTRIES)
        .ok()
        .flatten()
        .unwrap_or_default()
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TestMode {
    Check,
    Request,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProfileTestResult {
    pub ok: bool,
    pub verified: bool,
    pub message: String,
    pub elapsed_ms: u128,
}

pub fn app_data_dir() -> std::path::PathBuf {
    #[cfg(debug_assertions)]
    if let Ok(path) = std::env::var("OVT_DATA_DIR") {
        if !path.trim().is_empty() {
            return std::path::PathBuf::from(path);
        }
    }
    dirs::data_dir()
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join("ovt")
}

#[tauri::command]
pub fn get_settings(state: State<'_, AppState>) -> Result<Settings, String> {
    state.config.snapshot()
}

/// Factory key bindings for *Reset hotkeys*. The main key is platform-specific
/// (Right Option on macOS, Right Alt on Windows), so the UI cannot hardcode it.
#[tauri::command]
pub fn default_hotkeys() -> ovt_core::config::HotkeySettings {
    ovt_core::config::HotkeySettings::default()
}

#[tauri::command(async)]
pub fn set_settings(
    app: AppHandle,
    state: State<'_, AppState>,
    settings: Settings,
) -> Result<Settings, String> {
    let previous = state.config.snapshot()?;
    let previous_login = previous.ui.launch_at_login;
    let next_login = settings.ui.launch_at_login;
    // Apply the OS login item before saving so a failure (for example a
    // restricted macOS install) leaves the toggle showing the real state.
    apply_launch_at_login(&app, previous_login, next_login)?;
    let saved = match state.config.save_general(settings) {
        Ok(saved) => saved,
        Err(error) => {
            let _ = apply_launch_at_login(&app, next_login, previous_login);
            return Err(error);
        }
    };
    if let Err(error) = dictation::reload_hotkey(&app) {
        // Keep a working hotkey: an unbindable key used to stay saved, so the
        // app had no hotkey now and failed again on every launch.
        let _ = state.config.save_general(previous);
        let _ = apply_launch_at_login(&app, next_login, previous_login);
        let _ = dictation::reload_hotkey(&app);
        return Err(format!("hotkey not saved: {error}"));
    }
    if let Some(history) = &state.history {
        if let Ok(paths) =
            history.prune_with_audio(&saved.history, ovt_core::dictation::unix_now_ms())
        {
            for path in paths {
                remove_history_audio(&path);
            }
        }
    }
    // A new recording budget takes effect immediately, not on the next launch.
    if let Err(error) = crate::storage::enforce_from_settings(&app) {
        tracing::warn!(%error, "could not trim recordings to the storage limit");
    }
    // Snippet edits reach the tray's Quick phrases submenu through this call;
    // nothing else refreshes it on a plain settings save.
    crate::tray::update(&app);
    let _ = app.emit("settings:changed", saved.clone());
    Ok(saved)
}

#[tauri::command]
pub fn list_mics() -> Vec<String> {
    AudioHandle::list_devices()
}

#[derive(Debug, Serialize)]
pub struct MicTestResult {
    /// Loudest sample seen during the test, 0..1.
    peak: f32,
    seconds: f32,
    /// Device that actually captured the test.
    used_device: Option<String>,
    /// The chosen microphone was missing, so the system default was tested.
    fell_back: bool,
}

/// Record a short take without keeping it, so a muted or silent microphone is
/// visible in Settings before the user wonders why dictation inserts nothing.
/// Blocks for the capture window, hence `async` (never on the main thread).
#[tauri::command(async)]
pub fn mic_test(device: Option<String>) -> Result<MicTestResult, String> {
    if dictation::is_active() {
        return Err("stop the current recording first".into());
    }
    let handle = AudioHandle::new();
    let capture = handle
        .start_level(device.as_deref())
        .map_err(|error| error.to_string())?;
    let started = std::time::Instant::now();
    let mut peak = 0.0f32;
    while started.elapsed() < std::time::Duration::from_millis(1600) {
        std::thread::sleep(std::time::Duration::from_millis(100));
        peak = peak.max(handle.level());
    }
    let (samples, rate) = handle.stop();
    handle.shutdown();
    let peak = samples
        .iter()
        .fold(peak, |acc, sample| acc.max(sample.abs()));
    let seconds = if rate == 0 {
        0.0
    } else {
        samples.len() as f32 / rate as f32
    };
    Ok(MicTestResult {
        peak,
        seconds,
        used_device: capture.device,
        fell_back: capture.fell_back,
    })
}

#[tauri::command]
pub fn permission_status() -> serde_json::Value {
    platform::permission_status()
}

#[tauri::command]
pub fn dictation_toggle(app: AppHandle) -> Result<(), String> {
    dictation::toggle(&app).map_err(|e| e.to_string())
}

/// Whether voice input is temporarily paused (tray item / Home banner).
#[tauri::command]
pub fn dictation_paused(state: State<'_, AppState>) -> bool {
    state.paused.load(Ordering::Relaxed)
}

/// Pause or resume voice input. Shared by the tray item and the Home banner so
/// both update the same state, the menu check mark and every open window.
#[tauri::command]
pub fn set_dictation_paused(app: AppHandle, paused: bool) -> bool {
    set_paused(&app, paused)
}

pub fn set_paused(app: &AppHandle, paused: bool) -> bool {
    // An explicit pause or resume replaces any timed pause: the user decided.
    apply_paused(app, paused, None)
}

/// Shared by a manual pause, a timed pause and the timer that ends it, so the
/// deadline, the menu check mark and every window always change together.
fn apply_paused(app: &AppHandle, paused: bool, until: Option<Duration>) -> bool {
    let until_ms =
        until.map(|duration| ovt_core::dictation::unix_now_ms() + duration.as_millis() as u64);
    PAUSE_UNTIL_MS.store(until_ms.unwrap_or(0), Ordering::Relaxed);
    if let Some(state) = app.try_state::<AppState>() {
        state.paused.store(paused, Ordering::Relaxed);
    }
    crate::tray::update(app);
    let _ = app.emit(
        "dictation:paused",
        serde_json::json!({ "paused": paused, "until_ms": until_ms }),
    );
    paused
}

/// Pause from the main window for a set time, like the tray's *Pause for…*.
#[tauri::command]
pub fn dictation_pause_for(app: AppHandle, minutes: u32) -> bool {
    let minutes = minutes.clamp(1, 24 * 60);
    pause_for(&app, Duration::from_secs(u64::from(minutes) * 60));
    true
}

/// Unix time when a timed pause ends, or `None` for an indefinite pause.
#[tauri::command]
pub fn dictation_pause_until() -> Option<u64> {
    let until = PAUSE_UNTIL_MS.load(Ordering::Relaxed);
    (until > 0).then_some(until)
}

/// Pause for a while and switch dictation back on by itself: a meeting ends,
/// and forgetting to resume is silent.
pub fn pause_for(app: &AppHandle, duration: Duration) {
    apply_paused(app, true, Some(duration));
    let mine = PAUSE_UNTIL_MS.load(Ordering::Relaxed);
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            let now = ovt_core::dictation::unix_now_ms();
            let current = PAUSE_UNTIL_MS.load(Ordering::Relaxed);
            if current != mine {
                // A manual resume or a newer timed pause owns the switch now.
                return;
            }
            if timed_pause_over(current, mine, now) {
                // Claim the expiry so a newer pause set in between survives.
                if PAUSE_UNTIL_MS
                    .compare_exchange(mine, 0, Ordering::Relaxed, Ordering::Relaxed)
                    .is_ok()
                    && is_paused(&app)
                {
                    apply_paused(&app, false, None);
                }
                return;
            }
            let left = Duration::from_millis(mine - now);
            tokio::time::sleep(left.min(PAUSE_POLL)).await;
        }
    });
}

pub fn is_paused(app: &AppHandle) -> bool {
    app.try_state::<AppState>()
        .is_some_and(|state| state.paused.load(Ordering::Relaxed))
}

/// Start from the main window's button. That click makes this app the
/// foreground target, which `start` (rightly) refuses to type into, so the
/// button could never work: step aside first so focus returns to the app the
/// user was in, then capture it. Runs off the main thread because `start`
/// blocks and minimizing needs the event loop.
#[tauri::command]
pub async fn session_start(
    app: AppHandle,
    request: dictation::SessionRequest,
) -> Result<dictation::SessionStarted, String> {
    let app_for_start = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        dictation::start_from_own_ui(&app_for_start, request)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn session_cancel(app: AppHandle) {
    dictation::cancel(&app);
}

#[tauri::command]
pub fn dictation_cancel(app: AppHandle) {
    dictation::cancel(&app);
}

/// Stop the take and transcribe it. The pill uses this for its primary button,
/// so a hands-free or long take can be finished with the mouse as well; a
/// press with no running take is ignored.
#[tauri::command]
pub fn dictation_stop(app: AppHandle) {
    let _ = dictation::request_stop(&app);
}

/// The pill's own auto-hide and close button. `getCurrentWindow().hide()` is a
/// no-op on Windows for a window shown via `show_inactive`.
#[tauri::command]
pub fn pill_hide(app: AppHandle) {
    dictation::pill_hide(&app);
}

/// The recent-results palette: a small always-on-top window listing the newest
/// takes, opened from its own hotkey. Unlike the pill it takes focus, because
/// it is driven by the keyboard.
pub fn show_recents(app: &AppHandle) {
    if dictation::is_active() {
        return;
    }
    let app_ui = app.clone();
    let _ = app.run_on_main_thread(move || {
        let Some(window) = app_ui.get_webview_window("recents") else {
            return;
        };
        // Pressing the key again closes the palette instead of re-showing it.
        if window.is_visible().unwrap_or(false) && window.is_focused().unwrap_or(false) {
            let app_bg = app_ui.clone();
            tauri::async_runtime::spawn_blocking(move || hide_recents(&app_bg));
            return;
        }
        let _ = window.center();
        let _ = window.show();
        let _ = window.set_focus();
        let _ = window.emit("recents:show", ());
    });
}

/// Hide the palette and hand focus back to the app it was opened over so text
/// lands in the right window. When focus already moved elsewhere (a click
/// outside), nothing is stolen. Blocking; call off the main thread.
fn hide_recents(app: &AppHandle) {
    let own_foreground = app
        .state::<AppState>()
        .inserters
        .context
        .capture()
        .is_ok_and(|target| platform::is_own_target(&target));
    let app_ui = app.clone();
    let _ = app.run_on_main_thread(move || {
        if let Some(window) = app_ui.get_webview_window("recents") {
            let _ = window.hide();
        }
    });
    platform::yield_focus_to_previous_app(app, own_foreground);
}

#[tauri::command(async)]
pub fn recents_hide(app: AppHandle) {
    hide_recents(&app);
}

/// Insert one entry from the palette. Hiding first hands focus back to the
/// window the user was in, exactly like History → *Insert again*.
#[tauri::command(async)]
pub fn recents_insert(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<(), String> {
    let entry = state
        .history
        .as_ref()
        .ok_or("history disabled")?
        .get(&id)
        .map_err(|error| error.to_string())?
        .ok_or("history entry not found")?;
    let text = if entry.final_text.trim().is_empty() {
        entry.raw_text
    } else {
        entry.final_text
    };
    hide_recents(&app);
    dictation::insert_stored_text(&app, &text).map_err(|error| error.to_string())?;
    dictation::remember_result(&text);
    crate::tray::update(&app);
    Ok(())
}

/// Tell every window (sidebar badge, home banner, settings count) and the tray
/// that the pending queue changed; deletes made from the UI never did.
fn notify_pending_changed(app: &AppHandle, state: &AppState) {
    let count = state
        .pending
        .as_ref()
        .and_then(|pending| pending.list().ok())
        .map_or(0, |tasks| tasks.len());
    let _ = app.emit("pending:changed", serde_json::json!({ "count": count }));
    crate::tray::update(app);
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub fn history_list(
    state: State<'_, AppState>,
    limit: u32,
    offset: u32,
    query: Option<String>,
    mode: Option<String>,
    delivery: Option<String>,
    app_name: Option<String>,
    pinned: Option<bool>,
    from_ms: Option<u64>,
    to_ms: Option<u64>,
    newest_first: Option<bool>,
) -> Result<serde_json::Value, String> {
    let Some(repo) = &state.history else {
        return Ok(serde_json::json!({"entries": [], "total": 0}));
    };
    let page = repo
        .list_filtered(&HistoryFilter {
            query,
            mode,
            delivery,
            app_name,
            pinned,
            from_ms,
            to_ms,
            limit,
            offset,
            newest_first: newest_first.unwrap_or(false),
        })
        .map_err(|e| e.to_string())?;
    serde_json::to_value(page).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn history_apps(state: State<'_, AppState>) -> Result<Vec<String>, String> {
    match &state.history {
        Some(repo) => repo.apps().map_err(|e| e.to_string()),
        None => Ok(Vec::new()),
    }
}

/// Usage totals for the Home page; `since_ms` is the caller's local midnight.
#[tauri::command]
pub fn history_stats(
    state: State<'_, AppState>,
    since_ms: u64,
) -> Result<ovt_core::history::HistoryStats, String> {
    match &state.history {
        Some(repo) => repo.stats(since_ms).map_err(|e| e.to_string()),
        None => Ok(Default::default()),
    }
}

/// Recent activity for the Home chart: sessions and words per local day.
#[tauri::command]
pub fn history_daily(
    state: State<'_, AppState>,
    days: Option<u32>,
) -> Result<Vec<ovt_core::history::DailyUsage>, String> {
    let days = days.unwrap_or(7);
    match &state.history {
        Some(repo) => repo
            .daily_usage(days, ovt_core::dictation::unix_now_ms())
            .map_err(|e| e.to_string()),
        None => Ok(Vec::new()),
    }
}

/// The apps and modes used recently, for the Home usage card.
#[tauri::command]
pub fn history_breakdown(
    state: State<'_, AppState>,
    days: Option<u32>,
) -> Result<ovt_core::history::UsageBreakdown, String> {
    let days = days.unwrap_or(30);
    match &state.history {
        Some(repo) => repo
            .usage_breakdown(days, ovt_core::dictation::unix_now_ms())
            .map_err(|e| e.to_string()),
        None => Ok(Default::default()),
    }
}

#[tauri::command]
pub async fn translate_selection(app: AppHandle) -> Result<(), String> {
    dictation::translate_selection(&app)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn history_delete(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<(), String> {
    let history = state.history.as_ref().ok_or("history disabled")?;
    let entry = history.get(&id).map_err(|e| e.to_string())?;
    let audio = history.delete_with_audio(&id).map_err(|e| e.to_string())?;
    if let Some(path) = audio {
        remove_history_audio(&path);
    }
    remember_deleted(entry.into_iter().collect());
    crate::tray::update(&app);
    Ok(())
}

#[tauri::command]
pub fn history_delete_all(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let history = state.history.as_ref().ok_or("history disabled")?;
    let removed = entries_matching(history, &HistoryFilter::default());
    let paths = history.delete_all().map_err(|e| e.to_string())?;
    for path in paths {
        remove_history_audio(&path);
    }
    remember_deleted(removed);
    crate::tray::update(&app);
    Ok(())
}

/// Delete every history entry matching the active filters (*Delete matched*).
#[tauri::command]
pub fn history_delete_filtered(
    app: AppHandle,
    state: State<'_, AppState>,
    filter: HistoryFilter,
) -> Result<u64, String> {
    let history = state.history.as_ref().ok_or("history disabled")?;
    let removed = entries_matching(history, &filter);
    let (deleted, paths) = history
        .delete_filtered(&filter)
        .map_err(|e| e.to_string())?;
    for path in paths {
        remove_history_audio(&path);
    }
    remember_deleted(removed);
    crate::tray::update(&app);
    Ok(deleted)
}

/// Put the entries from the most recent deletion back. Recordings are gone
/// with their files, but every transcript returns.
#[tauri::command(async)]
pub fn history_undo_delete(app: AppHandle, state: State<'_, AppState>) -> Result<u64, String> {
    let entries = std::mem::take(
        &mut *LAST_DELETE
            .lock()
            .unwrap_or_else(|error| error.into_inner()),
    );
    if entries.is_empty() {
        return Ok(0);
    }
    let history = state.history.as_ref().ok_or("history disabled")?;
    let restored = history.restore(&entries).map_err(|e| e.to_string())?;
    crate::tray::update(&app);
    Ok(restored)
}

#[tauri::command(async)]
pub fn export_history(app: AppHandle, markdown: String) -> Result<bool, String> {
    save_history_export(
        &app,
        &markdown,
        "oh-my-voice-type-history.md",
        "Markdown",
        "md",
    )
}

#[tauri::command(async)]
pub fn export_history_csv(app: AppHandle, csv: String) -> Result<bool, String> {
    save_history_export(&app, &csv, "oh-my-voice-type-history.csv", "CSV", "csv")
}

fn save_history_export(
    app: &AppHandle,
    content: &str,
    file_name: &str,
    filter_label: &str,
    extension: &str,
) -> Result<bool, String> {
    use tauri_plugin_dialog::DialogExt;
    let Some(file) = app
        .dialog()
        .file()
        .add_filter(filter_label, &[extension])
        .set_file_name(file_name)
        .blocking_save_file()
    else {
        return Ok(false);
    };
    let path = file.into_path().map_err(|error| error.to_string())?;
    std::fs::write(path, content).map_err(|error| format!("write history export: {error}"))?;
    Ok(true)
}

/// Every entry plus the personalization that travels with it (dictionary,
/// snippets, replacement rules). Shared by *Export JSON backup* and the
/// automatic local backups, so a file written either way restores the same.
pub(crate) fn build_history_backup(
    state: &AppState,
) -> Result<ovt_core::history::HistoryBackup, String> {
    let mut backup = state
        .history
        .as_ref()
        .ok_or("history disabled")?
        .backup()
        .map_err(|error| error.to_string())?;
    // The repository does not own the dictionary; the host fills it in.
    backup.dictionary = state.dictionary.snapshot().entries;
    let settings = state.config.snapshot()?;
    backup.snippets = settings.dictation.snippets;
    backup.replacements = settings.dictation.replacements;
    Ok(backup)
}

/// The portable backup: every entry and the personal dictionary, ids included,
/// so *Restore* can merge it back on another machine. Built in the backend so
/// the format lives next to the importer.
#[tauri::command(async)]
pub fn export_history_backup(app: AppHandle, state: State<'_, AppState>) -> Result<bool, String> {
    use tauri_plugin_dialog::DialogExt;
    let backup = build_history_backup(&state)?;
    let Some(file) = app
        .dialog()
        .file()
        .add_filter("oh-my-voice-type history backup", &["json"])
        .set_file_name("oh-my-voice-type-history.json")
        .blocking_save_file()
    else {
        return Ok(false);
    };
    let path = file.into_path().map_err(|error| error.to_string())?;
    let json = serde_json::to_string_pretty(&backup).map_err(|error| error.to_string())?;
    std::fs::write(path, json).map_err(|error| format!("write history backup: {error}"))?;
    Ok(true)
}

/// Merge a parsed backup into history, dictionary, snippets and rules. Kept
/// apart from the file picker so *Restore latest* can reuse it.
fn apply_history_backup(
    app: &AppHandle,
    state: &AppState,
    backup: &ovt_core::history::HistoryBackup,
) -> Result<ovt_core::history::ImportSummary, String> {
    let mut summary = state
        .history
        .as_ref()
        .ok_or("history disabled")?
        .import_backup(backup)
        .map_err(|error| error.to_string())?;
    summary.terms = state
        .dictionary
        .merge(&backup.dictionary)
        .map_err(|error| error.to_string())? as u64;
    // Snippets and replacement rules travel with the backup too; an existing
    // cue or source phrase wins, so restoring never rewrites a local choice.
    let mut settings = state.config.snapshot()?;
    summary.snippets =
        ovt_core::config::merge_snippets(&mut settings.dictation.snippets, &backup.snippets);
    summary.replacements = ovt_core::config::merge_replacements(
        &mut settings.dictation.replacements,
        &backup.replacements,
    );
    if summary.snippets + summary.replacements > 0 {
        let saved = state.config.save_general(settings)?;
        let _ = app.emit("settings:changed", saved);
    }
    Ok(summary)
}

/// Merge a backup file picked by the user into the current history and
/// dictionary: ids and terms that already exist are kept as they are, so an
/// old backup never overwrites newer text or a better spelling.
#[tauri::command(async)]
pub fn import_history_backup(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Option<ovt_core::history::ImportSummary>, String> {
    use tauri_plugin_dialog::DialogExt;
    let Some(file) = app
        .dialog()
        .file()
        .add_filter("oh-my-voice-type history backup", &["json"])
        .blocking_pick_file()
    else {
        return Ok(None);
    };
    let path = file.into_path().map_err(|error| error.to_string())?;
    let backup = read_backup(&path)?;
    let summary = apply_history_backup(&app, &state, &backup)?;
    crate::tray::update(&app);
    Ok(Some(summary))
}

fn read_backup(path: &std::path::Path) -> Result<ovt_core::history::HistoryBackup, String> {
    let json =
        std::fs::read_to_string(path).map_err(|error| format!("read history backup: {error}"))?;
    ovt_core::history::parse_backup(&json).map_err(|error| error.to_string())
}

/// Settings → Privacy: how many local backups exist and when the newest was
/// written, so the schedule is not invisible.
#[tauri::command]
pub fn backup_status() -> crate::backup::BackupStatus {
    crate::backup::status()
}

/// *Back up now*: writes a backup immediately, whatever the schedule says.
#[tauri::command(async)]
pub fn backup_now(app: AppHandle) -> Result<Option<String>, String> {
    crate::backup::write_now(&app).map(|path| path.map(|path| path.display().to_string()))
}

/// *Restore latest*: merge the newest automatic backup back in. Merging never
/// deletes anything, so pressing it twice changes nothing the second time.
#[tauri::command(async)]
pub fn restore_latest_backup(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Option<ovt_core::history::ImportSummary>, String> {
    let Some(path) = crate::backup::latest_path() else {
        return Ok(None);
    };
    let backup = read_backup(&path)?;
    let summary = apply_history_backup(&app, &state, &backup)?;
    crate::tray::update(&app);
    Ok(Some(summary))
}

/// Delete every local backup written by the schedule or *Back up now*, so a
/// copy of history cannot outlive a deliberate cleanup.
#[tauri::command(async)]
pub fn backup_delete_all() -> Result<usize, String> {
    crate::backup::delete_all()
}

/// Settings → Privacy: how much disk the local database, recordings, pending
/// audio and backups use, so the cleanup buttons have a visible effect.
#[tauri::command(async)]
pub fn storage_status() -> crate::storage::StorageStatus {
    crate::storage::status()
}

#[tauri::command]
pub fn history_set_pinned(
    state: State<'_, AppState>,
    id: String,
    pinned: bool,
) -> Result<(), String> {
    state
        .history
        .as_ref()
        .ok_or("history disabled")?
        .set_pinned(&id, pinned)
        .map_err(|e| e.to_string())
}

/// Pin or unpin every entry matching the active filters (*Pin matched*), so a
/// whole search result can be kept out of the retention cleanup in one step.
#[tauri::command]
pub fn history_pin_filtered(
    state: State<'_, AppState>,
    filter: HistoryFilter,
    pinned: bool,
) -> Result<u64, String> {
    state
        .history
        .as_ref()
        .ok_or("history disabled")?
        .set_pinned_filtered(&filter, pinned)
        .map_err(|e| e.to_string())
}

/// Fix the stored text of one entry (a misheard word). The raw transcript is
/// left untouched, so "copy original" and the dictionary suggestions still work.
#[derive(Debug, Clone, Serialize)]
pub struct HistoryEditResult {
    pub entry: ovt_core::history::HistoryEntry,
    /// Names the correction taught the personal dictionary.
    pub learned: Vec<String>,
}

#[tauri::command]
pub fn history_update_text(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    text: String,
) -> Result<HistoryEditResult, String> {
    let history = state.history.as_ref().ok_or("history disabled")?;
    let before = history
        .get(&id)
        .map_err(|error| error.to_string())?
        .ok_or("history entry not found")?;
    let entry = history
        .update_final_text(&id, &text)
        .map_err(|error| error.to_string())?;
    // A correction made by hand is the strongest spelling signal there is, so
    // it feeds the same name detector that watches AI cleanup — when the user
    // has opted into automatic learning.
    let mut learned = Vec::new();
    let settings = state.config.snapshot()?;
    if settings.dictation.auto_learn_terms && !before.raw_text.trim().is_empty() {
        let existing: Vec<String> = state
            .dictionary
            .snapshot()
            .entries
            .into_iter()
            .map(|term| term.term)
            .collect();
        learned =
            ovt_core::dictionary::suggest_terms(&before.raw_text, &entry.final_text, &existing);
        if !learned.is_empty() {
            let entries: Vec<ovt_core::dictionary::DictEntry> = learned
                .iter()
                .map(|term| ovt_core::dictionary::DictEntry {
                    term: term.clone(),
                    hits: 1,
                })
                .collect();
            state
                .dictionary
                .merge(&entries)
                .map_err(|error| error.to_string())?;
        }
    }
    // The tray's recent-result labels show this text.
    crate::tray::update(&app);
    Ok(HistoryEditResult { entry, learned })
}

#[derive(Debug, Clone, Serialize)]
pub struct PendingRecord {
    pub id: String,
    pub created_at_ms: u64,
    pub mode: ovt_core::config::SessionMode,
    pub target_language: Option<String>,
    pub stage: String,
    pub attempts: u32,
    pub raw_text: String,
    pub final_text: String,
    pub error: Option<String>,
    pub has_audio: bool,
    pub delivery_uncertain: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct PendingCleanupResult {
    pub deleted_count: usize,
    pub freed_bytes: u64,
}

fn pending_record(task: ovt_core::pending::PendingTask) -> PendingRecord {
    let has_audio = crate::pending::resolve_audio_path(&app_data_dir(), &task.audio_path)
        .map(|path| path.is_file())
        .unwrap_or(false);
    PendingRecord {
        id: task.id,
        created_at_ms: task.created_at_ms,
        mode: task.mode,
        target_language: task.target_language,
        stage: task.status.as_str().to_string(),
        attempts: task.attempts,
        raw_text: task.raw_text,
        final_text: task.final_text,
        error: task.error,
        has_audio,
        delivery_uncertain: task.status == ovt_core::pending::PendingStatus::NeedsReview,
    }
}

/// Transcribe a saved audio file (voice memo, meeting clip) and keep the
/// result in history. Nothing is typed: the file is not tied to a target app,
/// so the entry lands as *needs review* and can be inserted from History.
#[tauri::command(async)]
pub async fn transcribe_audio_file(
    app: AppHandle,
) -> Result<Option<ovt_core::history::HistoryEntry>, String> {
    use tauri_plugin_dialog::DialogExt;
    let picker_app = app.clone();
    let picked = tauri::async_runtime::spawn_blocking(move || {
        picker_app
            .dialog()
            .file()
            .add_filter("Audio", &["mp3", "m4a", "wav", "flac", "ogg", "aac"])
            .blocking_pick_file()
    })
    .await
    .map_err(|error| error.to_string())?;
    let Some(file) = picked else {
        return Ok(None);
    };
    let path = file.into_path().map_err(|error| error.to_string())?;
    let entry = transcribe_audio_path(&app, &path, None, None).await?;
    Ok(Some(entry))
}

/// Shared by *Transcribe audio…* and *Transcribe again*: decode the file, run
/// it through recognition and cleanup, and store the result as *needs review*.
async fn transcribe_audio_path(
    app: &AppHandle,
    path: &std::path::Path,
    audio_path: Option<String>,
    app_name: Option<String>,
) -> Result<ovt_core::history::HistoryEntry, String> {
    let state = app.state::<AppState>();
    let settings = state.config.snapshot().map_err(|error| error.to_string())?;
    let providers = dictation::build_session_providers(
        &settings,
        ovt_core::config::SessionMode::Dictate,
        false,
    )?;
    // Decoding and resampling are CPU-bound; keep them off the async worker.
    let path = path.to_path_buf();
    let (wav, _peak) = tauri::async_runtime::spawn_blocking(move || {
        let (samples, rate) = crate::audio::decode_audio_file(&path)?;
        let (wav, peak) = crate::audio::to_wav(samples, rate);
        ovt_core::dictation::ensure_has_audio(peak)?;
        Ok::<_, ovt_core::Error>((wav, peak))
    })
    .await
    .map_err(|error| error.to_string())?
    .map_err(|error| error.to_string())?;
    let engine = ovt_core::dictation::DictationEngine::new(
        Some(providers.0),
        providers.1,
        settings,
        state.dictionary.snapshot(),
        state.history.clone(),
    );
    let input = ovt_core::dictation::DictationInput {
        wav,
        sample_rate: ovt_core::wav::TARGET_SAMPLE_RATE,
        mode: ovt_core::prompt::Mode::Dictate,
        app_name,
        window_title: None,
        caret_text: None,
        selection: None,
        target_language: None,
        audio_path,
        source_pending_id: None,
        apply_app_rules: false,
        allow_scratch_command: false,
    };
    let outcome = engine
        .process(input, |_| Err(ovt_core::Error::DeliverySkipped))
        .await
        .map_err(|error| error.to_string())?;
    let history = state
        .history
        .as_ref()
        .ok_or_else(|| "history is unavailable".to_string())?;
    history
        .set_delivery(&outcome.id, "needs_review")
        .map_err(|error| error.to_string())?;
    let entry = history
        .get(&outcome.id)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "the transcript was not saved".to_string())?;
    dictation::remember_result(&entry.final_text);
    crate::tray::update(app);
    Ok(entry)
}

/// Re-run recognition on an entry's kept recording. Switching to a better
/// model or another provider no longer means re-reading old dictations by
/// hand: the new transcript becomes its own *needs review* entry and the
/// original stays where it was.
#[tauri::command(async)]
pub async fn history_retranscribe(
    app: AppHandle,
    id: String,
) -> Result<Option<ovt_core::history::HistoryEntry>, String> {
    let (relative, app_name) = {
        let state = app.state::<AppState>();
        let entry = state
            .history
            .as_ref()
            .ok_or("history disabled")?
            .get(&id)
            .map_err(|error| error.to_string())?
            .ok_or("history entry not found")?;
        (entry.audio_path, entry.app_name)
    };
    let Some(relative) = relative else {
        return Err("this entry has no saved recording".into());
    };
    let source = crate::pending::resolve_history_audio(&app_data_dir(), &relative)
        .map_err(|error| error.to_string())?;
    if !source.exists() {
        return Err("the saved recording is no longer on disk".into());
    }
    // Copy first: deleting either entry's recording later must not break the
    // other one, and the new entry owns its own file.
    let target_relative = format!("audio/retranscribe-{}.wav", uuid::Uuid::new_v4());
    let target = app_data_dir().join(&target_relative);
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    std::fs::copy(&source, &target).map_err(|error| format!("copy the recording: {error}"))?;
    let result = transcribe_audio_path(&app, &target, Some(target_relative), app_name).await;
    if result.is_err() {
        // The new entry was never stored, so its copy would be an orphan file.
        let _ = std::fs::remove_file(&target);
    }
    result.map(Some)
}

/// Run the saved personalization pipeline (AI cleanup, formatting, snippets,
/// replacements and the dictionary) on sample text. Nothing is recorded, typed
/// or stored: Settings uses it to show what a take would become.
#[tauri::command]
pub async fn preview_cleanup(app: AppHandle, text: String) -> Result<String, String> {
    if text.trim().is_empty() {
        return Err("type some text to preview".into());
    }
    let app_for_setup = app.clone();
    let (engine, input) = tauri::async_runtime::spawn_blocking(move || {
        let state = app_for_setup.state::<AppState>();
        let settings = state.config.snapshot().map_err(|error| error.to_string())?;
        // Reading the provider key from the keychain blocks, so the engine is
        // built off the async worker.
        let llm = dictation::build_active_llm(&settings).ok();
        let mut input =
            ovt_core::dictation::DictationInput::new(Vec::new(), ovt_core::prompt::Mode::Dictate);
        input.apply_app_rules = false;
        let engine = ovt_core::dictation::DictationEngine::new(
            None,
            llm,
            settings,
            state.dictionary.snapshot(),
            None,
        );
        Ok::<_, String>((engine, input))
    })
    .await
    .map_err(|error| error.to_string())??;
    let mut preview = String::new();
    let outcome = engine
        .rewrite_raw(
            uuid::Uuid::new_v4().to_string(),
            text.trim().to_string(),
            input,
            |final_text| {
                preview = final_text.to_string();
                Ok(())
            },
        )
        .await
        .map_err(|error| error.to_string())?;
    Ok(if preview.is_empty() {
        outcome.final_text
    } else {
        preview
    })
}

#[tauri::command]
pub fn updater_status() -> crate::updater::UpdaterSnapshot {
    crate::updater::status()
}

#[tauri::command]
pub async fn updater_check(app: AppHandle) -> Result<crate::updater::UpdaterSnapshot, String> {
    Ok(crate::updater::check(&app, crate::updater::CheckKind::Manual).await)
}

/// Stop offering the release currently on screen until something newer ships.
#[tauri::command(async)]
pub async fn updater_skip(app: AppHandle) -> Result<crate::updater::UpdaterSnapshot, String> {
    crate::updater::skip(&app)
}

#[tauri::command]
pub async fn updater_install(app: AppHandle) -> Result<(), String> {
    crate::updater::install(&app).await
}

#[tauri::command]
pub fn updater_restart(app: AppHandle) -> Result<(), String> {
    crate::updater::restart(&app)
}

#[tauri::command]
pub async fn history_reprocess(
    app: AppHandle,
    id: String,
    mode: Option<String>,
    target_language: Option<String>,
    tone: Option<String>,
) -> Result<ovt_core::history::HistoryEntry, String> {
    let entry = dictation::reprocess_history(&app, id, mode, target_language, tone)
        .await
        .map_err(|e| e.to_string())?;
    // The new row is the newest recent result, so the tray labels change too.
    crate::tray::update(&app);
    Ok(entry)
}

/// Type text this app generated (today: a history summary) into the focused
/// app. Same focus hand-back and safety checks as *Insert again*, so the main
/// window steps aside instead of typing into itself.
#[tauri::command(async)]
pub fn insert_generated_text(app: AppHandle, text: String) -> Result<(), String> {
    dictation::insert_stored_text(&app, &text).map_err(|error| error.to_string())?;
    dictation::remember_result(&text);
    crate::tray::update(&app);
    Ok(())
}

#[derive(Debug, Clone, Serialize)]
pub struct HistorySummary {
    pub text: String,
    pub entries: u64,
}

/// *Summarize matched* on History: one LLM pass over the entries matching the
/// active filters. Nothing is recorded, so the summary can be read and copied.
#[tauri::command]
pub async fn history_summarize(
    app: AppHandle,
    filter: HistoryFilter,
) -> Result<HistorySummary, String> {
    let (text, entries) = dictation::summarize_history(&app, filter)
        .await
        .map_err(|error| error.to_string())?;
    Ok(HistorySummary { text, entries })
}

/// Type a stored entry into the app the user was in (*Insert again*). The
/// History sheet is part of this app, so focus has to be handed back first;
/// the command blocks on that hand-off and must not run on the main thread.
#[tauri::command(async)]
pub fn history_reinsert(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<(), String> {
    let entry = state
        .history
        .as_ref()
        .ok_or("history disabled")?
        .get(&id)
        .map_err(|e| e.to_string())?
        .ok_or("history entry not found")?;
    let text = if entry.final_text.trim().is_empty() {
        entry.raw_text
    } else {
        entry.final_text
    };
    dictation::insert_stored_text(&app, &text).map_err(|e| e.to_string())?;
    dictation::remember_result(&text);
    crate::tray::update(&app);
    Ok(())
}

#[tauri::command(async)]
pub fn history_export_audio(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<bool, String> {
    use tauri_plugin_dialog::DialogExt;
    let entry = state
        .history
        .as_ref()
        .ok_or("history disabled")?
        .get(&id)
        .map_err(|e| e.to_string())?
        .ok_or("history entry not found")?;
    let relative = entry
        .audio_path
        .ok_or("this history entry has no retained audio")?;
    let source = crate::pending::resolve_history_audio(&app_data_dir(), &relative)
        .map_err(|e| e.to_string())?;
    let bytes = std::fs::read(&source).map_err(|e| format!("read retained audio: {e}"))?;
    let Some(file) = app
        .dialog()
        .file()
        .add_filter("WAV audio", &["wav"])
        .set_file_name(format!("{id}.wav"))
        .blocking_save_file()
    else {
        return Ok(false);
    };
    let destination = file.into_path().map_err(|e| e.to_string())?;
    std::fs::write(destination, bytes).map_err(|e| format!("export audio: {e}"))?;
    Ok(true)
}

/// Largest retained recording the details sheet streams into the webview, so a
/// long take cannot turn into a hundred-megabyte IPC payload.
const MAX_PLAYBACK_BYTES: usize = 24 * 1024 * 1024;

/// Retained recording of a history entry, base64-encoded for the in-app
/// player. The stored file is 16 kHz mono WAV, so a normal take is a few
/// megabytes.
#[tauri::command(async)]
pub fn history_audio_playback(
    state: State<'_, AppState>,
    id: String,
) -> Result<Option<String>, String> {
    use base64::Engine as _;
    let entry = state
        .history
        .as_ref()
        .ok_or("history disabled")?
        .get(&id)
        .map_err(|e| e.to_string())?
        .ok_or("history entry not found")?;
    let Some(relative) = entry.audio_path else {
        return Ok(None);
    };
    let source = crate::pending::resolve_history_audio(&app_data_dir(), &relative)
        .map_err(|e| e.to_string())?;
    let meta = std::fs::metadata(&source).map_err(|e| format!("read retained audio: {e}"))?;
    if meta.len() > MAX_PLAYBACK_BYTES as u64 {
        return Err(
            "the recording is too long to play here — use Export audio and open it elsewhere"
                .into(),
        );
    }
    let bytes = std::fs::read(&source).map_err(|e| format!("read retained audio: {e}"))?;
    Ok(Some(
        base64::engine::general_purpose::STANDARD.encode(bytes),
    ))
}

/// Keep the text but drop the retained recording, e.g. once it has been
/// listened to and is no longer needed.
#[tauri::command(async)]
pub fn history_delete_audio(state: State<'_, AppState>, id: String) -> Result<bool, String> {
    let history = state.history.as_ref().ok_or("history disabled")?;
    let relative = history.clear_audio_path(&id).map_err(|e| e.to_string())?;
    let Some(relative) = relative else {
        return Ok(false);
    };
    if let Ok(path) = crate::pending::resolve_history_audio(&app_data_dir(), &relative) {
        match std::fs::remove_file(&path) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("delete retained audio: {error}")),
        }
    }
    Ok(true)
}

#[tauri::command(async)]
pub fn history_delete_all_audio(state: State<'_, AppState>) -> Result<u64, String> {
    let history = state.history.as_ref().ok_or("history disabled")?;
    let paths = history.audio_paths().map_err(|e| e.to_string())?;
    // Files first: if one cannot be removed, the entry keeps pointing at it so
    // the purge can be retried instead of leaking an unreferenced file.
    for relative in &paths {
        if let Ok(path) = crate::pending::resolve_history_audio(&app_data_dir(), relative) {
            match std::fs::remove_file(&path) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(format!("delete retained audio: {error}")),
            }
        }
    }
    history.clear_all_audio_paths().map_err(|e| e.to_string())?;
    Ok(paths.len() as u64)
}

#[tauri::command]
pub fn history_suggest_terms(
    state: State<'_, AppState>,
    id: String,
) -> Result<Vec<String>, String> {
    let entry = state
        .history
        .as_ref()
        .ok_or("history disabled")?
        .get(&id)
        .map_err(|e| e.to_string())?
        .ok_or("history entry not found")?;
    let existing: Vec<String> = state
        .dictionary
        .snapshot()
        .entries
        .into_iter()
        .map(|entry| entry.term)
        .collect();
    Ok(ovt_core::dictionary::suggest_terms(
        &entry.raw_text,
        &entry.final_text,
        &existing,
    ))
}

/// A deterministic "always replace this with that" rule for the correction in
/// a history entry, offered next to the vocabulary suggestion. Only modes that
/// apply replacements (dictation and notes) can produce one.
#[tauri::command]
pub fn history_suggest_replacement(
    state: State<'_, AppState>,
    id: String,
) -> Result<Option<ovt_core::config::Replacement>, String> {
    let entry = state
        .history
        .as_ref()
        .ok_or("history disabled")?
        .get(&id)
        .map_err(|e| e.to_string())?
        .ok_or("history entry not found")?;
    if entry.mode != "dictate" && entry.mode != "notes" {
        return Ok(None);
    }
    let existing: Vec<String> = state
        .config
        .snapshot()
        .map_err(|e| e.to_string())?
        .dictation
        .replacements
        .into_iter()
        .map(|rule| rule.from)
        .collect();
    Ok(ovt_core::dictionary::suggest_replacement(
        &entry.raw_text,
        &entry.final_text,
        &existing,
    ))
}

#[tauri::command]
pub fn history_add_to_dictionary(
    state: State<'_, AppState>,
    id: String,
    term: String,
) -> Result<ovt_core::dictionary::Dictionary, String> {
    let entry = state
        .history
        .as_ref()
        .ok_or("history disabled")?
        .get(&id)
        .map_err(|e| e.to_string())?
        .ok_or("history entry not found")?;
    if !entry.final_text.contains(&term) && !entry.raw_text.contains(&term) {
        return Err("the term does not occur in this history entry".into());
    }
    state.dictionary.add(&term).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn dictionary_list(state: State<'_, AppState>) -> Vec<ovt_core::dictionary::DictEntry> {
    state.dictionary.snapshot().entries
}

/// Save a history entry as a voice snippet: saying `trigger` later inserts this
/// exact text without an AI cleanup round trip.
#[tauri::command]
pub fn history_add_snippet(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    trigger: String,
) -> Result<Vec<ovt_core::config::Snippet>, String> {
    let entry = state
        .history
        .as_ref()
        .ok_or("history disabled")?
        .get(&id)
        .map_err(|e| e.to_string())?
        .ok_or("history entry not found")?;
    let text = if entry.final_text.trim().is_empty() {
        entry.raw_text
    } else {
        entry.final_text
    };
    if text.trim().is_empty() {
        return Err("this history entry has no text to save".into());
    }
    let trigger = trigger.trim();
    if trigger.is_empty() {
        return Err("a snippet needs a spoken cue".into());
    }
    if trigger.chars().count() > ovt_core::config::MAX_SNIPPET_TRIGGER_CHARS {
        return Err("the spoken cue is too long".into());
    }
    if text.chars().count() > ovt_core::config::MAX_SNIPPET_TEXT_CHARS {
        return Err("this history entry is too long to save as a snippet".into());
    }
    let mut settings = state.config.snapshot()?;
    if settings
        .dictation
        .snippets
        .iter()
        .any(|snippet| snippet.trigger.trim().eq_ignore_ascii_case(trigger))
    {
        return Err("a snippet with this cue already exists".into());
    }
    if settings.dictation.snippets.len() >= ovt_core::config::MAX_SNIPPETS {
        return Err("there is no room for more snippets".into());
    }
    settings.dictation.snippets.push(ovt_core::config::Snippet {
        trigger: trigger.to_string(),
        text,
    });
    let saved = state.config.save_general(settings)?;
    crate::tray::update(&app);
    let _ = app.emit("settings:changed", saved.clone());
    Ok(saved.dictation.snippets)
}

#[tauri::command]
pub fn dictionary_add(
    state: State<'_, AppState>,
    term: String,
) -> Result<Vec<ovt_core::dictionary::DictEntry>, String> {
    state
        .dictionary
        .add(&term)
        .map(|dictionary| dictionary.entries)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn dictionary_rename(
    state: State<'_, AppState>,
    old_term: String,
    new_term: String,
) -> Result<Vec<ovt_core::dictionary::DictEntry>, String> {
    state
        .dictionary
        .rename(&old_term, &new_term)
        .map(|dictionary| dictionary.entries)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn dictionary_remove(
    state: State<'_, AppState>,
    term: String,
) -> Result<Vec<ovt_core::dictionary::DictEntry>, String> {
    state
        .dictionary
        .delete(&term)
        .map(|dictionary| dictionary.entries)
        .map_err(|e| e.to_string())
}

#[derive(Debug, Serialize)]
pub struct DictionaryImport {
    pub entries: Vec<ovt_core::dictionary::DictEntry>,
    /// New terms added; duplicates already present are skipped.
    pub added: usize,
}

/// Import a term list into the personal dictionary: one term per line,
/// optionally `term, hits`. Async because the file picker blocks.
#[tauri::command(async)]
pub fn dictionary_import(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<DictionaryImport, String> {
    use tauri_plugin_dialog::DialogExt;
    let Some(file) = app
        .dialog()
        .file()
        .add_filter("Term list", &["csv", "txt"])
        .blocking_pick_file()
    else {
        return Ok(DictionaryImport {
            entries: state.dictionary.snapshot().entries,
            added: 0,
        });
    };
    let path = file.into_path().map_err(|error| error.to_string())?;
    let bytes = std::fs::read(&path).map_err(|error| format!("read term list: {error}"))?;
    if bytes.len() > 1_000_000 {
        return Err("the term list is larger than 1 MB".into());
    }
    let parsed = ovt_core::dictionary::parse_term_list(&String::from_utf8_lossy(&bytes));
    let added = state.dictionary.merge(&parsed).map_err(|e| e.to_string())?;
    Ok(DictionaryImport {
        entries: state.dictionary.snapshot().entries,
        added,
    })
}

#[tauri::command(async)]
pub fn dictionary_export(app: AppHandle, state: State<'_, AppState>) -> Result<bool, String> {
    use tauri_plugin_dialog::DialogExt;
    let content = ovt_core::dictionary::render_term_list(&state.dictionary.snapshot().entries);
    let Some(file) = app
        .dialog()
        .file()
        .add_filter("Term list", &["csv", "txt"])
        .set_file_name("oh-my-voice-type-dictionary.csv")
        .blocking_save_file()
    else {
        return Ok(false);
    };
    let path = file.into_path().map_err(|error| error.to_string())?;
    std::fs::write(path, content).map_err(|error| format!("write term list: {error}"))?;
    Ok(true)
}

#[tauri::command]
pub fn pending_list(state: State<'_, AppState>) -> Result<Vec<PendingRecord>, String> {
    state
        .pending
        .as_ref()
        .ok_or("pending queue disabled")?
        .list()
        .map(|tasks| tasks.into_iter().map(pending_record).collect())
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn pending_stats(state: State<'_, AppState>) -> Result<crate::pending::PendingStats, String> {
    let pending = state.pending.as_ref().ok_or("pending queue disabled")?;
    let tasks = pending.list().map_err(|e| e.to_string())?;
    let mut bytes = 0u64;
    for task in &tasks {
        if let Ok(path) = crate::pending::resolve_audio_path(&app_data_dir(), &task.audio_path) {
            bytes = bytes.saturating_add(std::fs::metadata(path).map(|m| m.len()).unwrap_or(0));
        }
    }
    Ok(crate::pending::PendingStats {
        count: tasks.len(),
        bytes,
    })
}

#[tauri::command]
pub async fn pending_retry(app: AppHandle, id: String) -> Result<PendingRecord, String> {
    dictation::retry_pending(&app, id)
        .await
        .map(pending_record)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn pending_copy(state: State<'_, AppState>, id: String) -> Result<(), String> {
    let task = state
        .pending
        .as_ref()
        .ok_or("pending queue disabled")?
        .get(&id)
        .map_err(|e| e.to_string())?
        .ok_or("pending task not found")?;
    let text = if task.final_text.is_empty() {
        task.raw_text
    } else {
        task.final_text
    };
    if text.is_empty() {
        return Err("this task has no processed text to copy".into());
    }
    state
        .inserters
        .inserter
        .copy(&text)
        .map_err(|e| e.to_string())
}

/// Type a recovered result into the app the user came from (*Insert now* on
/// the recovery list). The row is dropped only after the insertion succeeded,
/// so a failed hand-off keeps the text recoverable.
#[tauri::command(async)]
pub fn pending_insert(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<(), String> {
    let pending = state.pending.as_ref().ok_or("pending queue disabled")?;
    let task = pending
        .get(&id)
        .map_err(|e| e.to_string())?
        .ok_or("pending task not found")?;
    let text = if task.final_text.trim().is_empty() {
        task.raw_text.clone()
    } else {
        task.final_text.clone()
    };
    if text.trim().is_empty() {
        return Err("this task has no processed text to insert".into());
    }
    dictation::insert_stored_text(&app, &text).map_err(|e| e.to_string())?;
    pending.delete(&id).map_err(|e| e.to_string())?;
    if let Ok(path) = crate::pending::resolve_audio_path(&app_data_dir(), &task.audio_path) {
        let _ = std::fs::remove_file(path);
    }
    // The history row said "not delivered"; it is delivered now.
    if let Some(history) = &state.history {
        let _ = history.set_delivery_for_pending(&id, "inserted");
    }
    notify_pending_changed(&app, &state);
    Ok(())
}

#[tauri::command]
pub fn pending_discard(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<(), String> {
    let deleted = state
        .pending
        .as_ref()
        .ok_or("pending queue disabled")?
        .delete(&id)
        .map_err(|e| e.to_string());
    // Refresh even when the row was already gone, so a stale count clears.
    notify_pending_changed(&app, &state);
    let task = deleted?.ok_or("pending task not found")?;
    if let Ok(path) = crate::pending::resolve_audio_path(&app_data_dir(), &task.audio_path) {
        let _ = std::fs::remove_file(path);
    }
    Ok(())
}

#[tauri::command]
pub fn pending_cleanup(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<PendingCleanupResult, String> {
    let result = pending_cleanup_inner(&state);
    notify_pending_changed(&app, &state);
    result
}

fn pending_cleanup_inner(state: &AppState) -> Result<PendingCleanupResult, String> {
    let pending = state.pending.as_ref().ok_or("pending queue disabled")?;
    let tasks = pending.list().map_err(|e| e.to_string())?;
    let deleted_count = tasks.len();
    let mut freed_bytes = 0u64;
    for task in tasks {
        pending.delete(&task.id).map_err(|e| e.to_string())?;
        if let Ok(path) = crate::pending::resolve_audio_path(&app_data_dir(), &task.audio_path) {
            if let Ok(metadata) = std::fs::metadata(&path) {
                freed_bytes = freed_bytes.saturating_add(metadata.len());
            }
            let _ = std::fs::remove_file(path);
        }
    }
    Ok(PendingCleanupResult {
        deleted_count,
        freed_bytes,
    })
}

#[tauri::command]
pub fn copy_text(state: State<'_, AppState>, text: String) -> Result<(), String> {
    state
        .inserters
        .inserter
        .copy(&text)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn api_status(state: State<'_, AppState>) -> Result<serde_json::Value, String> {
    serde_json::to_value(state.config.status()?).map_err(|e| e.to_string())
}

/// A short, redacted snapshot for a bug report: versions, platform, the active
/// providers and the counts that usually explain a problem. API keys,
/// transcripts and clipboard contents are never included.
#[tauri::command]
pub fn diagnostics(state: State<'_, AppState>) -> Result<String, String> {
    let settings = state.config.snapshot()?;
    let history = state
        .history
        .as_ref()
        .and_then(|repo| repo.count().ok())
        .unwrap_or(0);
    let pending = state
        .pending
        .as_ref()
        .and_then(|repo| repo.list().ok())
        .map_or(0, |tasks| tasks.len());
    let dictation = if dictation::is_active() {
        "active"
    } else if state.paused.load(Ordering::Relaxed) {
        "paused"
    } else {
        "idle"
    };
    Ok(diagnostics_text(&settings, history, pending, dictation))
}

/// Format the snapshot; separate from the command so a test can prove that a
/// credential hint, key or profile id never leaks into it.
fn diagnostics_text(settings: &Settings, history: u64, pending: usize, dictation: &str) -> String {
    let asr = settings
        .asr_profiles
        .iter()
        .find(|profile| Some(&profile.id) == settings.active_asr_profile_id.as_ref());
    let llm = settings
        .llm_profiles
        .iter()
        .find(|profile| Some(&profile.id) == settings.active_llm_profile_id.as_ref());
    let asr_line = asr.map_or_else(
        || "none selected".to_string(),
        |profile| {
            format!(
                "{} · {} · {}",
                profile.engine.label(),
                profile.label,
                profile
                    .resolved_model()
                    .unwrap_or_else(|| "no model".into()),
            )
        },
    );
    let llm_line = llm.map_or_else(
        || "none selected".to_string(),
        |profile| {
            format!(
                "{} · {}",
                profile.label,
                profile
                    .resolved_model()
                    .unwrap_or_else(|| "no model".into()),
            )
        },
    );
    [
        format!(
            "oh-my-voice-type {} ({} {})",
            env!("CARGO_PKG_VERSION"),
            std::env::consts::OS,
            std::env::consts::ARCH,
        ),
        format!("ASR: {asr_line}"),
        format!("LLM: {llm_line}"),
        format!("History: {history} entries · {pending} interrupted"),
        format!(
            "Dictation: {dictation} · cleanup {} · language {}",
            if settings.dictation.cleanup_enabled {
                "on"
            } else {
                "off"
            },
            settings.dictation.language.as_deref().unwrap_or("auto"),
        ),
        format!(
            "UI: {} · {} · hotkey {}",
            settings.ui.locale, settings.ui.theme, settings.hotkey.dictate,
        ),
    ]
    .join("\n")
}

#[tauri::command]
pub fn save_asr_profile(
    state: State<'_, AppState>,
    profile: AsrProfile,
    api_key: Option<String>,
    confirm_host_change: bool,
) -> Result<Settings, String> {
    state
        .config
        .save_asr_profile(profile, api_key, confirm_host_change)
}

#[tauri::command]
pub fn save_llm_profile(
    state: State<'_, AppState>,
    profile: LlmProfile,
    api_key: Option<String>,
    confirm_host_change: bool,
) -> Result<Settings, String> {
    state
        .config
        .save_llm_profile(profile, api_key, confirm_host_change)
}

#[tauri::command]
pub fn delete_profile(
    state: State<'_, AppState>,
    role: ProfileRole,
    id: String,
) -> Result<Settings, String> {
    state.config.delete_profile(role, id)
}

#[tauri::command]
pub fn set_active_profile(
    state: State<'_, AppState>,
    role: ProfileRole,
    id: String,
) -> Result<Settings, String> {
    state.config.set_active_profile(role, id)
}

// Commands that open a blocking file dialog must not run on the main thread
// (where plain sync commands run): the dialog needs the main event loop, so the
// app froze. `async` moves them onto the runtime's worker threads.
#[tauri::command(async)]
pub fn export_config(app: AppHandle, state: State<'_, AppState>) -> Result<bool, String> {
    use tauri_plugin_dialog::DialogExt;
    let Some(file) = app
        .dialog()
        .file()
        .add_filter("oh-my-voice-type config", &["json"])
        .blocking_save_file()
    else {
        return Ok(false);
    };
    let path = file.into_path().map_err(|e| e.to_string())?;
    state.config.export_to(&path)?;
    Ok(true)
}

#[tauri::command(async)]
pub fn import_config(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Option<Settings>, String> {
    use tauri_plugin_dialog::DialogExt;
    let Some(file) = app
        .dialog()
        .file()
        .add_filter("oh-my-voice-type config", &["json"])
        .blocking_pick_file()
    else {
        return Ok(None);
    };
    let path = file.into_path().map_err(|e| e.to_string())?;
    let previous = state.config.snapshot()?;
    let imported = state.config.import_from(&path)?;
    if let Err(error) = apply_launch_at_login(
        &app,
        previous.ui.launch_at_login,
        imported.ui.launch_at_login,
    ) {
        tracing::warn!(%error, "imported settings could not update launch at login");
    }
    Ok(Some(imported))
}

/// *Export personalization*: snippets, replacement rules and app rules as one
/// portable file. Provider keys, history and window preferences stay out, so
/// the file is safe to hand to another machine.
#[tauri::command(async)]
pub fn export_personalization(app: AppHandle, state: State<'_, AppState>) -> Result<bool, String> {
    use tauri_plugin_dialog::DialogExt;
    let settings = state.config.snapshot()?;
    let file = ovt_core::config::PersonalizationFile::new(
        settings.dictation.snippets,
        settings.dictation.replacements,
        settings.dictation.app_tones,
    );
    let Some(path) = app
        .dialog()
        .file()
        .add_filter("oh-my-voice-type personalization", &["json"])
        .set_file_name("oh-my-voice-type-personalization.json")
        .blocking_save_file()
    else {
        return Ok(false);
    };
    let path = path.into_path().map_err(|error| error.to_string())?;
    let json = serde_json::to_string_pretty(&file).map_err(|error| error.to_string())?;
    std::fs::write(path, json).map_err(|error| format!("write personalization file: {error}"))?;
    Ok(true)
}

#[derive(Debug, Clone, Serialize)]
pub struct PersonalizationImport {
    pub snippets: u64,
    pub replacements: u64,
    pub app_rules: u64,
}

/// *Import personalization*: merges a pack into the current settings. A cue,
/// replacement source or app that already exists keeps the local version, so
/// importing the same file twice changes nothing the second time.
#[tauri::command(async)]
pub fn import_personalization(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Option<PersonalizationImport>, String> {
    use tauri_plugin_dialog::DialogExt;
    let Some(file) = app
        .dialog()
        .file()
        .add_filter("oh-my-voice-type personalization", &["json"])
        .blocking_pick_file()
    else {
        return Ok(None);
    };
    let path = file.into_path().map_err(|error| error.to_string())?;
    let metadata = std::fs::metadata(&path)
        .map_err(|error| format!("cannot open personalization file: {error}"))?;
    if metadata.len() > 1024 * 1024 {
        return Err("personalization file is larger than 1 MiB".into());
    }
    let json = std::fs::read_to_string(&path)
        .map_err(|error| format!("read personalization file: {error}"))?;
    let parsed = ovt_core::config::PersonalizationFile::parse(&json).map_err(|e| e.to_string())?;
    let mut settings = state.config.snapshot()?;
    let summary = PersonalizationImport {
        snippets: ovt_core::config::merge_snippets(
            &mut settings.dictation.snippets,
            &parsed.snippets,
        ),
        replacements: ovt_core::config::merge_replacements(
            &mut settings.dictation.replacements,
            &parsed.replacements,
        ),
        app_rules: ovt_core::config::merge_app_rules(
            &mut settings.dictation.app_tones,
            &parsed.app_rules,
        ),
    };
    if summary.snippets + summary.replacements + summary.app_rules > 0 {
        let saved = state.config.save_general(settings)?;
        crate::tray::update(&app);
        let _ = app.emit("settings:changed", saved);
    }
    Ok(Some(summary))
}

#[tauri::command]
pub async fn test_profile(
    state: State<'_, AppState>,
    role: ProfileRole,
    id: String,
    mode: TestMode,
) -> Result<ProfileTestResult, String> {
    let started = Instant::now();
    let settings = state.config.snapshot()?;
    let (base_url, credential_id, is_local, asr, llm) = match role {
        ProfileRole::Asr => {
            let profile = settings
                .asr_profiles
                .iter()
                .find(|profile| profile.id == id)
                .ok_or("ASR profile not found")?;
            (
                profile
                    .resolved_base_url()
                    .ok_or("ASR endpoint is not configured")?,
                profile.credential_id.clone(),
                profile.is_local(),
                Some(profile.clone()),
                None,
            )
        }
        ProfileRole::Llm => {
            let profile = settings
                .llm_profiles
                .iter()
                .find(|profile| profile.id == id)
                .ok_or("LLM profile not found")?;
            (
                profile
                    .resolved_base_url()
                    .ok_or("LLM endpoint is not configured")?,
                profile.credential_id.clone(),
                profile.is_local(),
                None,
                Some(profile.clone()),
            )
        }
    };
    let key = match credential_id {
        Some(cred_id) => {
            let vault: Arc<dyn CredentialStore> = Arc::new(SystemCredentialStore);
            vault
                .load(&cred_id)
                .map_err(|e| e.to_string())?
                .ok_or("bound API key is missing")?
        }
        None if is_local => String::new(),
        None => return Err("profile has no API key".into()),
    };

    let result: Result<ProfileTestResult, String> = match mode {
        TestMode::Check => {
            let primary = ovt_core::providers::http_client();
            let direct = ovt_core::providers::direct_http_client();
            let response = ovt_core::providers::send_with_proxy_fallback(
                &primary,
                &direct,
                "endpoint check",
                |http| Ok(http.get(&base_url)),
            )
            .await
            .map_err(|e| format!("endpoint is not reachable: {e}"))?;
            Ok(ProfileTestResult {
                ok: true,
                verified: false,
                message: format!(
                    "endpoint reachable (HTTP {}); key not verified",
                    response.status().as_u16()
                ),
                elapsed_ms: started.elapsed().as_millis(),
            })
        }
        TestMode::Request => {
            let result = tokio::time::timeout(std::time::Duration::from_secs(45), async {
                if let Some(profile) = asr {
                    let provider = dictation::build_asr(&profile, &key)
                        .ok_or("ASR profile is not configured")?;
                    let samples = vec![0.0; ovt_core::wav::TARGET_SAMPLE_RATE as usize];
                    let audio = ovt_core::wav::encode_wav_16k_mono(
                        &samples,
                        ovt_core::wav::TARGET_SAMPLE_RATE,
                    )
                    .map_err(|e| e.to_string())?;
                    provider
                        .transcribe(TranscribeRequest {
                            audio,
                            ..TranscribeRequest::default()
                        })
                        .await
                        .map(|_| "ASR test request accepted".to_string())
                        .map_err(|e| e.to_string())
                } else if let Some(profile) = llm {
                    let provider = dictation::build_llm(&profile, &key)
                        .ok_or("LLM profile is not configured")?;
                    provider
                        .complete(CleanupRequest {
                            system: "Connection test only.".into(),
                            user: "Reply with OK.".into(),
                            max_tokens: 16,
                            temperature: 0.2,
                        })
                        .await
                        .map(|_| "LLM test request accepted".to_string())
                        .map_err(|e| e.to_string())
                } else {
                    Err("profile not found".to_string())
                }
            })
            .await
            .map_err(|_| "test request timed out".to_string())??;
            Ok(ProfileTestResult {
                ok: true,
                verified: true,
                message: result,
                elapsed_ms: started.elapsed().as_millis(),
            })
        }
    };
    result.map_err(|message| {
        let state = if message.contains("authentication failed") {
            "authentication failed"
        } else if message.contains("rate limited") {
            "rate limited"
        } else {
            "test failed"
        };
        format!("{state}: {message}")
    })
}

#[derive(Debug, Clone, Deserialize)]
pub struct ListModelsArgs {
    pub role: ProfileRole,
    pub protocol: ovt_core::providers::models::ModelListProtocol,
    pub base_url: Option<String>,
    #[serde(default)]
    pub allow_insecure_http: bool,
    #[serde(default)]
    pub allow_unfiltered_fallback: bool,
    pub api_key: Option<String>,
    pub profile_id: Option<String>,
}

fn url_host(url: &str) -> Option<String> {
    reqwest::Url::parse(url.trim())
        .ok()?
        .host_str()
        .map(|h| h.to_ascii_lowercase())
}

#[tauri::command]
pub async fn list_models(
    state: State<'_, AppState>,
    args: ListModelsArgs,
) -> Result<ovt_core::providers::models::ModelListResponse, String> {
    use ovt_core::providers::models::{fetch_models, ModelListRequest, ModelListRole};

    let settings = state.config.snapshot()?;
    let saved_profile_info = args
        .profile_id
        .as_deref()
        .and_then(|profile_id| match args.role {
            ProfileRole::Asr => settings
                .asr_profiles
                .iter()
                .find(|item| item.id == profile_id)
                .map(|p| (p.resolved_base_url(), p.credential_id.clone(), p.is_local())),
            ProfileRole::Llm => settings
                .llm_profiles
                .iter()
                .find(|item| item.id == profile_id)
                .map(|p| (p.resolved_base_url(), p.credential_id.clone(), p.is_local())),
        });

    let resolved_url = args
        .base_url
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .or_else(|| {
            saved_profile_info
                .as_ref()
                .and_then(|(url, _, _)| url.clone())
        })
        .ok_or_else(|| "endpoint base URL is required to fetch models".to_string())?;

    let key = if let Some(explicit) = args
        .api_key
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        explicit.to_string()
    } else if args.profile_id.is_some() {
        let (saved_url, credential_id, local) = saved_profile_info.ok_or("profile not found")?;
        let saved_host = saved_url.as_deref().and_then(url_host);
        let target_host = url_host(&resolved_url);
        if saved_host != target_host && !local {
            return Err("enter an API key or save the new host before fetching models".into());
        }
        if local {
            // A server on this machine normally lists models without a key.
            String::new()
        } else {
            let credential_id =
                credential_id.ok_or("enter an API key to fetch available models")?;
            let vault: Arc<dyn CredentialStore> = Arc::new(SystemCredentialStore);
            vault
                .load(&credential_id)
                .map_err(|e| e.to_string())?
                .ok_or("bound API key is missing")?
        }
    } else {
        return Err("enter an API key to fetch available models".into());
    };

    let request = ModelListRequest {
        role: match args.role {
            ProfileRole::Asr => ModelListRole::Asr,
            ProfileRole::Llm => ModelListRole::Llm,
        },
        protocol: args.protocol,
        base_url: resolved_url,
        allow_insecure_http: args.allow_insecure_http,
        allow_unfiltered_fallback: args.allow_unfiltered_fallback,
    };
    tokio::time::timeout(
        std::time::Duration::from_secs(20),
        fetch_models(&request, &key),
    )
    .await
    .map_err(|_| "fetching models timed out".to_string())?
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn open_settings_folder() -> Result<(), String> {
    let path = app_data_dir().display().to_string();
    open_path(&path).map_err(|e| e.to_string())
}

/// Settings → About: *Open logs*. Creates the folder first so the button works
/// on a fresh install where nothing has been logged yet.
#[tauri::command]
pub fn open_logs_folder() -> Result<(), String> {
    let path = app_data_dir().join("logs");
    std::fs::create_dir_all(&path).map_err(|error| error.to_string())?;
    open_path(&path.display().to_string()).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn open_external_url(app: AppHandle, url: String) -> Result<(), String> {
    let trimmed = url.trim();
    let parsed = reqwest::Url::parse(trimmed).map_err(|_| "invalid URL".to_string())?;
    if parsed.scheme() != "https" || parsed.host_str().is_none() {
        return Err("only https URLs can be opened externally".into());
    }
    use tauri_plugin_shell::ShellExt;
    #[allow(deprecated)]
    app.shell()
        .open(parsed.as_str(), None)
        .map_err(|e| e.to_string())
}

/// Keep the OS login item in sync with the saved setting.
fn apply_launch_at_login(app: &AppHandle, previous: bool, next: bool) -> Result<(), String> {
    if previous == next {
        return Ok(());
    }
    use tauri_plugin_autostart::ManagerExt;
    let autolaunch = app.autolaunch();
    let result = if next {
        autolaunch.enable()
    } else {
        autolaunch.disable()
    };
    result.map_err(|error| format!("launch at login could not be changed: {error}"))
}

fn remove_history_audio(relative: &str) {
    if let Ok(path) = crate::pending::resolve_history_audio(&app_data_dir(), relative) {
        let _ = std::fs::remove_file(path);
    }
}

fn open_path(path: &str) -> ovt_core::Result<()> {
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("explorer")
            .arg(path)
            .spawn()
            .map(|_| ())
            .map_err(|e| ovt_core::Error::Unsupported(e.to_string()))
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(path)
            .spawn()
            .map(|_| ())
            .map_err(|e| ovt_core::Error::Unsupported(e.to_string()))
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let _ = path;
        Err(ovt_core::Error::Unsupported("file manager".into()))
    }
}

pub fn bootstrap(app: &AppHandle) -> ovt_core::Result<()> {
    let dir = app_data_dir();
    std::fs::create_dir_all(&dir)
        .map_err(|e| ovt_core::Error::Config(format!("app data dir: {e}")))?;
    let (config, reset_error) =
        ConfigStore::load_or_reset(dir.join("settings.json"), Arc::new(SystemCredentialStore))
            .map_err(ovt_core::Error::Config)?;
    let config = Arc::new(config);
    if let Some(error) = reset_error {
        use tauri_plugin_dialog::DialogExt;
        app.dialog()
            .message(format!(
                "Settings could not be loaded and were reset to defaults. A copy of the broken file was kept next to it as settings.invalid.backup*.json.\n\n{error}"
            ))
            .blocking_show();
    }
    let settings = config.snapshot().map_err(ovt_core::Error::Config)?;
    let history = match ovt_core::history::HistoryRepo::open(&dir.join("history.db")) {
        Ok(repo) => {
            let repo = Arc::new(repo);
            match repo.prune_with_audio(&settings.history, ovt_core::dictation::unix_now_ms()) {
                Ok(paths) => {
                    for path in paths {
                        remove_history_audio(&path);
                    }
                }
                Err(error) => eprintln!("history retention failed: {error}"),
            }
            Some(repo)
        }
        Err(error) => {
            eprintln!("history unavailable: {error}");
            None
        }
    };
    let pending = match crate::pending::PendingRepo::open(&dir.join("history.db")) {
        Ok(repo) => {
            let repo = Arc::new(repo);
            let now = ovt_core::dictation::unix_now_ms();
            if let Err(error) = repo.recover_interrupted(now) {
                eprintln!("pending recovery failed: {error}");
            }
            if let Ok(expired) = repo.expired(now, settings.history.pending_retention_days) {
                for task in expired {
                    let _ = repo.delete(&task.id);
                    if let Ok(path) = crate::pending::resolve_audio_path(&dir, &task.audio_path) {
                        let _ = std::fs::remove_file(path);
                    }
                }
            }
            Some(repo)
        }
        Err(error) => {
            eprintln!("pending queue unavailable: {error}");
            None
        }
    };
    let dictionary = Arc::new(
        crate::personalization::DictionaryStore::load(dir.join("dictionary.json"))
            .map_err(|error| ovt_core::Error::Config(error.to_string()))?,
    );
    app.manage(AppState {
        config,
        history,
        pending,
        dictionary,
        hotkey: std::sync::Mutex::new(Vec::new()),
        inserters: platform::Inserters::new(),
        paused: AtomicBool::new(false),
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{diagnostics_text, timed_pause_over};
    use ovt_core::config::{AsrProfile, LlmProfile, Settings};

    #[test]
    fn a_timed_pause_ends_on_the_wall_clock_unless_replaced() {
        // Due at 10_000: not before, then at or after (also after a long sleep).
        assert!(!timed_pause_over(10_000, 10_000, 9_999));
        assert!(timed_pause_over(10_000, 10_000, 10_000));
        assert!(timed_pause_over(10_000, 10_000, 99_000_000));
        // A manual resume (0) or a newer pause owns the switch.
        assert!(!timed_pause_over(0, 10_000, 20_000));
        assert!(!timed_pause_over(50_000, 10_000, 20_000));
    }

    #[test]
    fn diagnostics_never_include_credentials() {
        let mut settings = Settings::default();
        let mut asr = AsrProfile {
            id: "asr-1".into(),
            label: "Custom ASR".into(),
            credential_id: Some("credential-asr".into()),
            credential_hint: Some("sk-secret-asr".into()),
            ..AsrProfile::default()
        };
        asr.model = Some("whisper-1".into());
        settings.asr_profiles = vec![asr];
        settings.active_asr_profile_id = Some("asr-1".into());
        let mut llm = LlmProfile {
            id: "llm-1".into(),
            label: "Local LLM".into(),
            credential_hint: Some("gsk-secret-llm".into()),
            ..LlmProfile::default()
        };
        llm.model = Some("llama".into());
        settings.llm_profiles = vec![llm];
        settings.active_llm_profile_id = Some("llm-1".into());

        let text = diagnostics_text(&settings, 12, 1, "idle");
        assert!(text.contains("whisper-1"), "{text}");
        assert!(
            text.contains("History: 12 entries · 1 interrupted"),
            "{text}"
        );
        assert!(!text.contains("sk-secret"), "{text}");
        assert!(!text.contains("gsk-secret"), "{text}");
        assert!(!text.contains("credential-asr"), "{text}");
    }
}
