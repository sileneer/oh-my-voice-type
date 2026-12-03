//! Local SQLite history repository. Migrations are additive so rows written by
//! older releases remain searchable and keep their original ordering.

use crate::config::HistorySettings;
use crate::error::{Error, Result};
use rusqlite::{params, params_from_iter, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub id: String,
    pub created_at_ms: u64,
    pub mode: String,
    pub app_name: Option<String>,
    pub raw_text: String,
    pub final_text: String,
    pub asr_ms: Option<u64>,
    pub cleanup_ms: Option<u64>,
    pub insert_ok: bool,
    pub pinned: bool,
    pub target_language: Option<String>,
    /// Relative to the application's audio directory.
    pub audio_path: Option<String>,
    pub delivery_status: String,
    pub warnings_json: String,
    pub source_pending_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistoryPage {
    pub entries: Vec<HistoryEntry>,
    pub total: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct HistoryFilter {
    pub query: Option<String>,
    pub mode: Option<String>,
    pub delivery: Option<String>,
    /// Exact foreground app name, e.g. "Code".
    pub app_name: Option<String>,
    pub pinned: Option<bool>,
    /// Inclusive Unix timestamp in milliseconds.
    pub from_ms: Option<u64>,
    /// Exclusive Unix timestamp in milliseconds.
    pub to_ms: Option<u64>,
    pub limit: u32,
    pub offset: u32,
    /// Strict newest-first order (e.g. a "recent" list) instead of pinned first.
    pub newest_first: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryStats {
    pub sessions: u64,
    pub words: u64,
    pub sessions_since: u64,
    pub words_since: u64,
    pub first_at_ms: Option<u64>,
}

/// One local calendar day of usage, for the recent-activity chart.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DailyUsage {
    /// Local calendar day, "YYYY-MM-DD".
    pub day: String,
    pub sessions: u64,
    pub words: u64,
}

/// One application or mode in [`UsageBreakdown`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageBucket {
    /// App name, or the stored mode id.
    pub name: String,
    pub sessions: u64,
    pub words: u64,
}

/// Where dictation happened over a window: hardest-working apps and modes,
/// most sessions first.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UsageBreakdown {
    pub apps: Vec<UsageBucket>,
    pub modes: Vec<UsageBucket>,
}

/// Shape of the JSON backup written by *Export JSON backup* and read by
/// *Restore*. Versioned so a future release can migrate older files instead of
/// guessing what they contain.
pub const HISTORY_BACKUP_VERSION: u32 = 1;
pub const HISTORY_BACKUP_APP: &str = "oh-my-voice-type";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistoryBackup {
    /// Always [`HISTORY_BACKUP_APP`]; a wrong file is rejected with a clear
    /// message instead of importing nothing silently.
    pub app: String,
    pub version: u32,
    pub exported_at_ms: u64,
    /// Newest first. Audio files are not part of a backup, so `audio_path` is
    /// empty (a stale path would break "export audio" on the new device).
    pub entries: Vec<HistoryEntry>,
    /// The personal dictionary travels with the backup; the repository itself
    /// does not own it, so the host fills this in before writing the file.
    #[serde(default)]
    pub dictionary: Vec<crate::dictionary::DictEntry>,
    /// Voice snippets and replacement rules, filled in by the host.
    #[serde(default)]
    pub snippets: Vec<crate::config::Snippet>,
    #[serde(default)]
    pub replacements: Vec<crate::config::Replacement>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportSummary {
    pub imported: u64,
    /// Entries already stored with the same id, or with nothing to show.
    pub skipped: u64,
    /// Dictionary terms added alongside the entries.
    pub terms: u64,
    /// Voice snippets and replacement rules added from the backup.
    pub snippets: u64,
    pub replacements: u64,
}

/// Whether an automatic local backup is due. No previous backup at all means
/// due now; otherwise the configured interval must have fully elapsed.
pub fn backup_due(last_ms: Option<u64>, now_ms: u64, days: u32) -> bool {
    match last_ms {
        None => true,
        Some(last) => now_ms.saturating_sub(last) >= u64::from(days) * 86_400_000,
    }
}

/// Format a Unix millisecond timestamp as local "YYYY-MM-DD HH:MM", used by the
/// history summary prompt so the model sees dates in the user's time zone.
pub fn local_minute(ms: u64) -> String {
    use chrono::TimeZone;
    chrono::Local
        .timestamp_millis_opt(ms.min(i64::MAX as u64) as i64)
        .single()
        .map(|time| time.format("%Y-%m-%d %H:%M").to_string())
        .unwrap_or_default()
}

/// Words as a reader counts them: runs of letters/digits for space-separated
/// scripts, and one word per Chinese character or Japanese kana.
pub fn count_words(text: &str) -> u64 {
    let mut words = 0u64;
    let mut in_word = false;
    for c in text.chars() {
        if crate::postprocess::is_cjk(c) {
            words += 1;
            in_word = false;
        } else if c.is_alphanumeric() || (in_word && (c == '\'' || c == '’' || c == '-')) {
            if !in_word {
                words += 1;
                in_word = true;
            }
        } else {
            in_word = false;
        }
    }
    words
}

/// Sort buckets by sessions, then words, then name, and keep the top `limit`.
fn top_usage(buckets: HashMap<String, UsageBucket>, limit: usize) -> Vec<UsageBucket> {
    let mut list: Vec<UsageBucket> = buckets.into_values().collect();
    list.sort_by(|a, b| {
        b.sessions
            .cmp(&a.sessions)
            .then_with(|| b.words.cmp(&a.words))
            .then_with(|| a.name.cmp(&b.name))
    });
    list.truncate(limit);
    list
}

pub struct HistoryRepo {
    conn: Mutex<Connection>,
}

impl std::fmt::Debug for HistoryRepo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HistoryRepo").finish_non_exhaustive()
    }
}

const COLUMNS: &str = "id, created_at_ms, mode, app_name, raw_text, final_text, asr_ms, cleanup_ms, insert_ok, pinned, target_language, audio_path, delivery_status, warnings_json, source_pending_id";

