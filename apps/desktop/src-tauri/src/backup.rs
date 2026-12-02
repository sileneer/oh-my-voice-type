//! Automatic local backups. History is pruned after 30 days by default, so a
//! wrong *Clear history* or a broken database would otherwise lose every
//! transcript for good. Every `history.auto_backup_days` this writes the same
//! JSON that *Export JSON backup* produces — entries, personal dictionary,
//! voice snippets and replacement rules — into `backups/` and keeps the five
//! newest files. Nothing leaves the machine.

use crate::commands::{self, AppState};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tauri::{AppHandle, Manager};

/// Let startup settle before the first check; dictation must not compete with
/// a database read and a file write.
const STARTUP_DELAY: Duration = Duration::from_secs(30);
/// A daily schedule needs no finer resolution, and a coarse tick also catches
/// a laptop that was asleep when the backup came due.
const TICK: Duration = Duration::from_secs(6 * 60 * 60);
/// Old backups are pruned so the folder cannot grow without bound.
const KEEP: usize = 5;
const PREFIX: &str = "history-";

pub fn init(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(STARTUP_DELAY).await;
        loop {
            let worker = app.clone();
            let result = tauri::async_runtime::spawn_blocking(move || {
                let outcome = run_once(&worker);
                // The same slow tick is a good place to enforce the recording
                // budget for a long-running session.
                if let Err(error) = crate::storage::enforce_from_settings(&worker) {
                    tracing::warn!(%error, "could not trim recordings to the storage limit");
                }
                outcome
            })
            .await;
            match result {
                Ok(Ok(Some(path))) => {
                    tracing::info!(path = %path.display(), "wrote automatic backup")
                }
                Ok(Ok(None)) => {}
                Ok(Err(error)) => tracing::warn!(%error, "automatic backup skipped"),
                Err(error) => tracing::warn!(%error, "automatic backup task failed"),
            }
            tokio::time::sleep(TICK).await;
        }
    });
}

/// Write a backup when one is due. Returns the file written, or `None` when
/// the schedule is off, not due yet, or there is nothing worth keeping.
fn run_once(app: &AppHandle) -> Result<Option<PathBuf>, String> {
    let state = app.state::<AppState>();
    let settings = state.config.snapshot()?;
    let Some(days) = settings.history.auto_backup_days else {
        return Ok(None);
    };
    let dir = dir();
    let now = ovt_core::dictation::unix_now_ms();
    if !ovt_core::history::backup_due(last_backup_ms(&dir), now, days) {
        return Ok(None);
    }
    let backup = commands::build_history_backup(&state)?;
    if backup.entries.is_empty() {
        // An empty file would count as "backed up" for a whole interval and
        // restore nothing; wait until there is something to keep.
        return Ok(None);
    }
    persist(&dir, &backup, now).map(Some)
}

/// *Back up now* from Settings: independent of the schedule and of whether
/// automatic backups are on, so a backup can be taken before a risky change.
pub(crate) fn write_now(app: &AppHandle) -> Result<Option<PathBuf>, String> {
    let state = app.state::<AppState>();
    let backup = commands::build_history_backup(&state)?;
    if backup.entries.is_empty()
        && backup.dictionary.is_empty()
        && backup.snippets.is_empty()
        && backup.replacements.is_empty()
    {
        return Ok(None);
    }
    persist(&dir(), &backup, ovt_core::dictation::unix_now_ms()).map(Some)
}

/// What Settings shows beside the schedule: how many files there are and when
/// the newest one was written.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct BackupStatus {
    pub last_ms: Option<u64>,
    pub count: usize,
}

pub(crate) fn status() -> BackupStatus {
    let backups = our_backups(&dir());
    BackupStatus {
        last_ms: backups.iter().map(|(at, _)| *at).max(),
        count: backups.len(),
    }
}

/// The file *Restore latest* reads, if any.
pub(crate) fn latest_path() -> Option<PathBuf> {
    our_backups(&dir())
        .into_iter()
        .max_by_key(|(at, _)| *at)
        .map(|(_, path)| path)
}

