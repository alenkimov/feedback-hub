use crate::store::iso_now;
use crate::telegram::{TelegramClient, User};
use anyhow::{Context, Result};
use base64::Engine;
use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;
use std::sync::{Mutex, MutexGuard};
use tracing::{debug, warn};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatRecord {
    pub chat_id: i64,
    pub project_slug: String,
    pub title: String,
    pub kind: String,
    pub member_count: i64,
    pub avatar_rel_path: Option<String>,
    pub photo_unique_id: Option<String>,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemberRecord {
    pub chat_id: i64,
    pub tg_id: i64,
    pub username: Option<String>,
    pub full_name: String,
    pub role: String,
    pub avatar_rel_path: Option<String>,
    pub last_seen_at: String,
}

pub struct HubStateStore {
    conn: Mutex<Connection>,
}

impl HubStateStore {
    fn lock_conn(&self) -> Result<MutexGuard<'_, Connection>> {
        self.conn
            .lock()
            .map_err(|_| anyhow::anyhow!("Hub SQLite mutex poisoned"))
    }
    pub fn open(db_path: &Path) -> Result<Self> {
        if let Some(parent) = db_path.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("Failed to create {}", parent.display()))?;
        }
        let conn = Connection::open(db_path)
            .with_context(|| format!("Failed to open {}", db_path.display()))?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             PRAGMA synchronous=NORMAL;
             CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT);
             CREATE TABLE IF NOT EXISTS chats (
                chat_id INTEGER PRIMARY KEY,
                project_slug TEXT NOT NULL,
                title TEXT NOT NULL,
                kind TEXT NOT NULL,
                member_count INTEGER NOT NULL DEFAULT 0,
                avatar_rel_path TEXT,
                photo_unique_id TEXT,
                updated_at TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS chat_members (
                chat_id INTEGER NOT NULL,
                tg_id INTEGER NOT NULL,
                username TEXT,
                full_name TEXT NOT NULL,
                role TEXT NOT NULL DEFAULT 'member',
                avatar_rel_path TEXT,
                last_seen_at TEXT NOT NULL,
                PRIMARY KEY (chat_id, tg_id)
             );",
        )?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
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

    pub fn update_offset(&self) -> Result<Option<i64>> {
        Ok(self
            .get_meta("update_offset")?
            .and_then(|v| v.parse::<i64>().ok()))
    }

    pub fn set_update_offset(&self, offset: i64) -> Result<()> {
        self.set_meta("update_offset", &offset.to_string())
    }

    pub fn daily_triage_count(&self) -> Result<u32> {
        let today = Utc::now().format("%Y-%m-%d").to_string();
        if self.get_meta("daily_triage_day")?.as_deref() == Some(&today) {
            Ok(self
                .get_meta("daily_triage_count")?
                .and_then(|v| v.parse::<u32>().ok())
                .unwrap_or(0))
        } else {
            Ok(0)
        }
    }

    pub fn increment_daily_triage(&self) -> Result<u32> {
        let today = Utc::now().format("%Y-%m-%d").to_string();
        let next = self.daily_triage_count()? + 1;
        self.set_meta("daily_triage_day", &today)?;
        self.set_meta("daily_triage_count", &next.to_string())?;
        Ok(next)
    }

    pub fn owner_tg_id(&self) -> Result<Option<i64>> {
        Ok(self
            .get_meta("owner_tg_id")?
            .and_then(|v| v.parse::<i64>().ok()))
    }

    pub fn set_owner_tg_id(&self, tg_id: i64) -> Result<()> {
        self.set_meta("owner_tg_id", &tg_id.to_string())?;
        let conn = self.lock_conn()?;
        conn.execute("DELETE FROM meta WHERE key = 'claim_code'", [])?;
        Ok(())
    }

    pub fn effective_owner_tg_id(&self, env_owner: Option<i64>) -> Result<Option<i64>> {
        if env_owner.is_some() {
            return Ok(env_owner);
        }
        self.owner_tg_id()
    }

    pub fn get_or_create_claim_code(&self) -> Result<String> {
        if let Some(existing) = self.get_meta("claim_code")? {
            if existing.len() == 4 && existing.chars().all(|c| c.is_ascii_digit()) {
                return Ok(existing);
            }
        }
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.subsec_nanos())
            .unwrap_or(4821);
        let mixed = nanos ^ (std::process::id().wrapping_mul(2654435761));
        let code = format!("{:04}", 1000 + (mixed % 9000));
        self.set_meta("claim_code", &code)?;
        Ok(code)
    }

    pub fn get_chat(&self, chat_id: i64) -> Result<Option<ChatRecord>> {
        let conn = self.lock_conn()?;
        let row = conn
            .query_row(
                "SELECT chat_id, project_slug, title, kind, member_count,
                        avatar_rel_path, photo_unique_id, updated_at
                 FROM chats WHERE chat_id = ?1",
                [chat_id],
                |r| {
                    Ok(ChatRecord {
                        chat_id: r.get(0)?,
                        project_slug: r.get(1)?,
                        title: r.get(2)?,
                        kind: r.get(3)?,
                        member_count: r.get(4)?,
                        avatar_rel_path: r.get(5)?,
                        photo_unique_id: r.get(6)?,
                        updated_at: r.get(7)?,
                    })
                },
            )
            .optional()?;
        Ok(row)
    }

    pub fn upsert_chat(&self, rec: &ChatRecord) -> Result<()> {
        let conn = self.lock_conn()?;
        conn.execute(
            "INSERT INTO chats(
                chat_id, project_slug, title, kind, member_count,
                avatar_rel_path, photo_unique_id, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(chat_id) DO UPDATE SET
                project_slug = excluded.project_slug,
                title = excluded.title,
                kind = excluded.kind,
                member_count = excluded.member_count,
                avatar_rel_path = COALESCE(excluded.avatar_rel_path, chats.avatar_rel_path),
                photo_unique_id = COALESCE(excluded.photo_unique_id, chats.photo_unique_id),
                updated_at = excluded.updated_at",
            params![
                rec.chat_id,
                rec.project_slug,
                rec.title,
                rec.kind,
                rec.member_count,
                rec.avatar_rel_path,
                rec.photo_unique_id,
                rec.updated_at
            ],
        )?;
        Ok(())
    }

    pub fn upsert_member(
        &self,
        chat_id: i64,
        tg_id: i64,
        username: Option<&str>,
        full_name: &str,
        role: Option<&str>,
        avatar_rel_path: Option<&str>,
    ) -> Result<()> {
        let now = iso_now();
        let clean_uname = username
            .map(|u| u.trim().trim_start_matches('@').to_string())
            .filter(|u| !u.is_empty());
        let resolved_role = role.unwrap_or("member");
        let conn = self.lock_conn()?;
        conn.execute(
            "INSERT INTO chat_members(
                chat_id, tg_id, username, full_name, role, avatar_rel_path, last_seen_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(chat_id, tg_id) DO UPDATE SET
                username = COALESCE(excluded.username, chat_members.username),
                full_name = excluded.full_name,
                role = CASE
                    WHEN ?8 = 1 THEN excluded.role
                    ELSE chat_members.role
                END,
                avatar_rel_path = COALESCE(excluded.avatar_rel_path, chat_members.avatar_rel_path),
                last_seen_at = excluded.last_seen_at",
            params![
                chat_id,
                tg_id,
                clean_uname,
                full_name,
                resolved_role,
                avatar_rel_path,
                now,
                if role.is_some() { 1 } else { 0 }
            ],
        )?;
        Ok(())
    }

    pub fn remove_member(&self, chat_id: i64, tg_id: i64) -> Result<()> {
        let conn = self.lock_conn()?;
        conn.execute(
            "DELETE FROM chat_members WHERE chat_id = ?1 AND tg_id = ?2",
            params![chat_id, tg_id],
        )?;
        Ok(())
    }

    pub fn member_has_avatar(&self, chat_id: i64, tg_id: i64) -> Result<bool> {
        let conn = self.lock_conn()?;
        let path = conn
            .query_row(
                "SELECT avatar_rel_path FROM chat_members WHERE chat_id = ?1 AND tg_id = ?2",
                params![chat_id, tg_id],
                |r| r.get::<_, Option<String>>(0),
            )
            .optional()?
            .flatten();
        Ok(path.is_some_and(|p| !p.trim().is_empty()))
    }

    pub fn list_members(&self, chat_id: i64) -> Result<Vec<MemberRecord>> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            "SELECT chat_id, tg_id, username, full_name, role, avatar_rel_path, last_seen_at
             FROM chat_members
             WHERE chat_id = ?1
             ORDER BY
                CASE role WHEN 'creator' THEN 0 WHEN 'admin' THEN 1 ELSE 2 END,
                last_seen_at DESC",
        )?;
        let rows = stmt
            .query_map([chat_id], |r| {
                Ok(MemberRecord {
                    chat_id: r.get(0)?,
                    tg_id: r.get(1)?,
                    username: r.get(2)?,
                    full_name: r.get(3)?,
                    role: r.get(4)?,
                    avatar_rel_path: r.get(5)?,
                    last_seen_at: r.get(6)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub fn migrate_chat(&self, old_chat_id: i64, new_chat_id: i64) -> Result<()> {
        let conn = self.lock_conn()?;
        conn.execute(
            "UPDATE OR REPLACE chats SET chat_id = ?1 WHERE chat_id = ?2",
            params![new_chat_id, old_chat_id],
        )?;
        conn.execute(
            "UPDATE OR IGNORE chat_members SET chat_id = ?1 WHERE chat_id = ?2",
            params![new_chat_id, old_chat_id],
        )?;
        conn.execute(
            "DELETE FROM chat_members WHERE chat_id = ?1",
            params![old_chat_id],
        )?;
        Ok(())
    }
}

/// Telegram Bot API has no bulk getChatMembers for silent members: combine getChat,
/// getChatMemberCount, and getChatAdministrators here, plus passive upsert on incoming traffic.
pub async fn refresh_chat(
    client: &TelegramClient,
    hub_root: &Path,
    hub_store: &HubStateStore,
    project_slug: &str,
    chat_id: i64,
) -> Result<()> {
    let info = client.get_chat(chat_id).await?;
    let member_count = client.get_chat_member_count(chat_id).await.unwrap_or(0);
    let existing = hub_store.get_chat(chat_id)?;

    let mut avatar_rel = existing.as_ref().and_then(|c| c.avatar_rel_path.clone());
    let mut photo_uid = existing.as_ref().and_then(|c| c.photo_unique_id.clone());

    if let Some(photo) = &info.photo {
        let rel = format!("state/avatars/chat_{chat_id}.jpg");
        let full = hub_root.join(&rel);
        let changed = photo_uid.as_deref() != Some(&photo.small_file_unique_id) || !full.is_file();
        if changed {
            match client.download_file(&photo.small_file_id, &full).await {
                Ok(_) => {
                    avatar_rel = Some(rel);
                    photo_uid = Some(photo.small_file_unique_id.clone());
                }
                Err(err) => {
                    debug!("Не удалось скачать аватар чата {chat_id}: {err}");
                }
            }
        }
    }

    hub_store.upsert_chat(&ChatRecord {
        chat_id,
        project_slug: project_slug.to_string(),
        title: info.title.unwrap_or_else(|| format!("Чат {chat_id}")),
        kind: info.kind,
        member_count,
        avatar_rel_path: avatar_rel,
        photo_unique_id: photo_uid,
        updated_at: iso_now(),
    })?;

    match client.get_chat_administrators(chat_id).await {
        Ok(admins) => {
            for admin in admins {
                if admin.user.is_bot {
                    continue;
                }
                let role = match admin.status.as_str() {
                    "creator" => "creator",
                    "administrator" => "admin",
                    _ => "member",
                };
                let avatar =
                    ensure_user_avatar(client, hub_root, hub_store, chat_id, admin.user.id).await;
                let _ = hub_store.upsert_member(
                    chat_id,
                    admin.user.id,
                    admin.user.username.as_deref(),
                    &admin.user.display_name(),
                    Some(role),
                    avatar.as_deref(),
                );
            }
        }
        Err(err) => {
            warn!("Не удалось получить админов чата {chat_id}: {err}");
        }
    }

    Ok(())
}

/// Passive member upsert on any group message (text/media are NOT stored here).
pub async fn record_passive_member(
    client: Option<&TelegramClient>,
    hub_root: &Path,
    hub_store: &HubStateStore,
    chat_id: i64,
    user: &User,
    role: Option<&str>,
) {
    if user.is_bot {
        return;
    }
    let avatar = match client {
        Some(c) => ensure_user_avatar(c, hub_root, hub_store, chat_id, user.id).await,
        None => None,
    };
    if let Err(err) = hub_store.upsert_member(
        chat_id,
        user.id,
        user.username.as_deref(),
        &user.display_name(),
        role,
        avatar.as_deref(),
    ) {
        debug!("Не удалось обновить участника {}: {err}", user.id);
    }
}

async fn ensure_user_avatar(
    client: &TelegramClient,
    hub_root: &Path,
    hub_store: &HubStateStore,
    chat_id: i64,
    user_id: i64,
) -> Option<String> {
    let rel = format!("state/avatars/user_{user_id}.jpg");
    let full = hub_root.join(&rel);
    if full.is_file() {
        return Some(rel);
    }
    if hub_store
        .member_has_avatar(chat_id, user_id)
        .unwrap_or(false)
        && full.is_file()
    {
        return Some(rel);
    }
    let photos = client.get_user_profile_photos(user_id, 1).await.ok()?;
    let sizes = photos.photos.first()?;
    let small = sizes.first()?;
    if client.download_file(&small.file_id, &full).await.is_ok() {
        Some(rel)
    } else {
        None
    }
}

/// Load a cached local JPEG thumbnail safely as a base64 data URI for the Tray UI.
pub fn load_avatar_data_uri(hub_root: &Path, rel_path: Option<&str>) -> Option<String> {
    let rel = rel_path?;
    if rel.trim().is_empty() || rel.contains("..") {
        return None;
    }
    let full = hub_root.join(rel);
    let bytes = fs::read(full).ok()?;
    if bytes.is_empty() || bytes.len() > 512 * 1024 {
        return None;
    }
    let encoded = base64::engine::general_purpose::STANDARD.encode(bytes);
    Some(format!("data:image/jpeg;base64,{encoded}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hub_state_tracks_offset_quota_and_roster() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = HubStateStore::open(&dir.path().join("hub.db")).expect("open hub.db");
        assert_eq!(store.update_offset().expect("off"), None);
        store.set_update_offset(777).expect("set off");
        assert_eq!(store.update_offset().expect("off2"), Some(777));

        assert_eq!(store.daily_triage_count().expect("cnt0"), 0);
        assert_eq!(store.increment_daily_triage().expect("inc1"), 1);
        assert_eq!(store.daily_triage_count().expect("cnt1"), 1);

        store
            .upsert_member(-100, 10, Some("alice"), "Алиса", Some("creator"), None)
            .expect("creator");
        store
            .upsert_member(-100, 20, Some("bob"), "Боб", None, None)
            .expect("member");
        let members = store.list_members(-100).expect("list");
        assert_eq!(members.len(), 2);
        assert_eq!(members[0].role, "creator");
        assert_eq!(members[1].username.as_deref(), Some("bob"));

        assert_eq!(store.effective_owner_tg_id(None).expect("owner0"), None);
        let code1 = store.get_or_create_claim_code().expect("code1");
        let code2 = store.get_or_create_claim_code().expect("code2");
        assert_eq!(code1.len(), 4);
        assert_eq!(code1, code2);
        store.set_owner_tg_id(424242).expect("claim");
        assert_eq!(
            store.effective_owner_tg_id(None).expect("owner1"),
            Some(424242)
        );
        assert_eq!(
            store.effective_owner_tg_id(Some(999)).expect("env wins"),
            Some(999)
        );
    }
}