/// SQL `WHERE` fragment and its bound values for a history query. Paging and
/// ordering are the caller's job.
fn filter_clause(filter: &HistoryFilter) -> (String, Vec<rusqlite::types::Value>) {
    let mut clauses = Vec::new();
    let mut values: Vec<rusqlite::types::Value> = Vec::new();
    if let Some(query) = filter
        .query
        .as_deref()
        .map(str::trim)
        .filter(|q| !q.is_empty())
    {
        clauses.push("(final_text LIKE ? ESCAPE '\\' OR raw_text LIKE ? ESCAPE '\\')");
        let escaped = query
            .replace('\\', "\\\\")
            .replace('%', "\\%")
            .replace('_', "\\_");
        let like = format!("%{escaped}%");
        values.push(like.clone().into());
        values.push(like.into());
    }
    if let Some(mode) = filter.mode.as_deref().filter(|mode| !mode.is_empty()) {
        clauses.push("mode = ?");
        values.push(mode.to_string().into());
    }
    if let Some(delivery) = filter
        .delivery
        .as_deref()
        .filter(|status| !status.is_empty())
    {
        clauses.push("delivery_status = ?");
        values.push(delivery.to_string().into());
    }
    if let Some(app) = filter
        .app_name
        .as_deref()
        .map(str::trim)
        .filter(|app| !app.is_empty())
    {
        clauses.push("app_name = ?");
        values.push(app.to_string().into());
    }
    if let Some(pinned) = filter.pinned {
        clauses.push("pinned = ?");
        values.push((pinned as i64).into());
    }
    if let Some(from_ms) = filter.from_ms {
        clauses.push("created_at_ms >= ?");
        values.push((from_ms.min(i64::MAX as u64) as i64).into());
    }
    if let Some(to_ms) = filter.to_ms {
        clauses.push("created_at_ms < ?");
        values.push((to_ms.min(i64::MAX as u64) as i64).into());
    }
    let where_sql = if clauses.is_empty() {
        String::new()
    } else {
        format!(" WHERE {}", clauses.join(" AND "))
    };
    (where_sql, values)
}