/// Settings → Privacy: *Delete backups*, so a backup cannot outlive a
/// deliberate cleanup the user asked for. Foreign files in the folder stay.
pub(crate) fn delete_all() -> Result<usize, String> {
    let mut removed = 0;
    for (_, path) in our_backups(&dir()) {
        std::fs::remove_file(&path).map_err(|error| format!("delete backup: {error}"))?;
        removed += 1;
    }
    Ok(removed)
}

pub(crate) fn dir() -> PathBuf {
    commands::app_data_dir().join("backups")
}

fn persist(
    dir: &Path,
    backup: &ovt_core::history::HistoryBackup,
    now: u64,
) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|error| format!("create backup folder: {error}"))?;
    let mut at = now;
    while dir.join(format!("{PREFIX}{at}.json")).exists() {
        // Two runs in the same millisecond must not overwrite a good backup.
        at += 1;
    }
    let path = dir.join(format!("{PREFIX}{at}.json"));
    let json = serde_json::to_string_pretty(backup).map_err(|error| error.to_string())?;
    // Write beside the target and rename, so a crash mid-write cannot leave a
    // truncated file that looks restorable.
    let temp = path.with_extension("json.tmp");
    std::fs::write(&temp, json).map_err(|error| format!("write backup: {error}"))?;
    std::fs::rename(&temp, &path).map_err(|error| {
        let _ = std::fs::remove_file(&temp);
        format!("finish backup: {error}")
    })?;
    prune(dir);
    Ok(path)
}

/// Timestamp of the newest backup we wrote, taken from its file name
/// (`history-<unix ms>.json`). Files with any other name are not ours and are
/// left alone, so a hand-copied export in the folder is never pruned.
fn last_backup_ms(dir: &Path) -> Option<u64> {
    our_backups(dir).into_iter().map(|(at, _)| at).max()
}

fn our_backups(dir: &Path) -> Vec<(u64, PathBuf)> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let path = entry.path();
            let name = path.file_name()?.to_str()?;
            let at = name
                .strip_prefix(PREFIX)?
                .strip_suffix(".json")?
                .parse::<u64>()
                .ok()?;
            Some((at, path))
        })
        .collect()
}

/// Keep the newest [`KEEP`] files and delete the rest. A failed delete is not
/// worth failing a backup over.
fn prune(dir: &Path) {
    let mut backups = our_backups(dir);
    backups.sort_by_key(|(at, _)| *at);
    let excess = backups.len().saturating_sub(KEEP);
    for (_, path) in backups.into_iter().take(excess) {
        if let Err(error) = std::fs::remove_file(&path) {
            tracing::warn!(%error, path = %path.display(), "could not prune an old backup");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir() -> PathBuf {
        std::env::temp_dir().join(format!("ovt-backup-{}", uuid::Uuid::new_v4()))
    }

    #[test]
    fn keeps_the_five_newest_and_leaves_foreign_files_alone() {
        let dir = temp_dir();
        std::fs::create_dir_all(&dir).unwrap();
        for at in [1_000u64, 2_000, 3_000, 4_000, 5_000, 6_000, 7_000] {
            std::fs::write(dir.join(format!("{PREFIX}{at}.json")), "{}").unwrap();
        }
        // A hand-copied export is not ours: it must not count as the newest
        // backup nor be pruned by the schedule.
        std::fs::write(dir.join("oh-my-voice-type-history.json"), "{}").unwrap();
        assert_eq!(last_backup_ms(&dir), Some(7_000));
        prune(&dir);
        let mut left: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        left.sort();
        assert_eq!(
            left,
            [
                "history-3000.json",
                "history-4000.json",
                "history-5000.json",
                "history-6000.json",
                "history-7000.json",
                "oh-my-voice-type-history.json",
            ]
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_missing_folder_never_backed_up() {
        assert_eq!(last_backup_ms(&temp_dir()), None);
    }
}
