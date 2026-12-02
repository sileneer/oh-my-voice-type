//! How much disk this app's local data uses. Settings → Privacy shows the
//! numbers next to the retention and cleanup controls, so "why is this folder
//! so large" has an answer that points at the right button. Nothing here reads
//! a transcript; it only sums file sizes.

use crate::commands;
use serde::Serialize;
use std::path::Path;
use tauri::Manager;

#[derive(Debug, Clone, Copy, Default, Serialize)]
pub struct StorageStatus {
    /// The SQLite database plus its write-ahead log.
    pub history_bytes: u64,
    /// Kept recordings in `audio/`.
    pub audio_bytes: u64,
    pub audio_files: u64,
    /// Temporary WAVs of interrupted takes in `pending-audio/`.
    pub pending_bytes: u64,
    pub pending_files: u64,
    /// Automatic and manual backups in `backups/`.
    pub backup_bytes: u64,
    pub backup_files: u64,
}

pub fn status() -> StorageStatus {
    let dir = commands::app_data_dir();
    let history_bytes = ["history.db", "history.db-wal", "history.db-shm"]
        .iter()
        .filter_map(|name| file_size(&dir.join(name)))
        .sum();
    let (audio_bytes, audio_files) = dir_size(&dir.join("audio"));
    let (pending_bytes, pending_files) = dir_size(&dir.join("pending-audio"));
    let (backup_bytes, backup_files) = dir_size(&crate::backup::dir());
    StorageStatus {
        history_bytes,
        audio_bytes,
        audio_files,
        pending_bytes,
        pending_files,
        backup_bytes,
        backup_files,
    }
}

fn file_size(path: &Path) -> Option<u64> {
    let meta = std::fs::metadata(path).ok()?;
    meta.is_file().then_some(meta.len())
}

/// Apply the configured recording budget. Safe to call often: with no budget
/// set it only reads the settings.
pub(crate) fn enforce_from_settings(app: &tauri::AppHandle) -> Result<u64, String> {
    let state = app
        .try_state::<crate::commands::AppState>()
        .ok_or("app state unavailable")?;
    let settings = state.config.snapshot()?;
    let Some(mb) = settings.history.audio_budget_mb else {
        return Ok(0);
    };
    let history = state.history.as_ref().ok_or("history disabled")?;
    trim_recordings(
        history,
        &commands::app_data_dir(),
        u64::from(mb) * 1_048_576,
    )
}

/// Delete the oldest recordings until the rest fit `budget_bytes`. Transcripts
/// and every other detail stay; only the WAV files and their `audio_path` go.
fn trim_recordings(
    history: &ovt_core::history::HistoryRepo,
    base: &Path,
    budget_bytes: u64,
) -> Result<u64, String> {
    let entries = history
        .audio_entries_oldest()
        .map_err(|error| error.to_string())?;
    let mut sizes = Vec::with_capacity(entries.len());
    let mut total = 0u64;
    for (_, relative) in &entries {
        let size = crate::pending::resolve_history_audio(base, relative)
            .ok()
            .and_then(|path| std::fs::metadata(path).ok())
            .map_or(0, |meta| meta.len());
        total += size;
        sizes.push(size);
    }
    let mut removed = 0;
    for ((id, relative), size) in entries.into_iter().zip(sizes) {
        if total <= budget_bytes {
            break;
        }
        if let Ok(path) = crate::pending::resolve_history_audio(base, &relative) {
            let _ = std::fs::remove_file(path);
        }
        history
            .clear_audio_path(&id)
            .map_err(|error| error.to_string())?;
        total = total.saturating_sub(size);
        removed += 1;
    }
    Ok(removed)
}

/// Total size and file count under `path`. The layout is flat today (audio and
/// backups are files directly in their folder); recursion keeps the number
/// correct if a future layout adds a subfolder.
fn dir_size(path: &Path) -> (u64, u64) {
    let Ok(entries) = std::fs::read_dir(path) else {
        return (0, 0);
    };
    let mut bytes = 0;
    let mut files = 0;
    for entry in entries.flatten() {
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.is_dir() {
            let (nested_bytes, nested_files) = dir_size(&entry.path());
            bytes += nested_bytes;
            files += nested_files;
        } else if meta.is_file() {
            bytes += meta.len();
            files += 1;
        }
    }
    (bytes, files)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn temp_dir() -> PathBuf {
        std::env::temp_dir().join(format!("ovt-storage-{}", uuid::Uuid::new_v4()))
    }

    #[test]
    fn sums_files_and_nested_folders() {
        let dir = temp_dir();
        std::fs::create_dir_all(dir.join("nested")).unwrap();
        std::fs::write(dir.join("a.bin"), vec![0u8; 10]).unwrap();
        std::fs::write(dir.join("nested/b.bin"), vec![0u8; 25]).unwrap();
        assert_eq!(dir_size(&dir), (35, 2));
        assert_eq!(file_size(&dir.join("a.bin")), Some(10));
        assert_eq!(file_size(&dir.join("missing.bin")), None);
        assert_eq!(dir_size(&dir.join("missing")), (0, 0));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn trims_oldest_recordings_until_under_the_budget() {
        let base = temp_dir();
        std::fs::create_dir_all(base.join("audio")).unwrap();
        let repo = ovt_core::history::HistoryRepo::open_in_memory().unwrap();
        for (id, at) in [("old", 1_000u64), ("middle", 2_000), ("new", 3_000)] {
            std::fs::write(base.join("audio").join(format!("{id}.wav")), vec![0u8; 8]).unwrap();
            repo.insert(&ovt_core::history::HistoryEntry {
                id: id.into(),
                created_at_ms: at,
                mode: "dictate".into(),
                raw_text: "hello".into(),
                final_text: "hello".into(),
                audio_path: Some(format!("audio/{id}.wav")),
                delivery_status: "delivered".into(),
                warnings_json: "[]".into(),
                ..Default::default()
            })
            .unwrap();
        }
        // 24 bytes on disk, 10 allowed: the two oldest files go, the newest stays.
        assert_eq!(trim_recordings(&repo, &base, 10).unwrap(), 2);
        assert!(!base.join("audio/old.wav").exists());
        assert!(!base.join("audio/middle.wav").exists());
        assert!(base.join("audio/new.wav").exists());
        assert!(repo.get("old").unwrap().unwrap().audio_path.is_none());
        assert!(repo.get("new").unwrap().unwrap().audio_path.is_some());
        // Nothing left to trim.
        assert_eq!(trim_recordings(&repo, &base, 0).unwrap(), 1);
        let _ = std::fs::remove_dir_all(base);
    }
}