impl HistoryRepo {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| crate::Error::Db(format!("create history dir: {e}")))?;
        }
        let conn = Connection::open(path)?;
        Self::init(conn)
    }

    pub fn open_in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Self> {
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS history (
                id TEXT PRIMARY KEY,
                created_at_ms INTEGER NOT NULL,
                mode TEXT NOT NULL,
                app_name TEXT,
                raw_text TEXT NOT NULL,
                final_text TEXT NOT NULL,
                asr_ms INTEGER,
                cleanup_ms INTEGER,
                insert_ok INTEGER NOT NULL DEFAULT 0,
                pinned INTEGER NOT NULL DEFAULT 0,
                target_language TEXT,
                audio_path TEXT,
                delivery_status TEXT NOT NULL DEFAULT 'failed',
                warnings_json TEXT NOT NULL DEFAULT '[]',
                source_pending_id TEXT
            );
            CREATE INDEX IF NOT EXISTS idx_history_created ON history(created_at_ms DESC);",
        )?;
        let existing: Vec<String> = {
            let mut stmt = conn.prepare("PRAGMA table_info(history)")?;
            let rows = stmt.query_map([], |row| row.get::<_, String>(1))?;
            rows.collect::<std::result::Result<Vec<_>, _>>()?
        };
        for (name, definition) in [
            ("target_language", "TEXT"),
            ("audio_path", "TEXT"),
            ("delivery_status", "TEXT NOT NULL DEFAULT 'failed'"),
            ("warnings_json", "TEXT NOT NULL DEFAULT '[]'"),
            ("source_pending_id", "TEXT"),
        ] {
            if !existing.iter().any(|column| column == name) {
                conn.execute_batch(&format!(
                    "ALTER TABLE history ADD COLUMN {name} {definition};"
                ))?;
                if name == "delivery_status" {
                    conn.execute_batch(
                        "UPDATE history SET delivery_status = 'inserted' WHERE insert_ok = 1;",
                    )?;
                }
            }
        }
        conn.execute_batch(
            "CREATE UNIQUE INDEX IF NOT EXISTS idx_history_pending
             ON history(source_pending_id) WHERE source_pending_id IS NOT NULL;",
        )?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    pub fn insert(&self, entry: &HistoryEntry) -> Result<()> {
        self.conn.lock().unwrap().execute(
            "INSERT OR REPLACE INTO history
             (id, created_at_ms, mode, app_name, raw_text, final_text, asr_ms, cleanup_ms, insert_ok, pinned,
              target_language, audio_path, delivery_status, warnings_json, source_pending_id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
            params![
                entry.id,
                entry.created_at_ms as i64,
                entry.mode,
                entry.app_name,
                entry.raw_text,
                entry.final_text,
                entry.asr_ms.map(|v| v as i64),
                entry.cleanup_ms.map(|v| v as i64),
                entry.insert_ok as i64,
                entry.pinned as i64,
                entry.target_language,
                entry.audio_path,
                entry.delivery_status,
                entry.warnings_json,
                entry.source_pending_id
            ],
        )?;
        Ok(())
    }

    /// Put deleted entries back after an accidental deletion. Ids that already
    /// exist are left alone; recordings are never restored because their files
    /// were removed together with the entries.
    pub fn restore(&self, entries: &[HistoryEntry]) -> Result<u64> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        let mut restored = 0;
        for entry in entries {
            restored += tx.execute(
                "INSERT OR IGNORE INTO history
                 (id, created_at_ms, mode, app_name, raw_text, final_text, asr_ms, cleanup_ms, insert_ok, pinned,
                  target_language, audio_path, delivery_status, warnings_json, source_pending_id)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, NULL, ?12, ?13, ?14)",
                params![
                    entry.id,
                    entry.created_at_ms as i64,
                    entry.mode,
                    entry.app_name,
                    entry.raw_text,
                    entry.final_text,
                    entry.asr_ms.map(|v| v as i64),
                    entry.cleanup_ms.map(|v| v as i64),
                    entry.insert_ok as i64,
                    entry.pinned as i64,
                    entry.target_language,
                    entry.delivery_status,
                    entry.warnings_json,
                    entry.source_pending_id
                ],
            )? as u64;
        }
        tx.commit()?;
        Ok(restored)
    }

    pub fn list(&self, limit: u32, offset: u32, query: Option<&str>) -> Result<HistoryPage> {
        self.list_filtered(&HistoryFilter {
            query: query.map(str::to_string),
            limit,
            offset,
            ..HistoryFilter::default()
        })
    }

    pub fn list_filtered(&self, filter: &HistoryFilter) -> Result<HistoryPage> {
        let conn = self.conn.lock().unwrap();
        let (where_sql, mut values) = filter_clause(filter);
        let count_values = values.clone();
        let total: u64 = conn.query_row(
            &format!("SELECT COUNT(*) FROM history{where_sql}"),
            params_from_iter(count_values.iter()),
            |row| row.get::<_, i64>(0),
        )? as u64;
        values.push((filter.limit.clamp(1, 200) as i64).into());
        values.push(filter.offset.into());
        let order = if filter.newest_first {
            "created_at_ms DESC"
        } else {
            "pinned DESC, created_at_ms DESC"
        };
        let sql =
            format!("SELECT {COLUMNS} FROM history{where_sql} ORDER BY {order} LIMIT ? OFFSET ?");
        let mut stmt = conn.prepare(&sql)?;
        let entries = stmt
            .query_map(params_from_iter(values.iter()), row_to_entry)?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(HistoryPage { entries, total })
    }

    /// Every entry matching `filter` (paging is ignored), or `None` when more
    /// than `cap` match. Undo of a deletion needs the whole set: unlike
    /// [`Self::list_filtered`] this is not limited to one 200-entry page, and a
    /// set too large to keep is reported instead of silently cut short.
    pub fn all_matching(
        &self,
        filter: &HistoryFilter,
        cap: u32,
    ) -> Result<Option<Vec<HistoryEntry>>> {
        let conn = self.conn.lock().unwrap();
        let (where_sql, mut values) = filter_clause(filter);
        values.push((i64::from(cap) + 1).into());
        let sql = format!(
            "SELECT {COLUMNS} FROM history{where_sql} ORDER BY created_at_ms DESC, id ASC LIMIT ?"
        );
        let mut stmt = conn.prepare(&sql)?;
        let entries = stmt
            .query_map(params_from_iter(values.iter()), row_to_entry)?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok((entries.len() <= cap as usize).then_some(entries))
    }

    pub fn get(&self, id: &str) -> Result<Option<HistoryEntry>> {
        let conn = self.conn.lock().unwrap();
        Ok(conn
            .query_row(
                &format!("SELECT {COLUMNS} FROM history WHERE id = ?1"),
                params![id],
                row_to_entry,
            )
            .optional()?)
    }

    pub fn set_pinned(&self, id: &str, pinned: bool) -> Result<()> {
        self.conn.lock().unwrap().execute(
            "UPDATE history SET pinned = ?2 WHERE id = ?1",
            params![id, pinned as i64],
        )?;
        Ok(())
    }

    /// Pin or unpin every entry matching `filter` (paging and ordering are
    /// ignored) and return how many rows matched. Pinning a whole search
    /// result is how a batch of keepers is protected from retention pruning.
    pub fn set_pinned_filtered(&self, filter: &HistoryFilter, pinned: bool) -> Result<u64> {
        let conn = self.conn.lock().unwrap();
        let (where_sql, mut values) = filter_clause(filter);
        // `filter_clause` produces unnumbered placeholders, bound in order, so
        // the new value goes first because it is the first `?` in the statement.
        values.insert(0, (pinned as i64).into());
        let updated = conn.execute(
            &format!("UPDATE history SET pinned = ?{where_sql}"),
            params_from_iter(values.iter()),
        )?;
        Ok(updated as u64)
    }

    pub fn set_delivery(&self, id: &str, status: &str) -> Result<()> {
        self.conn.lock().unwrap().execute(
            "UPDATE history SET delivery_status = ?2 WHERE id = ?1",
            params![id, status],
        )?;
        Ok(())
    }

    /// Mark the entry a queue task came from as delivered. Used when a
    /// recovered result is inserted by hand, so the row stops claiming it was
    /// never delivered.
    pub fn set_delivery_for_pending(&self, pending_id: &str, status: &str) -> Result<()> {
        self.conn.lock().unwrap().execute(
            "UPDATE history SET delivery_status = ?2, insert_ok = ?3 WHERE source_pending_id = ?1",
            params![pending_id, status, status == "inserted"],
        )?;
        Ok(())
    }

    /// Replace the stored final text (the user fixed a word by hand). The raw
    /// transcript and every other field stay as they were.
    pub fn update_final_text(&self, id: &str, text: &str) -> Result<HistoryEntry> {
        if text.trim().is_empty() {
            return Err(Error::Config("history text cannot be empty".into()));
        }
        let changed = self.conn.lock().unwrap().execute(
            "UPDATE history SET final_text = ?2 WHERE id = ?1",
            params![id, text],
        )?;
        if changed == 0 {
            return Err(Error::Db("history entry not found".into()));
        }
        self.get(id)?
            .ok_or_else(|| Error::Db("history entry not found".into()))
    }

    pub fn delete(&self, id: &str) -> Result<()> {
        self.conn
            .lock()
            .unwrap()
            .execute("DELETE FROM history WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn delete_with_audio(&self, id: &str) -> Result<Option<String>> {
        let audio_path = self.get(id)?.and_then(|entry| entry.audio_path);
        self.delete(id)?;
        Ok(audio_path)
    }

    /// Forget the retained recording but keep the entry. Returns the path that
    /// is no longer referenced, so the caller can remove the file; `None` when
    /// the entry had no audio or does not exist.
    pub fn clear_audio_path(&self, id: &str) -> Result<Option<String>> {
        let audio_path = self.get(id)?.and_then(|entry| entry.audio_path);
        if audio_path.is_none() {
            return Ok(None);
        }
        self.conn.lock().unwrap().execute(
            "UPDATE history SET audio_path = NULL WHERE id = ?1",
            params![id],
        )?;
        Ok(audio_path)
    }

    pub fn audio_paths(&self) -> Result<Vec<String>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt =
            conn.prepare("SELECT audio_path FROM history WHERE audio_path IS NOT NULL")?;
        let paths = stmt
            .query_map([], |row| row.get::<_, String>(0))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(paths)
    }

    /// Recordings still referenced by an entry, oldest first, as
    /// `(entry id, path relative to the audio directory)`. The storage budget
    /// needs the oldest ones so it can drop the audio before the transcript.
    pub fn audio_entries_oldest(&self) -> Result<Vec<(String, String)>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, audio_path FROM history WHERE audio_path IS NOT NULL
             ORDER BY created_at_ms ASC, id ASC",
        )?;
        let rows = stmt
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Forget every retained recording while keeping the transcripts. The
    /// caller removes the files first, so a failed delete can be retried.
    pub fn clear_all_audio_paths(&self) -> Result<()> {
        self.conn.lock().unwrap().execute(
            "UPDATE history SET audio_path = NULL WHERE audio_path IS NOT NULL",
            [],
        )?;
        Ok(())
    }

    pub fn delete_all(&self) -> Result<Vec<String>> {
        let paths = self.audio_paths()?;
        self.conn
            .lock()
            .unwrap()
            .execute("DELETE FROM history", [])?;
        Ok(paths)
    }

    /// Delete every entry matching `filter` (paging and ordering are ignored)
    /// and return the audio files that belonged to the deleted entries.
    pub fn delete_filtered(&self, filter: &HistoryFilter) -> Result<(u64, Vec<String>)> {
        let conn = self.conn.lock().unwrap();
        let (where_sql, values) = filter_clause(filter);
        let audio_sql = if where_sql.is_empty() {
            "SELECT audio_path FROM history WHERE audio_path IS NOT NULL".to_string()
        } else {
            format!("SELECT audio_path FROM history{where_sql} AND audio_path IS NOT NULL")
        };
        let paths = conn
            .prepare(&audio_sql)?
            .query_map(params_from_iter(values.iter()), |row| {
                row.get::<_, String>(0)
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        let deleted = conn.execute(
            &format!("DELETE FROM history{where_sql}"),
            params_from_iter(values.iter()),
        )? as u64;
        Ok((deleted, paths))
    }

    /// Prune entries older than the retention window (pinned entries survive).
    /// `retention_days: None` keeps everything; `Some(0)` deletes all unpinned.
    pub fn prune(&self, settings: &HistorySettings, now_ms: u64) -> Result<usize> {
        Ok(self.prune_with_audio(settings, now_ms)?.len())
    }

    pub fn prune_with_audio(&self, settings: &HistorySettings, now_ms: u64) -> Result<Vec<String>> {
        let Some(days) = settings.retention_days else {
            return Ok(Vec::new());
        };
        let cutoff = now_ms.saturating_sub(days as u64 * 24 * 60 * 60 * 1000);
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT audio_path FROM history WHERE pinned = 0 AND created_at_ms < ?1 AND audio_path IS NOT NULL",
        )?;
        let paths = stmt
            .query_map(params![cutoff as i64], |row| row.get::<_, String>(0))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        conn.execute(
            "DELETE FROM history WHERE pinned = 0 AND created_at_ms < ?1",
            params![cutoff as i64],
        )?;
        Ok(paths)
    }

    /// Usage totals over the stored history (pinned and unpinned), plus the
    /// part created at or after `since_ms` (e.g. local midnight for "today").
    pub fn stats(&self, since_ms: u64) -> Result<HistoryStats> {
        let conn = self.conn.lock().unwrap();
        let mut stmt =
            conn.prepare("SELECT created_at_ms, final_text FROM history WHERE final_text <> ''")?;
        let rows = stmt.query_map([], |r| {
            Ok((r.get::<_, i64>(0)? as u64, r.get::<_, String>(1)?))
        })?;
        let mut stats = HistoryStats::default();
        for row in rows {
            let (created, text) = row?;
            let words = count_words(&text);
            stats.sessions += 1;
            stats.words += words;
            if created >= since_ms {
                stats.sessions_since += 1;
                stats.words_since += words;
            }
            stats.first_at_ms = Some(
                stats
                    .first_at_ms
                    .map_or(created, |first| first.min(created)),
            );
        }
        Ok(stats)
    }

    pub fn count(&self) -> Result<u64> {
        let conn = self.conn.lock().unwrap();
        let n: Option<i64> = conn
            .query_row("SELECT COUNT(*) FROM history", [], |r| r.get(0))
            .optional()?;
        Ok(n.unwrap_or(0) as u64)
    }

    /// App names that occur in history, most used first (capped for a picker).
    pub fn apps(&self) -> Result<Vec<String>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT app_name FROM history
             WHERE app_name IS NOT NULL AND app_name <> ''
             GROUP BY app_name ORDER BY COUNT(*) DESC, app_name ASC LIMIT 50",
        )?;
        let apps = stmt
            .query_map([], |row| row.get::<_, String>(0))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(apps)
    }

    /// Sessions and words per local calendar day for the last `days` days,
    /// oldest first. Days without activity are included with zeroes so a chart
    /// always has one bar per day. Local dates come from SQLite's `localtime`,
    /// which follows the machine's time zone and daylight-saving rules.
    pub fn daily_usage(&self, days: u32, now_ms: u64) -> Result<Vec<DailyUsage>> {
        let days = days.clamp(1, 30);
        let conn = self.conn.lock().unwrap();
        let mut keys: Vec<String> = Vec::with_capacity(days as usize);
        {
            let mut stmt = conn.prepare(
                "SELECT date(?1 / 1000, 'unixepoch', 'localtime', '-' || ?2 || ' days')",
            )?;
            for offset in (0..days).rev() {
                keys.push(stmt.query_row(params![now_ms as i64, offset], |row| row.get(0))?);
            }
        }
        // One extra day of margin absorbs time-zone and DST edges; the day keys
        // above decide what is inside the window.
        let since_ms = now_ms.saturating_sub(u64::from(days) * 86_400_000 + 86_400_000);
        let mut counts: HashMap<String, DailyUsage> = HashMap::new();
        let mut stmt = conn.prepare(
            "SELECT date(created_at_ms / 1000, 'unixepoch', 'localtime'), final_text
             FROM history WHERE created_at_ms >= ?1 AND final_text <> '' ORDER BY created_at_ms ASC",
        )?;
        let rows = stmt.query_map([since_ms as i64], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        for row in rows {
            let (day, text) = row?;
            let usage = counts.entry(day.clone()).or_insert_with(|| DailyUsage {
                day,
                ..DailyUsage::default()
            });
            usage.sessions += 1;
            usage.words += count_words(&text);
        }
        Ok(keys
            .into_iter()
            .map(|day| {
                counts.remove(&day).unwrap_or(DailyUsage {
                    day,
                    ..DailyUsage::default()
                })
            })
            .collect())
    }

    /// Apps and modes used over the last `days` days, most sessions first.
    /// Entries without stored text are skipped, matching [`Self::stats`], so a
    /// take that produced nothing never counts as a session here.
    pub fn usage_breakdown(&self, days: u32, now_ms: u64) -> Result<UsageBreakdown> {
        let days = days.clamp(1, 90);
        let since_ms = now_ms.saturating_sub(u64::from(days) * 86_400_000);
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT COALESCE(app_name, ''), mode, final_text
             FROM history WHERE created_at_ms >= ?1 AND final_text <> ''",
        )?;
        let rows = stmt.query_map([since_ms as i64], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?;
        let mut apps: HashMap<String, UsageBucket> = HashMap::new();
        let mut modes: HashMap<String, UsageBucket> = HashMap::new();
        for row in rows {
            let (app, mode, text) = row?;
            let words = count_words(&text);
            let app = app.trim();
            if !app.is_empty() {
                let bucket = apps.entry(app.to_string()).or_insert_with(|| UsageBucket {
                    name: app.to_string(),
                    ..UsageBucket::default()
                });
                bucket.sessions += 1;
                bucket.words += words;
            }
            if !mode.is_empty() {
                let bucket = modes.entry(mode.clone()).or_insert_with(|| UsageBucket {
                    name: mode,
                    ..UsageBucket::default()
                });
                bucket.sessions += 1;
                bucket.words += words;
            }
        }
        Ok(UsageBreakdown {
            apps: top_usage(apps, 5),
            modes: top_usage(modes, 6),
        })
    }

    /// The whole history as the portable JSON backup format, newest first.
    pub fn backup(&self) -> Result<HistoryBackup> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, created_at_ms, mode, app_name, raw_text, final_text, asr_ms, cleanup_ms,
                    insert_ok, pinned, target_language, audio_path, delivery_status,
                    warnings_json, source_pending_id
             FROM history ORDER BY created_at_ms DESC, id ASC",
        )?;
        let entries = stmt
            .query_map([], row_to_entry)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(HistoryBackup {
            app: HISTORY_BACKUP_APP.into(),
            version: HISTORY_BACKUP_VERSION,
            exported_at_ms: crate::dictation::unix_now_ms(),
            entries: entries
                .into_iter()
                .map(|mut entry| {
                    // Audio files are not part of a backup.
                    entry.audio_path = None;
                    entry
                })
                .collect(),
            dictionary: Vec::new(),
            snippets: Vec::new(),
            replacements: Vec::new(),
        })
    }

    /// Restore entries from a parsed backup. Existing ids are kept untouched,
    /// so a restore never overwrites newer text with an older copy. The
    /// dictionary is the host's to merge; this only counts its size.
    pub fn import_backup(&self, backup: &HistoryBackup) -> Result<ImportSummary> {
        if backup.app != HISTORY_BACKUP_APP || backup.version != HISTORY_BACKUP_VERSION {
            return Err(crate::Error::Config(format!(
                "unsupported backup: app \"{}\" version {}",
                backup.app, backup.version
            )));
        }
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        let mut summary = ImportSummary::default();
        for entry in &backup.entries {
            if entry.id.trim().is_empty() || entry.final_text.trim().is_empty() {
                summary.skipped += 1;
                continue;
            }
            let changed = tx.execute(
                "INSERT OR IGNORE INTO history
                 (id, created_at_ms, mode, app_name, raw_text, final_text, asr_ms, cleanup_ms, insert_ok, pinned,
                  target_language, audio_path, delivery_status, warnings_json, source_pending_id)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, NULL, ?12, ?13, ?14)",
                params![
                    entry.id,
                    entry.created_at_ms as i64,
                    entry.mode,
                    entry.app_name,
                    entry.raw_text,
                    entry.final_text,
                    entry.asr_ms.map(|v| v as i64),
                    entry.cleanup_ms.map(|v| v as i64),
                    entry.insert_ok as i64,
                    entry.pinned as i64,
                    entry.target_language,
                    entry.delivery_status,
                    entry.warnings_json,
                    entry.source_pending_id
                ],
            )?;
            if changed > 0 {
                summary.imported += 1;
            } else {
                summary.skipped += 1;
            }
        }
        tx.commit()?;
        Ok(summary)
    }
}

