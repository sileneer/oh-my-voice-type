//! oh-my-voice-type desktop app: Tauri 2 host over `ovt-core`.

mod audio;
mod backup;
mod commands;
mod config_store;
mod dictation;
mod keys;
mod pending;
mod personalization;
mod platform;
mod recovery;
mod storage;
mod tray;
mod updater;

use tauri::{AppHandle, Emitter, Manager, RunEvent, WindowEvent};
use tauri_plugin_window_state::StateFlags;

/// Log to a file next to the data so a bug report can include what happened,
/// and fall back to stderr when the folder is unavailable (or the app has no
/// write access). The file is rotated at startup, so a long-running session
/// cannot grow it without bound between launches.
fn init_logging() {
    let filter = || {
        tracing_subscriber::EnvFilter::try_from_default_env()
            // Targets are module paths; "ovt=info" matched none of them,
            // so the app logged nothing by default.
            .unwrap_or_else(|_| "ovt_desktop_lib=info,ovt_core=info".into())
    };
    let dir = commands::app_data_dir().join("logs");
    let file = std::fs::create_dir_all(&dir).ok().and_then(|_| {
        let path = dir.join("ovt.log");
        rotate_log(&path);
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .ok()
    });
    match file {
        Some(file) => {
            tracing_subscriber::fmt()
                .with_env_filter(filter())
                // A file viewer shows escape codes as garbage.
                .with_ansi(false)
                .with_writer(LogWriter(std::sync::Arc::new(std::sync::Mutex::new(file))))
                .init();
        }
        None => {
            tracing_subscriber::fmt().with_env_filter(filter()).init();
        }
    }
}

/// Keep one previous log; 2 MB at startup is plenty for a desktop app.
fn rotate_log(path: &std::path::Path) {
    const MAX: u64 = 2 * 1024 * 1024;
    if !std::fs::metadata(path).is_ok_and(|meta| meta.len() > MAX) {
        return;
    }
    let previous = path.with_extension("log.1");
    let _ = std::fs::remove_file(&previous);
    let _ = std::fs::rename(path, &previous);
}

#[derive(Clone)]
struct LogWriter(std::sync::Arc<std::sync::Mutex<std::fs::File>>);

impl std::io::Write for LogWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        // Keep the terminal useful during `tauri dev`; a failed console write
        // must never break the log file.
        let _ = std::io::stderr().write_all(buf);
        self.0
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .write(buf)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.0
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .flush()
    }
}

impl<'a> tracing_subscriber::fmt::writer::MakeWriter<'a> for LogWriter {
    type Writer = LogWriter;

    fn make_writer(&'a self) -> Self::Writer {
        self.clone()
    }
}

