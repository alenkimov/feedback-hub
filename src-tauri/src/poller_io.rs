use crate::config::{load_projects, ProjectConfig};
use crate::ring::{MediaRef, MAX_BOT_DOWNLOAD_BYTES};
use crate::store::{
    area_label_ru, kind_label_ru, write_queue_markdown, FeedbackStore, NewAttachment, TicketRow,
    TriageResult,
};
use crate::telegram::{escape_html, TelegramClient, TelegramError};
use std::fs;
use std::path::{Path, PathBuf};
use tracing::warn;

pub async fn download_media_list(
    client: &TelegramClient,
    store: &FeedbackStore,
    project: &ProjectConfig,
    ticket_id: &str,
    chat_id: i64,
    reply_to_message_id: i64,
    refs: &[MediaRef],
) {
    if refs.is_empty() {
        return;
    }
    let ticket_media_dir = project.media_dir().join(ticket_id);
    if let Err(err) = fs::create_dir_all(&ticket_media_dir) {
        warn!("Не удалось создать папку медиа для {ticket_id}: {err}");
        return;
    }
    let mut idx = store
        .list_attachments(ticket_id)
        .map(|v| v.len())
        .unwrap_or(0);

    for mref in refs {
        if store
            .has_attachment(ticket_id, &mref.file_unique_id)
            .unwrap_or(false)
        {
            continue;
        }
        idx += 1;
        if let Some(sz) = mref.file_size {
            if sz > MAX_BOT_DOWNLOAD_BYTES {
                handle_oversize(
                    client,
                    store,
                    &ticket_media_dir,
                    mref,
                    OversizeCtx {
                        ticket_id,
                        chat_id,
                        reply_to_message_id,
                        idx,
                        size_bytes: sz,
                    },
                )
                .await;
                continue;
            }
        }
        let filename = format!("{idx:02}{}", mref.ext);
        let dest = ticket_media_dir.join(&filename);
        match client.download_file(&mref.file_id, &dest).await {
            Ok(written) => {
                let rel_path = format!("media/{ticket_id}/{filename}");
                let _ = store.add_attachment(NewAttachment {
                    ticket_id,
                    kind: mref.kind,
                    rel_path: &rel_path,
                    mime_type: &mref.mime_type,
                    size_bytes: written as i64,
                    oversize_mb: None,
                    file_unique_id: &mref.file_unique_id,
                });
            }
            Err(TelegramError::FileTooBig) => {
                let _ = fs::remove_file(&dest);
                let fallback_size = mref
                    .file_size
                    .unwrap_or(MAX_BOT_DOWNLOAD_BYTES + 1024 * 1024);
                handle_oversize(
                    client,
                    store,
                    &ticket_media_dir,
                    mref,
                    OversizeCtx {
                        ticket_id,
                        chat_id,
                        reply_to_message_id,
                        idx,
                        size_bytes: fallback_size,
                    },
                )
                .await;
            }
            Err(err) => {
                warn!("Не удалось скачать медиа для {ticket_id}: {err}");
            }
        }
    }
}

struct OversizeCtx<'a> {
    ticket_id: &'a str,
    chat_id: i64,
    reply_to_message_id: i64,
    idx: usize,
    size_bytes: u64,
}

async fn handle_oversize(
    client: &TelegramClient,
    store: &FeedbackStore,
    ticket_media_dir: &Path,
    mref: &MediaRef,
    ctx: OversizeCtx<'_>,
) {
    let oversize_mb = ((ctx.size_bytes as f64) / (1024.0 * 1024.0) * 10.0).round() / 10.0;
    let mut rel_path = String::new();
    let mut saved_size = ctx.size_bytes as i64;

    if let Some(thumb_id) = &mref.thumb_file_id {
        let preview_name = format!("{:02}_preview.jpg", ctx.idx);
        let preview_dest = ticket_media_dir.join(&preview_name);
        if let Ok(written) = client.download_file(thumb_id, &preview_dest).await {
            rel_path = format!("media/{}/{preview_name}", ctx.ticket_id);
            saved_size = written as i64;
        }
    }

    let mime = if rel_path.is_empty() {
        mref.mime_type.as_str()
    } else {
        "image/jpeg"
    };
    let _ = store.add_attachment(NewAttachment {
        ticket_id: ctx.ticket_id,
        kind: mref.kind,
        rel_path: &rel_path,
        mime_type: mime,
        size_bytes: saved_size,
        oversize_mb: Some(oversize_mb),
        file_unique_id: &mref.file_unique_id,
    });

    let msg_text = format!(
        "Записал #{}, но видео весит {oversize_mb:.1} МБ (лимит ботов Telegram — 20 МБ). Сохранил превью-кадр; если важно движение — ответь реплаем на это сообщение коротким роликом со сжатием, я прикреплю его к #{}.",
        ctx.ticket_id, ctx.ticket_id
    );
    if let Ok(sent) = client
        .send_message(ctx.chat_id, &msg_text, None, Some(ctx.reply_to_message_id))
        .await
    {
        let _ = store.record_message(
            ctx.chat_id,
            sent.message_id,
            ctx.ticket_id,
            "bot",
            &msg_text,
        );
    }
}

