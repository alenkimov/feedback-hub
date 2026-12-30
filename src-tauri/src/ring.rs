use crate::telegram::{Message, PhotoSize};
use regex::Regex;
use std::collections::HashMap;
use std::path::Path;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

pub const MAX_BOT_DOWNLOAD_BYTES: u64 = 20 * 1024 * 1024;
pub const RING_MAX_ENTRIES: usize = 64;
pub const ALBUM_TTL_S: u64 = 120;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TicketKind {
    Bug,
    Idea,
    Ux,
}

impl TicketKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Bug => "bug",
            Self::Idea => "idea",
            Self::Ux => "ux",
        }
    }
}

#[derive(Debug, Clone)]
pub struct MediaRef {
    pub kind: &'static str,
    pub file_id: String,
    pub file_unique_id: String,
    pub file_size: Option<u64>,
    pub mime_type: String,
    pub ext: String,
    pub thumb_file_id: Option<String>,
}

#[derive(Debug, Clone)]
struct EphemeralMediaStub {
    chat_id: i64,
    message_id: i64,
    media_group_id: Option<String>,
    media_refs: Vec<MediaRef>,
    expires_at: Instant,
}

/// RAM-only 90s ring buffer (<= 64 entries) so untriggered group chat media never touches SQLite or disk.
#[derive(Debug)]
pub struct MediaRing {
    ttl: Duration,
    entries: Vec<EphemeralMediaStub>,
    active_albums: HashMap<(i64, String), (String, Instant)>,
}

impl MediaRing {
    pub fn new(ttl_s: u64) -> Self {
        Self {
            ttl: Duration::from_secs(ttl_s),
            entries: Vec::new(),
            active_albums: HashMap::new(),
        }
    }

    fn prune(&mut self, now: Instant) {
        self.entries.retain(|e| now <= e.expires_at);
        if self.entries.len() > RING_MAX_ENTRIES {
            let excess = self.entries.len() - RING_MAX_ENTRIES;
            self.entries.drain(0..excess);
        }
        self.active_albums.retain(|_, (_, exp)| now <= *exp);
    }

    pub fn push_stub(
        &mut self,
        chat_id: i64,
        message_id: i64,
        media_group_id: Option<String>,
        refs: Vec<MediaRef>,
    ) {
        if refs.is_empty() {
            return;
        }
        let now = Instant::now();
        self.prune(now);
        self.entries.push(EphemeralMediaStub {
            chat_id,
            message_id,
            media_group_id,
            media_refs: refs,
            expires_at: now + self.ttl,
        });
        if self.entries.len() > RING_MAX_ENTRIES {
            let excess = self.entries.len() - RING_MAX_ENTRIES;
            self.entries.drain(0..excess);
        }
    }

    pub fn register_album(&mut self, chat_id: i64, media_group_id: String, ticket_id: String) {
        let now = Instant::now();
        self.prune(now);
        self.active_albums.insert(
            (chat_id, media_group_id),
            (ticket_id, now + Duration::from_secs(ALBUM_TTL_S)),
        );
    }

    pub fn get_active_album(&mut self, chat_id: i64, media_group_id: &str) -> Option<String> {
        let now = Instant::now();
        self.prune(now);
        let key = (chat_id, media_group_id.to_string());
        if let Some((ticket_id, exp)) = self.active_albums.get_mut(&key) {
            *exp = now + Duration::from_secs(ALBUM_TTL_S);
            return Some(ticket_id.clone());
        }
        None
    }

    pub fn pop_album_siblings(&mut self, chat_id: i64, media_group_id: &str) -> Vec<MediaRef> {
        let now = Instant::now();
        self.prune(now);
        let mut matched: Vec<EphemeralMediaStub> = Vec::new();
        let mut kept: Vec<EphemeralMediaStub> = Vec::new();
        for stub in self.entries.drain(..) {
            if stub.chat_id == chat_id && stub.media_group_id.as_deref() == Some(media_group_id) {
                matched.push(stub);
            } else {
                kept.push(stub);
            }
        }
        self.entries = kept;
        matched.sort_by_key(|s| s.message_id);
        matched.into_iter().flat_map(|s| s.media_refs).collect()
    }

    pub fn migrate_chat(&mut self, old_chat_id: i64, new_chat_id: i64) {
        let moved: HashMap<(i64, String), (String, Instant)> = self
            .active_albums
            .drain()
            .map(|((cid, gid), val)| {
                let next_cid = if cid == old_chat_id { new_chat_id } else { cid };
                ((next_cid, gid), val)
            })
            .collect();
        self.active_albums = moved;
        for entry in &mut self.entries {
            if entry.chat_id == old_chat_id {
                entry.chat_id = new_chat_id;
            }
        }
    }
}

fn thumb_id(thumb: Option<&PhotoSize>) -> Option<String> {
    thumb.map(|p| p.file_id.clone())
}