pub fn run() {
    init_logging();

    let updater = tauri_plugin_updater::Builder::new();
    #[cfg(target_os = "macos")]
    let updater = updater.target("darwin-universal");

    tauri::Builder::default()
        .plugin(tauri_plugin_shell::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec!["--autostart"]),
        ))
        // Remember where the user put the settings window. The pill and the
        // recent-results palette are positioned by the app on every show, so
        // restoring a saved position would fight that placement.
        .plugin(
            tauri_plugin_window_state::Builder::default()
                // Visibility stays with the app: an autostart launch hides the
                // window, and restoring a saved "visible" would flash it first.
                .with_state_flags(StateFlags::all() & !StateFlags::VISIBLE)
                .with_denylist(&["pill", "recents"])
                .build(),
        )
        .plugin(updater.build())
        .setup(|app| {
            use tauri_plugin_dialog::DialogExt;
            let handle = app.handle().clone();
            if let Err(error) = commands::bootstrap(&handle) {
                app.dialog()
                    .message(format!(
                        "Settings could not be loaded. The original file was kept.\n\n{error}"
                    ))
                    .blocking_show();
                return Err(Box::new(error));
            }
            dictation::init_session(&handle);
            platform::start_foreground_tracker();
            // Started by the OS at login: stay in the tray instead of popping
            // the settings window in the user's face.
            if std::env::args().any(|arg| arg == "--autostart") {
                if let Some(window) = handle.get_webview_window("main") {
                    let _ = window.hide();
                }
            }
            updater::init(&handle);
            recovery::init(&handle);
            backup::init(&handle);
            tray::init(&handle).map_err(|error| format!("tray initialization failed: {error}"))?;
            if let Err(e) = dictation::install_hotkey(&handle) {
                eprintln!("hotkey unavailable: {e}");
                let _ = handle.emit(
                    "session:error",
                    serde_json::json!({
                        "message": format!("Global hotkey unavailable: {e}")
                    }),
                );
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_settings,
            commands::default_hotkeys,
            commands::set_settings,
            commands::list_mics,
            commands::mic_test,
            commands::permission_status,
            commands::dictation_toggle,
            commands::dictation_paused,
            commands::dictation_pause_until,
            commands::dictation_pause_for,
            commands::set_dictation_paused,
            commands::session_start,
            commands::session_cancel,
            commands::dictation_cancel,
            commands::dictation_stop,
            commands::translate_selection,
            commands::pill_hide,
            commands::recents_hide,
            commands::recents_insert,
            commands::history_list,
            commands::history_apps,
            commands::history_stats,
            commands::history_daily,
            commands::history_breakdown,
            commands::history_delete,
            commands::history_delete_all,
            commands::history_delete_filtered,
            commands::history_set_pinned,
            commands::history_pin_filtered,
            commands::history_update_text,
            commands::export_history,
            commands::export_history_csv,
            commands::export_history_backup,
            commands::import_history_backup,
            commands::backup_status,
            commands::backup_now,
            commands::restore_latest_backup,
            commands::backup_delete_all,
            commands::storage_status,
            commands::history_reprocess,
            commands::history_summarize,
            commands::insert_generated_text,
            commands::transcribe_audio_file,
            commands::history_retranscribe,
            commands::preview_cleanup,
            commands::history_reinsert,
            commands::history_export_audio,
            commands::history_audio_playback,
            commands::history_delete_audio,
            commands::history_delete_all_audio,
            commands::history_undo_delete,
            commands::history_add_to_dictionary,
            commands::history_suggest_terms,
            commands::history_suggest_replacement,
            commands::dictionary_list,
            commands::history_add_snippet,
            commands::dictionary_add,
            commands::dictionary_import,
            commands::dictionary_export,
            commands::dictionary_rename,
            commands::dictionary_remove,
            commands::pending_list,
            commands::pending_stats,
            commands::pending_retry,
            commands::pending_copy,
            commands::pending_insert,
            commands::pending_discard,
            commands::pending_cleanup,
            commands::copy_text,
            commands::api_status,
            commands::diagnostics,
            commands::save_asr_profile,
            commands::save_llm_profile,
            commands::delete_profile,
            commands::set_active_profile,
            commands::export_config,
            commands::import_config,
            commands::export_personalization,
            commands::import_personalization,
            commands::test_profile,
            commands::list_models,
            commands::updater_status,
            commands::updater_check,
            commands::updater_skip,
            commands::updater_install,
            commands::updater_restart,
            commands::open_settings_folder,
            commands::open_logs_folder,
            commands::open_external_url,
        ])
        .on_window_event(|window, event| {
            if window.label() != "main" {
                return;
            }
            if let WindowEvent::CloseRequested { api, .. } = event {
                let close_to_tray = window
                    .app_handle()
                    .try_state::<commands::AppState>()
                    .and_then(|state| state.config.snapshot().ok())
                    .is_none_or(|settings| settings.ui.close_to_tray);
                if close_to_tray {
                    api.prevent_close();
                    let _ = window.hide();
                } else {
                    window.app_handle().exit(0);
                }
            }
        })
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|app, event| {
            if matches!(event, RunEvent::Exit) {
                shutdown(app);
            }
        });
}

pub(crate) fn shutdown(app: &AppHandle) {
    dictation::shutdown();
    if let Some(state) = app.try_state::<commands::AppState>() {
        state.inserters.audio.shutdown();
        let mut hotkeys = state.hotkey.lock().unwrap();
        for mut hotkey in hotkeys.drain(..) {
            hotkey.stop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{rotate_log, LogWriter};
    use std::io::Write as _;
    use std::sync::{Arc, Mutex};

    fn temp_path(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("ovt-log-{}-{name}", uuid::Uuid::new_v4()))
    }

    #[test]
    fn log_writer_appends_and_flushes() {
        let path = temp_path("write.log");
        let file = std::fs::File::create(&path).unwrap();
        let mut writer = LogWriter(Arc::new(Mutex::new(file)));
        writer.write_all(b"one\n").unwrap();
        writer.flush().unwrap();
        writer.write_all(b"two\n").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "one\ntwo\n");
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn rotates_only_a_large_log() {
        let path = temp_path("rotate.log");
        std::fs::write(&path, vec![b'x'; 1024]).unwrap();
        rotate_log(&path);
        assert!(
            !path.with_extension("log.1").exists(),
            "a small log stays put"
        );
        std::fs::write(&path, vec![b'x'; 3 * 1024 * 1024]).unwrap();
        rotate_log(&path);
        assert!(!path.exists());
        assert!(path.with_extension("log.1").exists());
        let _ = std::fs::remove_file(path.with_extension("log.1"));
    }
}
