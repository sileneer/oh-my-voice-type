//! Background recovery for interrupted takes. A session that fails because the
//! network or the provider is down lands in the pending queue; this worker
//! retries it with a backoff, so a finished recording is not lost just because
//! the user never opened History to press Retry. Recovery never types into
//! another app: a recovered take is stored as *needs review*.

use crate::commands::AppState;
use crate::{commands, dictation};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};

/// How often the queue is inspected. The backoff between attempts lives in
/// `ovt_core::pending`, so this only decides how quickly a due task is picked.
const TICK: Duration = Duration::from_secs(15);

pub fn init(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(TICK).await;
            match recover_once(&app).await {
                Ok(Some(task)) => {
                    let _ = app.emit(
                        "pending:recovered",
                        serde_json::json!({
                            "final_text": task.final_text,
                            "mode": task.mode.as_str(),
                            "app_name": task.app_name,
                            // An app kept out of history leaves the text on
                            // the recovery list instead.
                            "in_history": task.status == ovt_core::pending::PendingStatus::Completed,
                        }),
                    );
                    // The toast lives in the main window; when that window is
                    // not in front, the pill is the only visible surface.
                    if !main_window_focused(&app) {
                        dictation::pill_show(&app);
                    }
                }
                Ok(None) => {}
                Err(error) => eprintln!("pending recovery skipped: {error}"),
            }
        }
    });
}

/// One automatic attempt at the oldest due task. Returns the recovered task
/// when it succeeded, so the caller can tell the user.
async fn recover_once(app: &AppHandle) -> ovt_core::Result<Option<ovt_core::pending::PendingTask>> {
    // A live take owns the microphone and the providers; recovery waits.
    if dictation::is_active() {
        return Ok(None);
    }
    let state = app.state::<AppState>();
    let settings = state.config.snapshot().map_err(ovt_core::Error::Config)?;
    if !settings.history.auto_recover_pending {
        return Ok(None);
    }
    let Some(pending) = state.pending.as_ref() else {
        return Ok(None);
    };
    let tasks = pending.list()?;
    let Some(task) =
        ovt_core::pending::auto_retry_candidate(&tasks, ovt_core::dictation::unix_now_ms())
    else {
        return Ok(None);
    };
    // A take whose recording disappeared cannot be transcribed again; leave it
    // for the user to discard instead of burning an attempt on it.
    if task.raw_text.is_empty() {
        let audio =
            crate::pending::resolve_audio_path(&commands::app_data_dir(), &task.audio_path)?;
        if !audio.exists() {
            return Ok(None);
        }
    }
    match dictation::retry_pending(app, task.id.clone()).await {
        Ok(task) => Ok(Some(task)),
        Err(error) => {
            // The failure is already stored on the task (with a fresh
            // timestamp), so the backoff simply continues.
            eprintln!("pending recovery attempt failed: {error}");
            Ok(None)
        }
    }
}

/// Whether the main window is in front, so its toast will actually be seen.
fn main_window_focused(app: &AppHandle) -> bool {
    app.get_webview_window("main")
        .and_then(|window| window.is_focused().ok())
        .unwrap_or(false)
}