fn ext_from_name(file_name: Option<&str>, default_ext: &str) -> String {
    file_name
        .and_then(|name| Path::new(name).extension())
        .and_then(|ext| ext.to_str())
        .filter(|ext| !ext.is_empty() && ext.len() <= 8)
        .map(|ext| format!(".{}", ext.to_lowercase()))
        .unwrap_or_else(|| default_ext.to_string())
}

pub fn extract_media_refs(msg: &Message) -> Vec<MediaRef> {
    let mut refs = Vec::new();
    if let Some(photos) = &msg.photo {
        if let Some(best) = photos.last() {
            refs.push(MediaRef {
                kind: "photo",
                file_id: best.file_id.clone(),
                file_unique_id: best.file_unique_id.clone(),
                file_size: best.file_size,
                mime_type: "image/jpeg".to_string(),
                ext: ".jpg".to_string(),
                thumb_file_id: None,
            });
        }
    }
    if let Some(v) = &msg.video {
        refs.push(MediaRef {
            kind: "video",
            file_id: v.file_id.clone(),
            file_unique_id: v.file_unique_id.clone(),
            file_size: v.file_size,
            mime_type: v
                .mime_type
                .clone()
                .unwrap_or_else(|| "video/mp4".to_string()),
            ext: ext_from_name(v.file_name.as_deref(), ".mp4"),
            thumb_file_id: thumb_id(v.thumbnail.as_ref()),
        });
    }
    if let Some(a) = &msg.animation {
        refs.push(MediaRef {
            kind: "video",
            file_id: a.file_id.clone(),
            file_unique_id: a.file_unique_id.clone(),
            file_size: a.file_size,
            mime_type: a
                .mime_type
                .clone()
                .unwrap_or_else(|| "video/mp4".to_string()),
            ext: ext_from_name(a.file_name.as_deref(), ".mp4"),
            thumb_file_id: thumb_id(a.thumbnail.as_ref()),
        });
    }
    if let Some(doc) = &msg.document {
        if let Some(mime) = &doc.mime_type {
            if mime.starts_with("image/") || mime.starts_with("video/") {
                let kind = if mime.starts_with("image/") {
                    "photo"
                } else {
                    "video"
                };
                let default_ext = if kind == "photo" { ".jpg" } else { ".mp4" };
                refs.push(MediaRef {
                    kind,
                    file_id: doc.file_id.clone(),
                    file_unique_id: doc.file_unique_id.clone(),
                    file_size: doc.file_size,
                    mime_type: mime.clone(),
                    ext: ext_from_name(doc.file_name.as_deref(), default_ext),
                    thumb_file_id: thumb_id(doc.thumbnail.as_ref()),
                });
            }
        }
    }
    refs
}

fn token_kind(token: &str) -> Option<TicketKind> {
    match token.to_lowercase().as_str() {
        "bug" | "баг" | "ошибка" => Some(TicketKind::Bug),
        "idea" | "feature" | "идея" | "фича" => Some(TicketKind::Idea),
        "ux" | "ui" | "дизайн" => Some(TicketKind::Ux),
        _ => None,
    }
}

/// Parse leading `/cmd[@bot] rest` commands (used for `/whoami`, `/bind`, `/list`, `/help`).
pub fn match_leading_command(text: &str, bot_username: &str) -> Option<(String, String)> {
    static LEAD_CMD_RX: OnceLock<Regex> = OnceLock::new();
    let rx = LEAD_CMD_RX.get_or_init(|| {
        Regex::new(r"^/([A-Za-zА-Яа-яЁё0-9_]+)(?:@([A-Za-z0-9_]+))?(?:\s+([\s\S]*))?$")
            .unwrap_or_else(|_| unreachable!())
    });
    let caps = rx.captures(text.trim())?;
    let cmd = caps.get(1)?.as_str().to_lowercase();
    if let Some(target) = caps.get(2) {
        if bot_username.is_empty() || !target.as_str().eq_ignore_ascii_case(bot_username) {
            return None;
        }
    }
    let rest = caps
        .get(3)
        .map(|m| m.as_str().trim().to_string())
        .unwrap_or_default();
    Some((cmd, rest))
}

fn is_left_boundary(text: &str, start: usize) -> bool {
    if start == 0 {
        return true;
    }
    text[..start]
        .chars()
        .next_back()
        .is_some_and(char::is_whitespace)
}

fn is_right_boundary(text: &str, end: usize) -> bool {
    if end >= text.len() {
        return true;
    }
    text[end..]
        .chars()
        .next()
        .is_some_and(|c| c.is_whitespace() || matches!(c, '.' | ',' | '!' | '?' | ';' | ':' | ')'))
}