fn ingest_single_result_file(store: &FeedbackStore, result_path: &Path) -> Option<TicketRow> {
    let stem_id = result_path
        .file_name()
        .and_then(|n| n.to_str())
        .and_then(|n| n.strip_suffix(".result.json"))
        .unwrap_or("")
        .to_string();

    let parsed: Result<TriageResult, anyhow::Error> = fs::read_to_string(result_path)
        .map_err(anyhow::Error::from)
        .and_then(|raw| {
            let res: TriageResult = serde_json::from_str(&raw)?;
            res.validate()?;
            if res.ticket_id != stem_id {
                anyhow::bail!(
                    "несовпадение ticket_id: ожидали '{}', получили '{}'",
                    stem_id,
                    res.ticket_id
                );
            }
            Ok(res)
        });

    let result = match parsed {
        Ok(r) => r,
        Err(err) => {
            warn!("Некорректный result-файл для {stem_id}: {err}");
            let _ = store.reset_triage_inflight(Some(&stem_id));
            let _ = fs::remove_file(result_path);
            return None;
        }
    };

    let updated = match store.apply_triage_result(&result) {
        Ok(u) => u,
        Err(err) => {
            warn!(
                "Не удалось применить triage result {}: {err}",
                result.ticket_id
            );
            return None;
        }
    };
    let _ = fs::remove_file(result_path);
    updated
}

/// Watch `<project>/data/feedback/packets/*.result.json` across all projects and reply to Telegram.
pub async fn ingest_all_result_files(client: &TelegramClient, hub_root: &Path) -> usize {
    let Ok(projects) = load_projects(hub_root) else {
        return 0;
    };
    let mut total = 0;
    for proj in projects.projects.values() {
        let packets_dir = proj.packets_dir();
        let Ok(entries) = fs::read_dir(&packets_dir) else {
            continue;
        };
        let mut files: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.ends_with(".result.json"))
            })
            .collect();
        files.sort();

        if files.is_empty() {
            continue;
        }
        let Ok(store) = FeedbackStore::open(&proj.db_path()) else {
            continue;
        };

        for result_path in files {
            let Some(ticket) = ingest_single_result_file(&store, &result_path) else {
                continue;
            };
            total += 1;
            let _ = write_queue_markdown(&store, &proj.name, &proj.queue_md_path());

            let area_label = area_label_ru(ticket.ai_area.as_deref().unwrap_or("other"));
            let mut lines = vec![
                format!(
                    "<b>#{} · {} ({})</b>",
                    escape_html(&ticket.id),
                    escape_html(kind_label_ru(&ticket.kind)),
                    escape_html(area_label)
                ),
                format!(
                    "Понял так: {}",
                    escape_html(ticket.ai_summary_ru.as_deref().unwrap_or(""))
                ),
            ];
            if let Some(dup) = &ticket.ai_duplicate_of {
                if !dup.trim().is_empty() {
                    lines.push(format!("<i>Похоже на: {}</i>", escape_html(dup)));
                }
            }
            lines.push("<i>Если понял не так — ответь реплаем, поправлю.</i>".to_string());

            let html_text = lines.join("\n");
            if let Ok(sent) = client
                .send_message(
                    ticket.chat_id,
                    &html_text,
                    Some("HTML"),
                    Some(ticket.trigger_message_id),
                )
                .await
            {
                let _ = store.record_message(
                    ticket.chat_id,
                    sent.message_id,
                    &ticket.id,
                    "bot",
                    &html_text,
                );
            }
        }
    }
    total
}

#[cfg(test)]
mod tests {
    use super::ingest_single_result_file;
    use crate::store::{FeedbackStore, NewTicketInput};
    use std::fs;

    #[test]
    fn ingest_rejects_mismatched_ticket_id_and_resets_stem_inflight() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = FeedbackStore::open(&dir.path().join("feedback.db")).expect("open");
        let t1 = store
            .create_ticket(NewTicketInput {
                prefix: "HM".into(),
                chat_id: -1001,
                trigger_message_id: 1,
                author_label: "Олег".into(),
                author_hash: "h1".into(),
                author_tg_id: Some(1),
                author_username: None,
                kind: "bug".into(),
                raw_text: "Первый тикет".into(),
                parent_message: None,
            })
            .expect("t1");
        let t2 = store
            .create_ticket(NewTicketInput {
                prefix: "HM".into(),
                chat_id: -1001,
                trigger_message_id: 2,
                author_label: "Иван".into(),
                author_hash: "h2".into(),
                author_tg_id: Some(2),
                author_username: None,
                kind: "idea".into(),
                raw_text: "Второй тикет".into(),
                parent_message: None,
            })
            .expect("t2");
        store.mark_triage_started(&t1.id).expect("inflight");

        let result_path = dir.path().join(format!("{}.result.json", t1.id));
        fs::write(
            &result_path,
            format!(
                r#"{{"ticket_id":"{}","kind":"bug","title":"Подмена","summary_ru":"Не должно примениться","area":"ui"}}"#,
                t2.id
            ),
        )
        .expect("write");

        let ingested = ingest_single_result_file(&store, &result_path);
        assert!(ingested.is_none());
        assert!(!result_path.exists());
        let row1 = store.get_ticket(&t1.id).expect("get1").expect("row1");
        assert_eq!(row1.triage_inflight, 0);
        let row2 = store.get_ticket(&t2.id).expect("get2").expect("row2");
        assert_eq!(row2.status, "pending_triage");
        assert!(row2.ai_title.is_none());
    }
}