/// Parse a backup file, rejecting documents written by another application or
/// a newer format before any entry is looked at.
pub fn parse_backup(json: &str) -> Result<HistoryBackup> {
    let backup: HistoryBackup = serde_json::from_str(json).map_err(|error| {
        crate::Error::Config(format!("not an oh-my-voice-type JSON backup: {error}"))
    })?;
    if backup.app != HISTORY_BACKUP_APP || backup.version != HISTORY_BACKUP_VERSION {
        return Err(crate::Error::Config(format!(
            "unsupported backup: app \"{}\" version {}",
            backup.app, backup.version
        )));
    }
    Ok(backup)
}

fn row_to_entry(r: &rusqlite::Row<'_>) -> rusqlite::Result<HistoryEntry> {
    Ok(HistoryEntry {
        id: r.get(0)?,
        created_at_ms: r.get::<_, i64>(1)? as u64,
        mode: r.get(2)?,
        app_name: r.get(3)?,
        raw_text: r.get(4)?,
        final_text: r.get(5)?,
        asr_ms: r.get::<_, Option<i64>>(6)?.map(|v| v as u64),
        cleanup_ms: r.get::<_, Option<i64>>(7)?.map(|v| v as u64),
        insert_ok: r.get::<_, i64>(8)? != 0,
        pinned: r.get::<_, i64>(9)? != 0,
        target_language: r.get(10)?,
        audio_path: r.get(11)?,
        delivery_status: r.get(12)?,
        warnings_json: r.get(13)?,
        source_pending_id: r.get(14)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn automatic_backup_is_due_after_the_interval() {
        let now = 1_800_000_000_000u64;
        assert!(backup_due(None, now, 7));
        assert!(!backup_due(Some(now - 6 * 86_400_000), now, 7));
        assert!(backup_due(Some(now - 7 * 86_400_000), now, 7));
        // A clock that moved backwards waits instead of writing on every tick.
        assert!(!backup_due(Some(now + 1_000), now, 7));
        // A daily schedule means "once a day", not more often.
        assert!(!backup_due(Some(now - 3_600_000), now, 1));
    }

    #[test]
    fn counts_words_across_scripts() {
        assert_eq!(count_words("Hello, world."), 2);
        assert_eq!(count_words("don't stop-gap"), 2);
        assert_eq!(count_words("用Rust写的3个工具"), 8);
        assert_eq!(count_words("  "), 0);
    }

    #[test]
    fn local_minute_formats_a_timestamp_for_prompts() {
        let text = local_minute(1_700_000_000_000);
        // "YYYY-MM-DD HH:MM" in local time; the exact hour depends on the zone.
        assert_eq!(text.len(), 16);
        assert_eq!(&text[4..5], "-");
        assert_eq!(&text[10..11], " ");
        assert_eq!(&text[13..14], ":");
        assert_eq!(local_minute(0).len(), 16);
    }

    #[test]
    fn stats_total_and_since() {
        let repo = HistoryRepo::open_in_memory().unwrap();
        repo.insert(&entry("a", 1_000)).unwrap();
        repo.insert(&entry("b", 5_000)).unwrap();
        let mut empty = entry("c", 6_000);
        empty.final_text.clear();
        repo.insert(&empty).unwrap();
        let stats = repo.stats(2_000).unwrap();
        assert_eq!(stats.sessions, 2);
        assert_eq!(stats.words, 4);
        assert_eq!(stats.sessions_since, 1);
        assert_eq!(stats.words_since, 2);
        assert_eq!(stats.first_at_ms, Some(1_000));
    }

    #[test]
    fn daily_usage_fills_every_day_and_ignores_older_entries() {
        let repo = HistoryRepo::open_in_memory().unwrap();
        let now = 1_800_000_000_000u64;
        repo.insert(&entry("today", now - 60_000)).unwrap();
        repo.insert(&entry("yesterday", now - 86_400_000)).unwrap();
        repo.insert(&entry("old", now - 10 * 86_400_000)).unwrap();
        let days = repo.daily_usage(7, now).unwrap();
        assert_eq!(days.len(), 7);
        let today = days.last().unwrap();
        assert_eq!(today.sessions, 1);
        assert_eq!(today.words, count_words("Hello, world."));
        // The ten-day-old entry is outside the seven-day window.
        assert_eq!(days.iter().map(|day| day.sessions).sum::<u64>(), 2);
        for pair in days.windows(2) {
            assert!(pair[0].day < pair[1].day, "days must be unique and sorted");
        }
        // Fewer days are honoured, zero days still yields today.
        assert_eq!(repo.daily_usage(1, now).unwrap().len(), 1);
        assert_eq!(repo.daily_usage(0, now).unwrap().len(), 1);
        assert_eq!(repo.daily_usage(99, now).unwrap().len(), 30);
    }

    #[test]
    fn usage_breakdown_groups_apps_and_modes_in_window() {
        let repo = HistoryRepo::open_in_memory().unwrap();
        let now = 1_800_000_000_000u64;
        repo.insert(&entry("a", now - 60_000)).unwrap();
        repo.insert(&entry("b", now - 120_000)).unwrap();
        let mut notes = entry("c", now - 180_000);
        notes.mode = "notes".into();
        notes.app_name = Some("Obsidian".into());
        notes.final_text = "Three words here.".into();
        repo.insert(&notes).unwrap();
        let mut old = entry("d", now - 40 * 86_400_000);
        old.app_name = Some("Old".into());
        repo.insert(&old).unwrap();
        let mut empty = entry("e", now - 60_000);
        empty.final_text.clear();
        repo.insert(&empty).unwrap();

        let breakdown = repo.usage_breakdown(30, now).unwrap();
        assert_eq!(breakdown.apps[0].name, "Slack");
        assert_eq!(breakdown.apps[0].sessions, 2);
        assert_eq!(breakdown.apps[0].words, 4);
        assert_eq!(breakdown.apps[1].name, "Obsidian");
        assert_eq!(breakdown.apps[1].words, 3);
        assert_eq!(breakdown.modes[0].name, "dictate");
        assert_eq!(breakdown.modes[0].sessions, 2);
        assert_eq!(breakdown.modes[1].name, "notes");
        // The 40-day-old entry is outside the window, and a take without text
        // does not count as a session.
        assert!(breakdown.apps.iter().all(|bucket| bucket.name != "Old"));
        assert_eq!(breakdown.apps.iter().map(|b| b.sessions).sum::<u64>(), 3);
    }

    #[test]
    fn backup_round_trips_and_never_drops_existing_entries() {
        let repo = HistoryRepo::open_in_memory().unwrap();
        let mut first = entry("a", 1_000);
        first.audio_path = Some("audio/a.wav".into());
        repo.insert(&first).unwrap();
        let json = serde_json::to_string(&repo.backup().unwrap()).unwrap();
        let backup: HistoryBackup = serde_json::from_str(&json).unwrap();
        assert_eq!(backup.app, HISTORY_BACKUP_APP);
        assert_eq!(backup.version, HISTORY_BACKUP_VERSION);
        assert_eq!(backup.entries.len(), 1);
        // A backup carries no audio: the file stays on the old device.
        assert_eq!(backup.entries[0].audio_path, None);

        // Restoring into a fresh install brings the entry back with its id.
        let fresh = HistoryRepo::open_in_memory().unwrap();
        let summary = fresh.import_backup(&parse_backup(&json).unwrap()).unwrap();
        assert_eq!(
            summary,
            ImportSummary {
                imported: 1,
                skipped: 0,
                terms: 0,
                snippets: 0,
                replacements: 0
            }
        );
        assert_eq!(fresh.get("a").unwrap().unwrap().final_text, "Hello, world.");

        // Restoring the same file again changes nothing.
        let again = fresh.import_backup(&parse_backup(&json).unwrap()).unwrap();
        assert_eq!(
            again,
            ImportSummary {
                imported: 0,
                skipped: 1,
                terms: 0,
                snippets: 0,
                replacements: 0
            }
        );

        // A newer local copy of the same id is not overwritten by a restore.
        let mut newer = entry("a", 2_000);
        newer.final_text = "Edited locally.".into();
        fresh.insert(&newer).unwrap();
        assert_eq!(
            fresh
                .import_backup(&parse_backup(&json).unwrap())
                .unwrap()
                .skipped,
            1
        );
        assert_eq!(
            fresh.get("a").unwrap().unwrap().final_text,
            "Edited locally."
        );
    }

    #[test]
    fn backup_rejects_foreign_files_and_skips_empty_entries() {
        let repo = HistoryRepo::open_in_memory().unwrap();
        assert!(parse_backup("not json").is_err());
        assert!(parse_backup("{").is_err());
        let mut foreign = HistoryBackup {
            app: "some-other-app".into(),
            version: HISTORY_BACKUP_VERSION,
            exported_at_ms: 0,
            entries: Vec::new(),
            dictionary: Vec::new(),
            snippets: Vec::new(),
            replacements: Vec::new(),
        };
        assert!(parse_backup(&serde_json::to_string(&foreign).unwrap()).is_err());
        foreign.app = HISTORY_BACKUP_APP.into();
        foreign.version = HISTORY_BACKUP_VERSION + 1;
        assert!(parse_backup(&serde_json::to_string(&foreign).unwrap()).is_err());
        let mut empty = entry("empty", 1_000);
        empty.final_text = "   ".into();
        let backup = HistoryBackup {
            app: HISTORY_BACKUP_APP.into(),
            version: HISTORY_BACKUP_VERSION,
            exported_at_ms: 0,
            entries: vec![empty, entry("ok", 2_000)],
            dictionary: Vec::new(),
            snippets: Vec::new(),
            replacements: Vec::new(),
        };
        let summary = repo.import_backup(&backup).unwrap();
        assert_eq!(
            summary,
            ImportSummary {
                imported: 1,
                skipped: 1,
                terms: 0,
                snippets: 0,
                replacements: 0
            }
        );
    }

    #[test]
    fn backup_without_a_dictionary_still_parses() {
        // 0.1.5 added the dictionary field; files written before it must load.
        let json = r#"{
            "app": "oh-my-voice-type",
            "version": 1,
            "exported_at_ms": 0,
            "entries": []
        }"#;
        let backup = parse_backup(json).unwrap();
        assert!(backup.dictionary.is_empty());
        assert!(backup.snippets.is_empty());
        assert!(backup.replacements.is_empty());
    }

    fn entry(id: &str, ts: u64) -> HistoryEntry {
        HistoryEntry {
            id: id.into(),
            created_at_ms: ts,
            mode: "dictate".into(),
            app_name: Some("Slack".into()),
            raw_text: "hello um world".into(),
            final_text: "Hello, world.".into(),
            asr_ms: Some(200),
            cleanup_ms: Some(400),
            insert_ok: true,
            pinned: false,
            delivery_status: "inserted".into(),
            warnings_json: "[]".into(),
            ..HistoryEntry::default()
        }
    }

    #[test]
    fn all_matching_is_not_cut_to_one_page_and_refuses_an_oversized_set() {
        let repo = HistoryRepo::open_in_memory().unwrap();
        for i in 0..250u64 {
            let mut item = entry(&format!("e{i}"), 1_000 + i);
            item.mode = if i % 2 == 0 { "dictate" } else { "notes" }.into();
            repo.insert(&item).unwrap();
        }
        // More than the 200 a page returns: undo must see every entry.
        let all = repo
            .all_matching(&HistoryFilter::default(), 5_000)
            .unwrap()
            .unwrap();
        assert_eq!(all.len(), 250);
        let notes = repo
            .all_matching(
                &HistoryFilter {
                    mode: Some("notes".into()),
                    ..HistoryFilter::default()
                },
                5_000,
            )
            .unwrap()
            .unwrap();
        assert_eq!(notes.len(), 125);
        assert!(notes.iter().all(|item| item.mode == "notes"));
        // Exactly at the cap still fits; one more does not.
        assert_eq!(
            repo.all_matching(&HistoryFilter::default(), 250)
                .unwrap()
                .map(|items| items.len()),
            Some(250)
        );
        assert!(repo
            .all_matching(&HistoryFilter::default(), 249)
            .unwrap()
            .is_none());
    }

    #[test]
    fn updating_final_text_keeps_the_raw_transcript() {
        let repo = HistoryRepo::open_in_memory().unwrap();
        repo.insert(&entry("a", 1000)).unwrap();
        let updated = repo.update_final_text("a", "Hello, world!").unwrap();
        assert_eq!(updated.final_text, "Hello, world!");
        assert_eq!(updated.raw_text, "hello um world");
        assert_eq!(repo.get("a").unwrap().unwrap().final_text, "Hello, world!");
        assert!(repo.update_final_text("a", "   ").is_err());
        assert!(repo.update_final_text("missing", "text").is_err());
    }

    #[test]
    fn crud_and_search() {
        let repo = HistoryRepo::open_in_memory().unwrap();
        repo.insert(&entry("a", 1000)).unwrap();
        repo.insert(&entry("b", 2000)).unwrap();
        let page = repo.list(10, 0, None).unwrap();
        assert_eq!(page.total, 2);
        assert_eq!(page.entries[0].id, "b");
        assert_eq!(page.entries[0].delivery_status, "inserted");

        let hits = repo.list(10, 0, Some("um")).unwrap();
        assert_eq!(hits.total, 2);
        repo.set_pinned("a", true).unwrap();
        let page = repo.list(10, 0, None).unwrap();
        assert_eq!(page.entries[0].id, "a");
        let recent = repo
            .list_filtered(&HistoryFilter {
                limit: 1,
                newest_first: true,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(
            recent.entries[0].id, "b",
            "a pinned old entry is not recent"
        );
        repo.delete("a").unwrap();
        assert_eq!(repo.count().unwrap(), 1);
    }

    #[test]
    fn filters_by_app_and_lists_apps_by_usage() {
        let repo = HistoryRepo::open_in_memory().unwrap();
        repo.insert(&entry("a", 1000)).unwrap();
        repo.insert(&entry("b", 2000)).unwrap();
        let mut code = entry("c", 3000);
        code.app_name = Some("Code".into());
        repo.insert(&code).unwrap();
        let page = repo
            .list_filtered(&HistoryFilter {
                app_name: Some("Code".into()),
                limit: 10,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(page.total, 1);
        assert_eq!(page.entries[0].id, "c");
        assert_eq!(repo.apps().unwrap(), vec!["Slack", "Code"]);
    }

    #[test]
    fn pin_filtered_protects_matching_entries_from_pruning() {
        let repo = HistoryRepo::open_in_memory().unwrap();
        let mut code = entry("code", 1_000);
        code.app_name = Some("Code".into());
        repo.insert(&code).unwrap();
        repo.insert(&entry("chat", 2_000)).unwrap();

        let filter = HistoryFilter {
            app_name: Some("Code".into()),
            ..Default::default()
        };
        assert_eq!(repo.set_pinned_filtered(&filter, true).unwrap(), 1);
        assert!(repo.get("code").unwrap().unwrap().pinned);
        assert!(!repo.get("chat").unwrap().unwrap().pinned);

        // The pinned match survives retention; the rest is pruned.
        let settings = HistorySettings {
            retention_days: Some(1),
            ..Default::default()
        };
        let audio = repo.prune_with_audio(&settings, 100 * 86_400_000).unwrap();
        assert!(audio.is_empty());
        assert_eq!(repo.count().unwrap(), 1);
        assert!(repo.get("code").unwrap().is_some());
        assert!(repo.get("chat").unwrap().is_none());

        // Unpinning with no filter clears every flag again.
        assert_eq!(
            repo.set_pinned_filtered(&HistoryFilter::default(), false)
                .unwrap(),
            1
        );
        assert!(!repo.get("code").unwrap().unwrap().pinned);
    }

    #[test]
    fn pending_source_is_unique_across_retries() {
        let repo = HistoryRepo::open_in_memory().unwrap();
        let mut first = entry("first", 1000);
        first.source_pending_id = Some("pending-1".into());
        repo.insert(&first).unwrap();
        let mut retry = entry("retry", 2000);
        retry.source_pending_id = Some("pending-1".into());
        repo.insert(&retry).unwrap();
        let page = repo.list(10, 0, None).unwrap();
        assert_eq!(page.total, 1);
        assert_eq!(page.entries[0].id, "retry");
    }

    #[test]
    fn manual_insert_marks_the_recovered_entry_delivered() {
        let repo = HistoryRepo::open_in_memory().unwrap();
        let mut recovered = entry("recovered", 1000);
        recovered.source_pending_id = Some("pending-1".into());
        recovered.delivery_status = "needs_review".into();
        recovered.insert_ok = false;
        repo.insert(&recovered).unwrap();
        let mut other = entry("other", 2000);
        other.source_pending_id = Some("pending-2".into());
        other.delivery_status = "failed".into();
        other.insert_ok = false;
        repo.insert(&other).unwrap();

        repo.set_delivery_for_pending("pending-1", "inserted")
            .unwrap();

        let updated = repo.get("recovered").unwrap().unwrap();
        assert_eq!(updated.delivery_status, "inserted");
        assert!(updated.insert_ok);
        // An entry from another pending task keeps its status.
        let untouched = repo.get("other").unwrap().unwrap();
        assert_eq!(untouched.delivery_status, "failed");
        assert!(!untouched.insert_ok);
    }

    #[test]
    fn delete_filtered_removes_only_matching_entries() {
        let repo = HistoryRepo::open_in_memory().unwrap();
        repo.insert(&entry("keep", 1000)).unwrap();
        let mut code = entry("code", 3000);
        code.app_name = Some("Code".into());
        code.audio_path = Some("audio/code.wav".into());
        repo.insert(&code).unwrap();

        let (deleted, audio) = repo
            .delete_filtered(&HistoryFilter {
                app_name: Some("Code".into()),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(deleted, 1);
        assert_eq!(audio, vec!["audio/code.wav"]);
        assert!(repo.get("code").unwrap().is_none());
        assert_eq!(repo.count().unwrap(), 1);
    }

    #[test]
    fn clearing_the_recording_keeps_the_text() {
        let repo = HistoryRepo::open_in_memory().unwrap();
        let mut voiced = entry("voiced", 1000);
        voiced.audio_path = Some("audio/voiced.wav".into());
        repo.insert(&voiced).unwrap();

        assert_eq!(
            repo.clear_audio_path("voiced").unwrap().as_deref(),
            Some("audio/voiced.wav")
        );
        let kept = repo.get("voiced").unwrap().unwrap();
        assert!(kept.audio_path.is_none());
        assert_eq!(kept.final_text, voiced.final_text);
        // The second call has nothing left to forget.
        assert_eq!(repo.clear_audio_path("voiced").unwrap(), None);
    }

    #[test]
    fn restore_puts_entries_back_without_their_recordings() {
        let repo = HistoryRepo::open_in_memory().unwrap();
        let mut removed = entry("removed", 1_000);
        removed.audio_path = Some("audio/removed.wav".into());
        repo.insert(&removed).unwrap();
        let taken = repo.get("removed").unwrap().unwrap();
        repo.delete("removed").unwrap();

        assert_eq!(repo.restore(&[taken]).unwrap(), 1);
        let back = repo.get("removed").unwrap().unwrap();
        assert_eq!(back.final_text, removed.final_text);
        assert!(back.audio_path.is_none());
        // Restoring the same entry again changes nothing.
        assert_eq!(repo.restore(&[removed]).unwrap(), 0);
    }

    #[test]
    fn clearing_all_recordings_keeps_every_transcript() {
        let repo = HistoryRepo::open_in_memory().unwrap();
        let mut voiced = entry("voiced", 1000);
        voiced.audio_path = Some("audio/voiced.wav".into());
        repo.insert(&voiced).unwrap();
        repo.insert(&entry("typed", 2000)).unwrap();

        assert_eq!(repo.audio_paths().unwrap(), vec!["audio/voiced.wav"]);
        repo.clear_all_audio_paths().unwrap();
        assert!(repo.audio_paths().unwrap().is_empty());
        assert_eq!(repo.count().unwrap(), 2);
        assert!(repo.get("voiced").unwrap().unwrap().audio_path.is_none());
    }

    #[test]
    fn delete_filtered_searches_both_transcripts() {
        let repo = HistoryRepo::open_in_memory().unwrap();
        repo.insert(&entry("a", 1000)).unwrap();
        let mut b = entry("b", 2000);
        b.raw_text = "the standby power is high".into();
        b.final_text = "The standby power is high.".into();
        repo.insert(&b).unwrap();

        let (deleted, audio) = repo
            .delete_filtered(&HistoryFilter {
                query: Some("standby".into()),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(deleted, 1);
        assert!(audio.is_empty());
        assert!(repo.get("b").unwrap().is_none());
        assert!(repo.get("a").unwrap().is_some());
    }

    #[test]
    fn filters_combine_and_paginate() {
        let repo = HistoryRepo::open_in_memory().unwrap();
        let mut translated = entry("translated", 2000);
        translated.mode = "translate".into();
        translated.target_language = Some("German".into());
        translated.delivery_status = "copied".into();
        repo.insert(&translated).unwrap();
        repo.insert(&entry("dictated", 3000)).unwrap();
        let page = repo
            .list_filtered(&HistoryFilter {
                mode: Some("translate".into()),
                delivery: Some("copied".into()),
                pinned: Some(false),
                from_ms: Some(1000),
                to_ms: Some(2500),
                limit: 50,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(page.total, 1);
        assert_eq!(page.entries[0].id, "translated");
        assert_eq!(
            repo.list_filtered(&HistoryFilter {
                limit: 1,
                offset: 1,
                ..Default::default()
            })
            .unwrap()
            .entries[0]
                .id,
            "translated"
        );
    }

    #[test]
    fn additive_migration_preserves_old_rows() {
        let path = std::env::temp_dir().join(format!("ovt-history-{}.db", uuid::Uuid::new_v4()));
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(
                "CREATE TABLE history (
                    id TEXT PRIMARY KEY, created_at_ms INTEGER NOT NULL, mode TEXT NOT NULL,
                    app_name TEXT, raw_text TEXT NOT NULL, final_text TEXT NOT NULL,
                    asr_ms INTEGER, cleanup_ms INTEGER, insert_ok INTEGER NOT NULL DEFAULT 0,
                    pinned INTEGER NOT NULL DEFAULT 0
                );
                INSERT INTO history VALUES ('old', 1000, 'dictate', NULL, 'raw', 'final', 1, 2, 1, 0);",
            )
            .unwrap();
        }
        let repo = HistoryRepo::open(&path).unwrap();
        let old = repo.get("old").unwrap().unwrap();
        assert_eq!(old.final_text, "final");
        assert_eq!(old.delivery_status, "inserted");
        assert_eq!(old.warnings_json, "[]");
        assert!(old.audio_path.is_none());
        drop(repo);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn prune_respects_pinned_and_returns_audio() {
        let repo = HistoryRepo::open_in_memory().unwrap();
        let mut old = entry("old", 1_000);
        old.audio_path = Some("old.wav".into());
        repo.insert(&old).unwrap();
        let mut pinned = entry("old2", 1_000);
        pinned.audio_path = Some("pinned.wav".into());
        repo.insert(&pinned).unwrap();
        repo.set_pinned("old2", true).unwrap();
        let settings = HistorySettings {
            retention_days: Some(1),
            ..Default::default()
        };
        let audio = repo.prune_with_audio(&settings, 100 * 86_400_000).unwrap();
        assert_eq!(audio, vec!["old.wav"]);
        assert_eq!(repo.count().unwrap(), 1);
    }

    #[test]
    fn repo_is_send_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<HistoryRepo>();
    }
}