/// Detect explicit report triggers anywhere on whitespace boundaries (never inside URLs, no `/bag`).
pub fn detect_report_trigger(text: &str, bot_username: &str) -> Option<(TicketKind, String)> {
    static CMD_RX: OnceLock<Regex> = OnceLock::new();
    static TAG_RX: OnceLock<Regex> = OnceLock::new();
    static SPACES_RX: OnceLock<Regex> = OnceLock::new();

    let cmd_rx = CMD_RX.get_or_init(|| {
        Regex::new(r"/([A-Za-zА-Яа-яЁё0-9_]+)(?:@([A-Za-z0-9_]+))?")
            .unwrap_or_else(|_| unreachable!())
    });
    let tag_rx = TAG_RX
        .get_or_init(|| Regex::new(r"#([A-Za-zА-Яа-яЁё0-9_]+)").unwrap_or_else(|_| unreachable!()));
    let spaces_rx =
        SPACES_RX.get_or_init(|| Regex::new(r" {2,}").unwrap_or_else(|_| unreachable!()));

    for caps in cmd_rx.captures_iter(text) {
        let whole = caps.get(0)?;
        if !is_left_boundary(text, whole.start()) || !is_right_boundary(text, whole.end()) {
            continue;
        }
        if let Some(target) = caps.get(2) {
            if bot_username.is_empty() || !target.as_str().eq_ignore_ascii_case(bot_username) {
                continue;
            }
        }
        let cmd = caps.get(1)?.as_str();
        if let Some(kind) = token_kind(cmd) {
            let mut combined = String::with_capacity(text.len());
            combined.push_str(&text[..whole.start()]);
            combined.push(' ');
            combined.push_str(&text[whole.end()..]);
            let cleaned = spaces_rx.replace_all(combined.trim(), " ").into_owned();
            return Some((kind, cleaned));
        }
    }

    for caps in tag_rx.captures_iter(text) {
        let whole = caps.get(0)?;
        if !is_left_boundary(text, whole.start()) || !is_right_boundary(text, whole.end()) {
            continue;
        }
        let tag = caps.get(1)?.as_str();
        if let Some(kind) = token_kind(tag) {
            return Some((kind, text.trim().to_string()));
        }
    }

    if !bot_username.is_empty() {
        let needle = format!("@{}", bot_username.to_lowercase());
        let lower = text.to_lowercase();
        let mut search_from = 0;
        while let Some(rel) = lower[search_from..].find(&needle) {
            let start = search_from + rel;
            let end = start + needle.len();
            let left_ok = start == 0
                || lower[..start]
                    .chars()
                    .next_back()
                    .is_some_and(|c| !c.is_alphanumeric() && c != '_');
            let right_ok = end >= lower.len()
                || lower[end..]
                    .chars()
                    .next()
                    .is_some_and(|c| !c.is_alphanumeric() && c != '_');
            if left_ok && right_ok {
                return Some((TicketKind::Bug, text.trim().to_string()));
            }
            search_from = end;
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trigger_grammar_respects_boundaries_and_rejects_urls_and_bag() {
        assert_eq!(
            detect_report_trigger("/bug Кнопка не жмётся", "mybot"),
            Some((TicketKind::Bug, "Кнопка не жмётся".to_string()))
        );
        assert_eq!(
            detect_report_trigger("Плеер виснет #баг", "mybot"),
            Some((TicketKind::Bug, "Плеер виснет #баг".to_string()))
        );
        assert_eq!(
            detect_report_trigger("Добавь кроссфейд /идея!", "mybot"),
            Some((TicketKind::Idea, "Добавь кроссфейд !".to_string()))
        );
        assert_eq!(
            detect_report_trigger("Шрифт мелкий #дизайн", "mybot"),
            Some((TicketKind::Ux, "Шрифт мелкий #дизайн".to_string()))
        );
        assert_eq!(
            detect_report_trigger("Глянь @mybot плеер", "mybot"),
            Some((TicketKind::Bug, "Глянь @mybot плеер".to_string()))
        );
        assert_eq!(
            detect_report_trigger("Смотри https://example.com/bug/123", "mybot"),
            None
        );
        assert_eq!(detect_report_trigger("/bag опечатка", "mybot"), None);
    }

    #[test]
    fn ring_caps_entries_and_pops_album_siblings() {
        let mut ring = MediaRing::new(90);
        ring.push_stub(
            -100,
            10,
            Some("grp1".into()),
            vec![MediaRef {
                kind: "photo",
                file_id: "f1".into(),
                file_unique_id: "u1".into(),
                file_size: Some(100),
                mime_type: "image/jpeg".into(),
                ext: ".jpg".into(),
                thumb_file_id: None,
            }],
        );
        let popped = ring.pop_album_siblings(-100, "grp1");
        assert_eq!(popped.len(), 1);
        assert_eq!(popped[0].file_unique_id, "u1");
        assert!(ring.pop_album_siblings(-100, "grp1").is_empty());
    }
}
