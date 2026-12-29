use crate::store::{iso_now, FeedbackStore, TicketRow};
use anyhow::Result;
use rusqlite::{params, OptionalExtension};
use std::fs;
use std::path::Path;

impl FeedbackStore {
    /// Move a ticket into soft-delete trash (`status = 'trashed'`), preserving its previous status.
    pub fn trash_ticket(&self, ticket_id: &str) -> Result<Option<TicketRow>> {
        let Some(existing) = self.get_ticket(ticket_id)? else {
            return Ok(None);
        };
        if existing.status == "trashed" {
            return Ok(Some(existing));
        }
        {
            let conn = self.lock_conn()?;
            conn.execute(
                "UPDATE tickets
                 SET prev_status = ?1, status = 'trashed', triage_inflight = 0, updated_at = ?2
                 WHERE id = ?3",
                params![existing.status, iso_now(), ticket_id],
            )?;
            Self::sync_ticket_fts_conn(&conn, ticket_id)?;
        }
        self.get_ticket(ticket_id)
    }

    /// Restore a trashed ticket back to its previous open status.
    pub fn restore_ticket(&self, ticket_id: &str) -> Result<Option<TicketRow>> {
        let Some(existing) = self.get_ticket(ticket_id)? else {
            return Ok(None);
        };
        if existing.status != "trashed" {
            return Ok(Some(existing));
        }
        let prev: Option<String> = {
            let conn = self.lock_conn()?;
            conn.query_row(
                "SELECT prev_status FROM tickets WHERE id = ?1",
                [ticket_id],
                |r| r.get::<_, Option<String>>(0),
            )
            .optional()?
            .flatten()
        };
        let target_status = match prev.as_deref() {
            Some(s) if !s.is_empty() && s != "trashed" => s,
            _ if existing.ai_title.is_some() => "ready",
            _ => "pending_triage",
        };
        {
            let conn = self.lock_conn()?;
            conn.execute(
                "UPDATE tickets
                 SET status = ?1, prev_status = NULL, updated_at = ?2
                 WHERE id = ?3",
                params![target_status, iso_now(), ticket_id],
            )?;
            Self::sync_ticket_fts_conn(&conn, ticket_id)?;
        }
        self.get_ticket(ticket_id)
    }

    /// Permanently delete a single ticket from SQLite and remove its local media and packet files.
    pub fn purge_ticket(&self, ticket_id: &str, feedback_dir: &Path) -> Result<bool> {
        let deleted = {
            let conn = self.lock_conn()?;
            conn.execute("DELETE FROM attachments WHERE ticket_id = ?1", [ticket_id])?;
            conn.execute(
                "DELETE FROM ticket_messages WHERE ticket_id = ?1",
                [ticket_id],
            )?;
            conn.execute("DELETE FROM tickets_fts WHERE ticket_id = ?1", [ticket_id])?;
            conn.execute("DELETE FROM tickets WHERE id = ?1", [ticket_id])?
        };
        if deleted > 0 {
            remove_ticket_files(feedback_dir, ticket_id);
            Ok(true)
        } else {
            Ok(false)
        }
    }

    /// Permanently delete every ticket currently in trash for this project.
    pub fn empty_trash(&self, feedback_dir: &Path) -> Result<usize> {
        let trashed = self.list_tickets(Some(&["trashed"]), None)?;
        let mut removed = 0usize;
        for t in trashed {
            if self.purge_ticket(&t.id, feedback_dir)? {
                removed += 1;
            }
        }
        Ok(removed)
    }
}

fn remove_ticket_files(feedback_dir: &Path, ticket_id: &str) {
    // Guard against path traversal if an unusual ID ever appeared in DB.
    if ticket_id.is_empty()
        || ticket_id.contains("..")
        || ticket_id.contains('/')
        || ticket_id.contains('\\')
    {
        return;
    }
    let media_dir = feedback_dir.join("media").join(ticket_id);
    if media_dir.is_dir() {
        let _ = fs::remove_dir_all(&media_dir);
    }
    let packets_dir = feedback_dir.join("packets");
    let _ = fs::remove_file(packets_dir.join(format!("{ticket_id}.json")));
    let _ = fs::remove_file(packets_dir.join(format!("{ticket_id}.result.json")));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{write_queue_markdown, NewTicketInput, OPEN_STATUSES};

    #[test]
    fn trash_restore_and_empty_trash_lifecycle_cleans_db_and_files() {
        let dir = tempfile::tempdir().expect("tempdir");
        let fb_dir = dir.path().join("data").join("feedback");
        let store = FeedbackStore::open(&fb_dir.join("feedback.db")).expect("open");

        let ticket = store
            .create_ticket(NewTicketInput {
                prefix: "HM".into(),
                chat_id: -100,
                trigger_message_id: 10,
                author_label: "Даниил".into(),
                author_hash: "h1".into(),
                author_tg_id: Some(777),
                author_username: None,
                kind: "idea".into(),
                raw_text: "Секретная разработка".into(),
                parent_message: None,
            })
            .expect("create");
        let media_dir = fb_dir.join("media").join(&ticket.id);
        fs::create_dir_all(&media_dir).expect("mkdir");
        fs::write(media_dir.join("01.jpg"), b"fakeimg").expect("write media");
        let packets_dir = fb_dir.join("packets");
        fs::create_dir_all(&packets_dir).expect("mkdir packets");
        fs::write(packets_dir.join(format!("{}.json", ticket.id)), b"{}").expect("write pkt");

        let trashed = store
            .trash_ticket(&ticket.id)
            .expect("trash")
            .expect("row");
        assert_eq!(trashed.status, "trashed");
        assert!(store
            .list_tickets(Some(&OPEN_STATUSES), None)
            .expect("open")
            .is_empty());

        let qpath = fb_dir.join("QUEUE.md");
        write_queue_markdown(&store, "HomeMusic", &qpath).expect("queue");
        assert!(!fs::read_to_string(&qpath).expect("read").contains(&ticket.id));

        let restored = store
            .restore_ticket(&ticket.id)
            .expect("restore")
            .expect("row");
        assert_eq!(restored.status, "pending_triage");

        store.trash_ticket(&ticket.id).expect("trash again");
        assert!(store
            .find_related_tickets("HM-999", "Секретная разработка", 6, 5)
            .expect("fts while trashed")
            .is_empty());

        let purged = store.empty_trash(&fb_dir).expect("empty");
        assert_eq!(purged, 1);
        assert!(store.get_ticket(&ticket.id).expect("get").is_none());
        assert!(store
            .find_related_tickets("HM-999", "Секретная разработка", 6, 5)
            .expect("fts after purge")
            .is_empty());
        assert!(!media_dir.exists());
        assert!(!packets_dir.join(format!("{}.json", ticket.id)).exists());
    }
}
