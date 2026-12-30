use crate::config::scrub_sensitive;
use anyhow::{Context, Result};
use chrono::{Duration, Utc};
use rusqlite::{params, Connection, OptionalExtension, Row, Transaction, TransactionBehavior};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::sync::{Mutex, MutexGuard};

pub const OPEN_STATUSES: [&str; 4] = ["ready", "pending_triage", "needs_info", "in_progress"];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TicketRow {
    pub id: String,
    pub chat_id: i64,
    pub trigger_message_id: i64,
    pub author_label: String,
    pub author_hash: String,
    pub author_tg_id: Option<i64>,
    pub author_username: Option<String>,
    pub kind: String,
    pub status: String,
    pub raw_text: String,
    pub ai_title: Option<String>,
    pub ai_summary_ru: Option<String>,
    pub ai_area: Option<String>,
    pub ai_media_notes_ru: Option<String>,
    pub ai_duplicate_of: Option<String>,
    pub triage_attempts: i64,
    pub triage_inflight: i64,
    pub created_at: String,
    pub updated_at: String,
    pub triaged_at: Option<String>,
    pub resolution_note: Option<String>,
}

impl TicketRow {
    pub fn display_author(&self) -> String {
        if self.author_label.contains("id:") {
            return self.author_label.clone();
        }
        match (self.author_tg_id, self.author_username.as_deref()) {
            (Some(uid), Some(uname)) if !uname.trim().is_empty() => {
                let clean = uname.trim().trim_start_matches('@');
                format!("{} (@{clean}, id: {uid})", self.author_label)
            }
            (Some(uid), _) => format!("{} (id: {uid})", self.author_label),
            _ => self.author_label.clone(),
        }
    }

