//! How much disk this app's local data uses. Settings → Privacy shows the
//! numbers next to the retention and cleanup controls, so "why is this folder
//! so large" has an answer that points at the right button. Nothing here reads
//! a transcript; it only sums file sizes.

use crate::commands;
use serde::Serialize;
use std::path::Path;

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
}