    pub fn display_title(&self) -> String {
        if let Some(title) = &self.ai_title {
            if !title.trim().is_empty() {
                return title.trim().to_string();
            }
        }
        let first_line = self
            .raw_text
            .lines()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("Без текста")
            .trim();
        truncate_chars(first_line, 70)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AttachmentRow {
    pub id: i64,
    pub ticket_id: String,
    pub kind: String,
    pub rel_path: String,
    pub mime_type: String,
    pub size_bytes: i64,
    pub oversize_mb: Option<f64>,
    pub file_unique_id: String,
}

pub struct NewAttachment<'a> {
    pub ticket_id: &'a str,
    pub kind: &'a str,
    pub rel_path: &'a str,
    pub mime_type: &'a str,
    pub size_bytes: i64,
    pub oversize_mb: Option<f64>,
    pub file_unique_id: &'a str,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TriageResult {
    pub ticket_id: String,
    pub kind: String,
    pub title: String,
    pub summary_ru: String,
    pub area: String,
    #[serde(default)]
    pub media_notes_ru: String,
    #[serde(default)]
    pub duplicate_of: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RelatedTicket {
    pub id: String,
    pub status: String,
    pub kind: String,
    pub title: String,
    pub summary_ru: String,
    pub match_source: String,
}

impl TriageResult {
    pub fn validate(&self) -> Result<()> {
        if self.ticket_id.trim().is_empty() {
            anyhow::bail!("ticket_id is empty");
        }
        if !matches!(self.kind.as_str(), "bug" | "idea" | "ux") {
            anyhow::bail!("invalid kind: {}", self.kind);
        }
        if self.title.trim().is_empty() {
            anyhow::bail!("title is empty");
        }
        if self.summary_ru.trim().is_empty() {
            anyhow::bail!("summary_ru is empty");
        }
        if self.area.trim().is_empty() {
            anyhow::bail!("area is empty");
        }
        Ok(())
    }
}

pub struct NewTicketInput {
    pub prefix: String,
    pub chat_id: i64,
    pub trigger_message_id: i64,
    pub author_label: String,
    pub author_hash: String,
    pub author_tg_id: Option<i64>,
    pub author_username: Option<String>,
    pub kind: String,
    pub raw_text: String,
    pub parent_message: Option<(i64, String)>,
}

pub fn iso_now() -> String {
    Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

pub fn plural_ru<'a>(count: usize, one: &'a str, few: &'a str, many: &'a str) -> &'a str {
    let n = count % 100;
    if (11..=19).contains(&n) {
        return many;
    }
    match n % 10 {
        1 => one,
        2..=4 => few,
        _ => many,
    }
}

pub fn kind_label_ru(kind: &str) -> &str {
    match kind {
        "bug" => "Баг",
        "idea" => "Идея",
        "ux" => "UX",
        other => other,
    }
}

pub fn status_label_ru(status: &str) -> &str {
    match status {
        "pending_triage" => "ожидает разбора",
        "ready" => "готов к работе",
        "needs_info" => "нужны детали",
        "in_progress" => "в работе",
        "done" => "готово",
        "rejected" => "отклонён",
        other => other,
    }
}

pub fn area_label_ru(area: &str) -> &str {
    match area {
        "player" => "Плеер",
        "library" => "Медиатека",
        "search" => "Поиск",
        "karaoke" => "Караоке",
        "offline" => "Офлайн",
        "tidy" => "Наведение порядка",
        "server" => "Сервер",
        "ui" => "Интерфейс",
        "api" => "API",
        "core" => "Ядро",
        "infra" => "Инфра",
        "other" => "Другое",
        other => other,
    }
}

/// Word-safe truncation: never cuts a word in half; appends `…` when trimmed.
pub fn truncate_chars(text: &str, max_chars: usize) -> String {
    let trimmed = text.trim();
    if trimmed.chars().count() <= max_chars {
        return trimmed.to_string();
    }
    if max_chars <= 1 {
        return trimmed.chars().take(max_chars).collect();
    }
    let slice: String = trimmed.chars().take(max_chars - 1).collect();
    if let Some(pos) = slice.rfind(char::is_whitespace) {
        let candidate = slice[..pos].trim_end_matches(|c: char| {
            c.is_whitespace() || matches!(c, ',' | ';' | ':' | '-' | '—')
        });
        if !candidate.is_empty() {
            return format!("{candidate}…");
        }
    }
    format!("{}…", slice.trim_end())
}

fn row_to_ticket(row: &Row<'_>) -> rusqlite::Result<TicketRow> {
    Ok(TicketRow {
        id: row.get("id")?,
        chat_id: row.get("chat_id")?,
        trigger_message_id: row.get("trigger_message_id")?,
        author_label: row.get("author_label")?,
        author_hash: row.get("author_hash")?,
        author_tg_id: row.get("author_tg_id")?,
        author_username: row.get("author_username")?,
        kind: row.get("kind")?,
        status: row.get("status")?,
        raw_text: row.get("raw_text")?,
        ai_title: row.get("ai_title")?,
        ai_summary_ru: row.get("ai_summary_ru")?,
        ai_area: row.get("ai_area")?,
        ai_media_notes_ru: row.get("ai_media_notes_ru")?,
        ai_duplicate_of: row.get("ai_duplicate_of")?,
        triage_attempts: row.get("triage_attempts")?,
        triage_inflight: row.get("triage_inflight")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
        triaged_at: row.get("triaged_at")?,
        resolution_note: row.get("resolution_note")?,
    })
}

fn row_to_attachment(row: &Row<'_>) -> rusqlite::Result<AttachmentRow> {
    Ok(AttachmentRow {
        id: row.get("id")?,
        ticket_id: row.get("ticket_id")?,
        kind: row.get("kind")?,
        rel_path: row.get("rel_path")?,
        mime_type: row.get("mime_type")?,
        size_bytes: row.get("size_bytes")?,
        oversize_mb: row.get("oversize_mb")?,
        file_unique_id: row.get("file_unique_id")?,
    })
}

pub struct FeedbackStore {
    conn: Mutex<Connection>,
}

impl FeedbackStore {
    pub(crate) fn lock_conn(&self) -> Result<MutexGuard<'_, Connection>> {
        self.conn
            .lock()
            .map_err(|_| anyhow::anyhow!("SQLite store mutex poisoned"))
    }
    pub fn open(db_path: &Path) -> Result<Self> {
        if let Some(parent) = db_path.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("Failed to create {}", parent.display()))?;
        }
        let conn = Connection::open(db_path)
            .with_context(|| format!("Failed to open SQLite {}", db_path.display()))?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             PRAGMA synchronous=NORMAL;
             CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT);
             CREATE TABLE IF NOT EXISTS tickets (
                id TEXT PRIMARY KEY,
                chat_id INTEGER NOT NULL,
                trigger_message_id INTEGER NOT NULL,
                author_label TEXT NOT NULL,
                author_hash TEXT NOT NULL,
                kind TEXT NOT NULL,
                status TEXT NOT NULL,
                raw_text TEXT NOT NULL,
                ai_title TEXT,
                ai_summary_ru TEXT,
                ai_area TEXT,
                ai_media_notes_ru TEXT,
                ai_duplicate_of TEXT,
                triage_attempts INTEGER NOT NULL DEFAULT 0,
                triage_inflight INTEGER NOT NULL DEFAULT 0,
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL,
                triaged_at TEXT,
                resolution_note TEXT,
                author_tg_id INTEGER,
                author_username TEXT,
                prev_status TEXT
             );
             CREATE TABLE IF NOT EXISTS ticket_messages (
                chat_id INTEGER NOT NULL,
                message_id INTEGER NOT NULL,
                ticket_id TEXT NOT NULL,
                role TEXT NOT NULL,
                body TEXT NOT NULL,
                created_at TEXT NOT NULL,
                PRIMARY KEY (chat_id, message_id)
             );
             CREATE TABLE IF NOT EXISTS attachments (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                ticket_id TEXT NOT NULL,
                kind TEXT NOT NULL,
                rel_path TEXT NOT NULL,
                mime_type TEXT NOT NULL,
                size_bytes INTEGER NOT NULL,
                oversize_mb REAL,
                file_unique_id TEXT NOT NULL,
                UNIQUE(ticket_id, file_unique_id)
             );",
        )?;

        Self::migrate_v1_to_v2(&conn)?;
        Self::migrate_v2_to_v3_fts(&conn)?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    /// Idempotent v2 -> v3 migration: creates FTS5 index (`unicode61`) and backfills existing DBs.
    fn migrate_v2_to_v3_fts(conn: &Connection) -> Result<()> {
        conn.execute_batch(
            "CREATE VIRTUAL TABLE IF NOT EXISTS tickets_fts USING fts5(
                ticket_id UNINDEXED,
                content,
                tokenize='unicode61'
             );",
        )?;
        let fts_count: i64 =
            conn.query_row("SELECT COUNT(*) FROM tickets_fts", [], |row| row.get(0))?;
        if fts_count == 0 {
            let mut stmt = conn.prepare("SELECT id FROM tickets WHERE status != 'trashed'")?;
            let ids: Vec<String> = stmt
                .query_map([], |row| row.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            for id in ids {
                Self::sync_ticket_fts_conn(conn, &id)?;
            }
        }
        Ok(())
    }

    pub(crate) fn sync_ticket_fts_conn(conn: &Connection, ticket_id: &str) -> Result<()> {
        conn.execute("DELETE FROM tickets_fts WHERE ticket_id = ?1", [ticket_id])?;
        let row: Option<(String, String, String, String, String)> = conn
            .query_row(
                "SELECT status, COALESCE(ai_title, ''), COALESCE(ai_summary_ru, ''), raw_text, COALESCE(ai_area, '')
                 FROM tickets WHERE id = ?1",
                [ticket_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .optional()?;
        if let Some((status, ai_title, ai_summary, raw_text, ai_area)) = row {
            if status != "trashed" {
                let parts: Vec<&str> = [
                    ai_title.trim(),
                    ai_summary.trim(),
                    raw_text.trim(),
                    ai_area.trim(),
                ]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect();
                if !parts.is_empty() {
                    let content = scrub_sensitive(&parts.join("\n"));
                    conn.execute(
                        "INSERT INTO tickets_fts(ticket_id, content) VALUES (?1, ?2)",
                        params![ticket_id, content],
                    )?;
                }
            }
        }
        Ok(())
    }

    /// Idempotent lossless v1 -> v2 migration for existing HomeMusic feedback.db databases.
    fn migrate_v1_to_v2(conn: &Connection) -> Result<()> {
        let mut stmt = conn.prepare("PRAGMA table_info(tickets)")?;
        let cols: Vec<String> = stmt
            .query_map([], |row| row.get::<_, String>(1))?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        if !cols.iter().any(|c| c == "author_tg_id") {
            conn.execute("ALTER TABLE tickets ADD COLUMN author_tg_id INTEGER", [])?;
        }
        if !cols.iter().any(|c| c == "author_username") {
            conn.execute("ALTER TABLE tickets ADD COLUMN author_username TEXT", [])?;
        }
        if !cols.iter().any(|c| c == "prev_status") {
            conn.execute("ALTER TABLE tickets ADD COLUMN prev_status TEXT", [])?;
        }
        Ok(())
    }

    pub fn get_meta(&self, key: &str) -> Result<Option<String>> {
        let conn = self.lock_conn()?;
        let val = conn
            .query_row("SELECT value FROM meta WHERE key = ?1", [key], |row| {
                row.get::<_, Option<String>>(0)
            })
            .optional()?
            .flatten();
        Ok(val)
    }

    pub fn set_meta(&self, key: &str, value: &str) -> Result<()> {
        let conn = self.lock_conn()?;
        conn.execute(
            "INSERT INTO meta(key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    pub fn create_ticket(&self, input: NewTicketInput) -> Result<TicketRow> {
        let now = iso_now();
        let ticket_id = {
            let conn = self.lock_conn()?;
            let tx = Transaction::new_unchecked(&conn, TransactionBehavior::Immediate)?;
            let seq: u32 = tx
                .query_row("SELECT value FROM meta WHERE key = 'next_seq'", [], |row| {
                    row.get::<_, Option<String>>(0)
                })
                .optional()?
                .flatten()
                .and_then(|s| s.parse::<u32>().ok())
                .unwrap_or(1);
            tx.execute(
                "INSERT INTO meta(key, value) VALUES ('next_seq', ?1)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                [&(seq + 1).to_string()],
            )?;
            let ticket_id = format!("{}-{seq:03}", input.prefix);

            tx.execute(
                "INSERT INTO tickets(
                    id, chat_id, trigger_message_id, author_label, author_hash,
                    author_tg_id, author_username, kind, status, raw_text, created_at, updated_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'pending_triage', ?9, ?10, ?11)",
                params![
                    ticket_id,
                    input.chat_id,
                    input.trigger_message_id,
                    input.author_label,
                    input.author_hash,
                    input.author_tg_id,
                    input.author_username,
                    input.kind,
                    input.raw_text,
                    now,
                    now
                ],
            )?;

            tx.execute(
                "INSERT OR IGNORE INTO ticket_messages VALUES (?1, ?2, ?3, 'user', ?4, ?5)",
                params![
                    input.chat_id,
                    input.trigger_message_id,
                    ticket_id,
                    input.raw_text,
                    now
                ],
            )?;

            if let Some((parent_msg_id, parent_body)) = input.parent_message {
                tx.execute(
                    "INSERT OR IGNORE INTO ticket_messages VALUES (?1, ?2, ?3, 'parent', ?4, ?5)",
                    params![input.chat_id, parent_msg_id, ticket_id, parent_body, now],
                )?;
            }
            Self::sync_ticket_fts_conn(&tx, &ticket_id)?;
            tx.commit()?;
            ticket_id
        };

        self.get_ticket(&ticket_id)?
            .with_context(|| format!("Created ticket {ticket_id} missing on readback"))
    }

    pub fn get_ticket(&self, ticket_id: &str) -> Result<Option<TicketRow>> {
        let conn = self.lock_conn()?;
        let row = conn
            .query_row(
                "SELECT * FROM tickets WHERE id = ?1",
                [ticket_id],
                row_to_ticket,
            )
            .optional()?;
        Ok(row)
    }

    /// Supports both legacy `F-001` and new `<PREFIX>-029` IDs (and bare numbers like `29`).
    pub fn find_ticket_flexible(&self, raw: &str, prefix: &str) -> Result<Option<TicketRow>> {
        let cleaned = raw.trim().trim_start_matches('#').to_uppercase();
        if let Some(hit) = self.get_ticket(&cleaned)? {
            return Ok(Some(hit));
        }
        if let Ok(num) = cleaned.parse::<u32>() {
            let with_prefix = format!("{prefix}-{num:03}");
            if let Some(hit) = self.get_ticket(&with_prefix)? {
                return Ok(Some(hit));
            }
            let legacy = format!("F-{num:03}");
            if let Some(hit) = self.get_ticket(&legacy)? {
                return Ok(Some(hit));
            }
        }
        Ok(None)
    }

    pub fn find_ticket_by_message(&self, chat_id: i64, message_id: i64) -> Result<Option<String>> {
        let conn = self.lock_conn()?;
        let hit = conn
            .query_row(
                "SELECT ticket_id FROM ticket_messages WHERE chat_id = ?1 AND message_id = ?2",
                params![chat_id, message_id],
                |row| row.get::<_, String>(0),
            )
            .optional()?;
        Ok(hit)
    }

    pub fn record_message(
        &self,
        chat_id: i64,
        message_id: i64,
        ticket_id: &str,
        role: &str,
        body: &str,
    ) -> Result<()> {
        let conn = self.lock_conn()?;
        conn.execute(
            "INSERT OR IGNORE INTO ticket_messages VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![chat_id, message_id, ticket_id, role, body, iso_now()],
        )?;
        Ok(())
    }

    pub fn append_to_ticket(
        &self,
        ticket_id: &str,
        chat_id: i64,
        message_id: i64,
        body: &str,
        reset_triage: bool,
    ) -> Result<()> {
        let Some(ticket) = self.get_ticket(ticket_id)? else {
            return Ok(());
        };
        let now = iso_now();
        let new_text = if body.trim().is_empty() {
            ticket.raw_text
        } else if ticket.raw_text.trim().is_empty() {
            body.trim().to_string()
        } else {
            format!("{}\n{}", ticket.raw_text, body.trim())
        };
        let conn = self.lock_conn()?;
        conn.execute(
            "INSERT OR IGNORE INTO ticket_messages VALUES (?1, ?2, ?3, 'user', ?4, ?5)",
            params![chat_id, message_id, ticket_id, body, now],
        )?;
        if reset_triage {
            conn.execute(
                "UPDATE tickets
                 SET raw_text = ?1, status = 'pending_triage', triage_attempts = 0,
                     triage_inflight = 0, updated_at = ?2
                 WHERE id = ?3",
                params![new_text, now, ticket_id],
            )?;
        } else {
            conn.execute(
                "UPDATE tickets SET raw_text = ?1, updated_at = ?2 WHERE id = ?3",
                params![new_text, now, ticket_id],
            )?;
        }
        Self::sync_ticket_fts_conn(&conn, ticket_id)?;
        Ok(())
    }

    pub fn has_attachment(&self, ticket_id: &str, file_unique_id: &str) -> Result<bool> {
        let conn = self.lock_conn()?;
        let exists = conn
            .query_row(
                "SELECT 1 FROM attachments WHERE ticket_id = ?1 AND file_unique_id = ?2",
                params![ticket_id, file_unique_id],
                |_| Ok(true),
            )
            .optional()?
            .unwrap_or(false);
        Ok(exists)
    }

    pub fn list_attachments(&self, ticket_id: &str) -> Result<Vec<AttachmentRow>> {
        let conn = self.lock_conn()?;
        let mut stmt =
            conn.prepare("SELECT * FROM attachments WHERE ticket_id = ?1 ORDER BY id ASC")?;
        let rows = stmt
            .query_map([ticket_id], row_to_attachment)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub fn add_attachment(&self, att: NewAttachment<'_>) -> Result<()> {
        let conn = self.lock_conn()?;
        conn.execute(
            "INSERT OR IGNORE INTO attachments(
                ticket_id, kind, rel_path, mime_type, size_bytes, oversize_mb, file_unique_id
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                att.ticket_id,
                att.kind,
                att.rel_path,
                att.mime_type,
                att.size_bytes,
                att.oversize_mb,
                att.file_unique_id
            ],
        )?;
        Ok(())
    }

    pub fn list_tickets(
        &self,
        statuses: Option<&[&str]>,
        chat_id: Option<i64>,
    ) -> Result<Vec<TicketRow>> {
        let mut clauses: Vec<String> = Vec::new();
        let mut bound: Vec<rusqlite::types::Value> = Vec::new();

        if let Some(st) = statuses {
            if !st.is_empty() {
                let placeholders: Vec<&str> = st.iter().map(|_| "?").collect();
                clauses.push(format!("status IN ({})", placeholders.join(", ")));
                for s in st {
                    bound.push(rusqlite::types::Value::Text((*s).to_string()));
                }
            }
        }
        if let Some(cid) = chat_id {
            clauses.push("chat_id = ?".to_string());
            bound.push(rusqlite::types::Value::Integer(cid));
        }

        let sql = if clauses.is_empty() {
            "SELECT * FROM tickets ORDER BY created_at ASC, id ASC".to_string()
        } else {
            format!(
                "SELECT * FROM tickets WHERE {} ORDER BY created_at ASC, id ASC",
                clauses.join(" AND ")
            )
        };

        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt
            .query_map(rusqlite::params_from_iter(bound), row_to_ticket)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub fn migrate_chat(&self, old_chat_id: i64, new_chat_id: i64) -> Result<()> {
        if self.get_meta("locked_chat_id")?.as_deref() == Some(&old_chat_id.to_string()) {
            self.set_meta("locked_chat_id", &new_chat_id.to_string())?;
        }
        let conn = self.lock_conn()?;
        conn.execute(
            "UPDATE tickets SET chat_id = ?1 WHERE chat_id = ?2",
            params![new_chat_id, old_chat_id],
        )?;
        conn.execute(
            "UPDATE OR IGNORE ticket_messages SET chat_id = ?1 WHERE chat_id = ?2",
            params![new_chat_id, old_chat_id],
        )?;
        Ok(())
    }

    pub fn mark_triage_started(&self, ticket_id: &str) -> Result<()> {
        let conn = self.lock_conn()?;
        conn.execute(
            "UPDATE tickets
             SET triage_inflight = 1, triage_attempts = triage_attempts + 1
             WHERE id = ?1",
            [ticket_id],
        )?;
        Ok(())
    }

    pub fn reset_triage_inflight(&self, ticket_id: Option<&str>) -> Result<()> {
        let conn = self.lock_conn()?;
        match ticket_id {
            Some(id) => {
                conn.execute("UPDATE tickets SET triage_inflight = 0 WHERE id = ?1", [id])?;
            }
            None => {
                conn.execute(
                    "UPDATE tickets SET triage_inflight = 0 WHERE triage_inflight = 1",
                    [],
                )?;
            }
        }
        Ok(())
    }

    pub fn apply_triage_result(&self, result: &TriageResult) -> Result<Option<TicketRow>> {
        let now = iso_now();
        let clean_title = truncate_chars(&scrub_sensitive(result.title.trim()), 120);
        let clean_summary = truncate_chars(&scrub_sensitive(result.summary_ru.trim()), 1000);
        let clean_media = scrub_sensitive(result.media_notes_ru.trim());
        let clean_dup = result
            .duplicate_of
            .as_deref()
            .map(|d| scrub_sensitive(d).trim().to_string())
            .filter(|d| !d.is_empty());

        let affected = {
            let conn = self.lock_conn()?;
            let updated = conn.execute(
                "UPDATE tickets
                 SET kind = ?1, ai_title = ?2, ai_summary_ru = ?3, ai_area = ?4,
                     ai_media_notes_ru = ?5, ai_duplicate_of = ?6, status = 'ready',
                     triage_inflight = 0, triaged_at = ?7, updated_at = ?8
                 WHERE id = ?9 AND status != 'trashed'",
                params![
                    result.kind,
                    clean_title,
                    clean_summary,
                    result.area,
                    clean_media,
                    clean_dup,
                    now,
                    now,
                    result.ticket_id
                ],
            )?;
            if updated > 0 {
                Self::sync_ticket_fts_conn(&conn, &result.ticket_id)?;
            }
            updated
        };
        if affected == 0 {
            return Ok(None);
        }
        self.get_ticket(&result.ticket_id)
    }

    /// Find similar tickets via FTS5/BM25 (`unicode61`) plus recent open tickets, excluding `exclude_ticket_id`.
    pub fn find_related_tickets(
        &self,
        exclude_ticket_id: &str,
        query_text: &str,
        max_similar: usize,
        max_recent: usize,
    ) -> Result<Vec<RelatedTicket>> {
        let conn = self.lock_conn()?;
        let mut results: Vec<RelatedTicket> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();

        if max_similar > 0 {
            if let Some(fts_query) = build_fts_or_query(query_text) {
                let cutoff = (Utc::now() - Duration::days(60))
                    .to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
                let mut stmt = conn.prepare(
                    "SELECT t.*
                     FROM tickets_fts
                     JOIN tickets t ON t.id = tickets_fts.ticket_id
                     WHERE tickets_fts MATCH ?1
                       AND t.id != ?2
                       AND t.status != 'trashed'
                       AND (t.status IN ('ready', 'pending_triage', 'needs_info', 'in_progress') OR t.updated_at >= ?3)
                     ORDER BY bm25(tickets_fts) ASC
                     LIMIT ?4",
                )?;
                let rows = stmt
                    .query_map(
                        params![fts_query, exclude_ticket_id, cutoff, max_similar as i64],
                        row_to_ticket,
                    )?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                for row in rows {
                    if seen.insert(row.id.clone()) {
                        results.push(row_to_related(row, "fts5"));
                    }
                }
            }
        }

        let recent_target = if results.is_empty() {
            max_similar.saturating_add(max_recent)
        } else {
            max_recent
        };

        if recent_target > 0 {
            let fetch_limit = recent_target.saturating_add(results.len()) as i64;
            let mut stmt = conn.prepare(
                "SELECT * FROM tickets
                 WHERE id != ?1
                   AND status IN ('ready', 'pending_triage', 'needs_info', 'in_progress')
                 ORDER BY updated_at DESC, id DESC
                 LIMIT ?2",
            )?;
            let rows = stmt
                .query_map(params![exclude_ticket_id, fetch_limit], row_to_ticket)?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let mut added_recent = 0usize;
            for row in rows {
                if added_recent >= recent_target {
                    break;
                }
                if seen.insert(row.id.clone()) {
                    results.push(row_to_related(row, "recent"));
                    added_recent += 1;
                }
            }
        }

        Ok(results)
    }

    pub fn apply_action(
        &self,
        ticket_id: &str,
        status: &str,
        note: Option<&str>,
    ) -> Result<Option<TicketRow>> {
        {
            let conn = self.lock_conn()?;
            conn.execute(
                "UPDATE tickets
                 SET status = ?1, resolution_note = COALESCE(?2, resolution_note), updated_at = ?3
                 WHERE id = ?4",
                params![status, note, iso_now(), ticket_id],
            )?;
        }
        self.get_ticket(ticket_id)
    }
}

pub use crate::queue_md::write_queue_markdown;

fn build_fts_or_query(query_text: &str) -> Option<String> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut quoted: Vec<String> = Vec::new();
    for raw_tok in query_text.split(|c: char| !c.is_alphanumeric()) {
        let tok = raw_tok.to_lowercase();
        if tok.chars().count() < 3 || !seen.insert(tok.clone()) {
            continue;
        }
        quoted.push(format!("\"{tok}\""));
        if quoted.len() >= 10 {
            break;
        }
    }
    if quoted.is_empty() {
        None
    } else {
        Some(quoted.join(" OR "))
    }
}

fn row_to_related(row: TicketRow, match_source: &str) -> RelatedTicket {
    let title = scrub_sensitive(&row.display_title());
    let summary_ru = row
        .ai_summary_ru
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .map(scrub_sensitive)
        .unwrap_or_else(|| truncate_chars(&scrub_sensitive(&row.raw_text), 120));
    RelatedTicket {
        id: row.id,
        status: row.status,
        kind: row.kind,
        title,
        summary_ru,
        match_source: match_source.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lossless_v1_to_v2_migration_preserves_legacy_rows_and_adds_v2_tickets() {
        let dir = tempfile::tempdir().expect("tempdir");
        let db_path = dir.path().join("feedback.db");

        // Create legacy v1 schema without author_tg_id / author_username
        {
            let conn = Connection::open(&db_path).expect("open v1");
            conn.execute_batch(
                "CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT);
                 CREATE TABLE tickets (
                    id TEXT PRIMARY KEY, chat_id INTEGER NOT NULL, trigger_message_id INTEGER NOT NULL,
                    author_label TEXT NOT NULL, author_hash TEXT NOT NULL, kind TEXT NOT NULL,
                    status TEXT NOT NULL, raw_text TEXT NOT NULL, ai_title TEXT, ai_summary_ru TEXT,
                    ai_area TEXT, ai_media_notes_ru TEXT, ai_duplicate_of TEXT,
                    triage_attempts INTEGER NOT NULL DEFAULT 0, triage_inflight INTEGER NOT NULL DEFAULT 0,
                    created_at TEXT NOT NULL, updated_at TEXT NOT NULL, triaged_at TEXT, resolution_note TEXT
                 );
                 CREATE TABLE ticket_messages (chat_id INTEGER NOT NULL, message_id INTEGER NOT NULL, ticket_id TEXT NOT NULL, role TEXT NOT NULL, body TEXT NOT NULL, created_at TEXT NOT NULL, PRIMARY KEY (chat_id, message_id));
                 CREATE TABLE attachments (id INTEGER PRIMARY KEY AUTOINCREMENT, ticket_id TEXT NOT NULL, kind TEXT NOT NULL, rel_path TEXT NOT NULL, mime_type TEXT NOT NULL, size_bytes INTEGER NOT NULL, oversize_mb REAL, file_unique_id TEXT NOT NULL, UNIQUE(ticket_id, file_unique_id));
                 INSERT INTO meta VALUES ('next_seq', '29');
                 INSERT INTO tickets(id, chat_id, trigger_message_id, author_label, author_hash, kind, status, raw_text, created_at, updated_at)
                 VALUES ('F-028', -1001, 42, 'Legacy User', 'abc123', 'bug', 'ready', 'Old bug', '2026-12-20T10:00:00Z', '2026-12-20T10:00:00Z');",
            )
            .expect("seed v1");
        }

        let store = FeedbackStore::open(&db_path).expect("migrate v2");
        let legacy = store
            .find_ticket_flexible("F-028", "HM")
            .expect("find legacy")
            .expect("legacy present");
        assert_eq!(legacy.id, "F-028");
        assert_eq!(legacy.author_tg_id, None);
        assert_eq!(legacy.display_author(), "Legacy User");

        let created = store
            .create_ticket(NewTicketInput {
                prefix: "HM".into(),
                chat_id: -1001,
                trigger_message_id: 99,
                author_label: "Иван".into(),
                author_hash: "hash99".into(),
                author_tg_id: Some(41829301),
                author_username: Some("ivan_dev".into()),
                kind: "idea".into(),
                raw_text: "Плавные переходы между треками".into(),
                parent_message: None,
            })
            .expect("create v2");
        assert_eq!(created.id, "HM-029");
        assert_eq!(created.display_author(), "Иван (@ivan_dev, id: 41829301)");

        let queue_path = dir.path().join("QUEUE.md");
        write_queue_markdown(&store, "HomeMusic", &queue_path).expect("write queue");
        let md = fs::read_to_string(&queue_path).expect("read queue");
        assert!(md.contains("**F-028**"));
        assert!(md.contains("**HM-029**"));
        assert!(md.contains("Иван (@ivan_dev, id: 41829301)"));
        assert_eq!(
            truncate_chars("убрать кнопку и переработать сортировку", 22),
            "убрать кнопку и…"
        );

        // Verify v2 -> v3 FTS5 backfill & related search with hostile FTS5 syntax
        let related = store
            .find_related_tickets("HM-999", "OR \"плавные\" * (переходы): треками", 6, 5)
            .expect("fts search");
        assert!(related
            .iter()
            .any(|r| r.id == "HM-029" && r.match_source == "fts5"));

        // Empty query (screenshot-only) falls back to recent open tickets
        let fallback = store
            .find_related_tickets("HM-999", "   ", 6, 5)
            .expect("empty query fallback");
        assert!(fallback.iter().all(|r| r.match_source == "recent"));
        assert!(fallback.iter().any(|r| r.id == "HM-029"));
    }

    #[test]
    fn apply_triage_result_does_not_resurrect_trashed_ticket() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = FeedbackStore::open(&dir.path().join("feedback.db")).expect("open");
        let ticket = store
            .create_ticket(NewTicketInput {
                prefix: "HM".into(),
                chat_id: -1001,
                trigger_message_id: 10,
                author_label: "Олег".into(),
                author_hash: "h1".into(),
                author_tg_id: Some(100),
                author_username: None,
                kind: "bug".into(),
                raw_text: "Баг в очереди".into(),
                parent_message: None,
            })
            .expect("create");
        store.trash_ticket(&ticket.id).expect("trash");

        let res = store
            .apply_triage_result(&TriageResult {
                ticket_id: ticket.id.clone(),
                kind: "bug".into(),
                title: "Заголовок".into(),
                summary_ru: "Описание".into(),
                area: "ui".into(),
                media_notes_ru: String::new(),
                duplicate_of: None,
            })
            .expect("apply");
        assert!(res.is_none());
        let current = store.get_ticket(&ticket.id).expect("get").expect("row");
        assert_eq!(current.status, "trashed");
    }
}
