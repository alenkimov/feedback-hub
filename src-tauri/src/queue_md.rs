use crate::store::{
    area_label_ru, iso_now, kind_label_ru, status_label_ru, truncate_chars, FeedbackStore,
    TicketRow, OPEN_STATUSES,
};
use anyhow::Result;
use std::fs;
use std::path::Path;

pub fn write_queue_markdown(
    store: &FeedbackStore,
    project_name: &str,
    queue_path: &Path,
) -> Result<()> {
    let tickets = store.list_tickets(Some(&OPEN_STATUSES), None)?;
    let mut lines = vec![
        format!("# Очередь обратной связи (`{project_name}`)"),
        String::new(),
        format!(
            "Обновлено: `{}` · Открытых тикетов: {}",
            iso_now(),
            tickets.len()
        ),
        String::new(),
    ];

    if tickets.is_empty() {
        lines.push("Открытых репортов и идей сейчас нет.".to_string());
    }

    for status in OPEN_STATUSES {
        let group: Vec<&TicketRow> = tickets.iter().filter(|t| t.status == status).collect();
        if group.is_empty() {
            continue;
        }
        let label = status_label_ru(status);
        let mut chars = label.chars();
        let heading = match chars.next() {
            Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
            None => label.to_string(),
        };
        lines.push(format!("## {heading} ({})", group.len()));
        lines.push(String::new());

        for t in group {
            let area = area_label_ru(t.ai_area.as_deref().unwrap_or("other"));
            let kind = kind_label_ru(&t.kind);
            lines.push(format!(
                "- **{}** · {} · {} · Автор: {} · {}",
                t.id,
                kind,
                area,
                t.display_author(),
                t.display_title()
            ));
            if let Some(summary) = &t.ai_summary_ru {
                if !summary.trim().is_empty() {
                    lines.push(format!("  - *Сводка:* {}", summary.trim()));
                }
            }
            if let Some(media_notes) = &t.ai_media_notes_ru {
                if !media_notes.trim().is_empty() {
                    lines.push(format!("  - *Медиа-заметки:* {}", media_notes.trim()));
                }
            }
            if let Some(dup) = &t.ai_duplicate_of {
                if !dup.trim().is_empty() {
                    lines.push(format!("  - *Возможный дубль:* {}", dup.trim()));
                }
            }
            let flat_raw: String = t.raw_text.split_whitespace().collect::<Vec<_>>().join(" ");
            let excerpt = if flat_raw.is_empty() {
                "—".to_string()
            } else {
                truncate_chars(&flat_raw, 1500)
            };
            lines.push(format!("  - *Текст:* {excerpt}"));

            let atts = store.list_attachments(&t.id)?;
            if !atts.is_empty() {
                let items: Vec<String> = atts
                    .iter()
                    .map(|a| {
                        if !a.rel_path.is_empty() {
                            format!("`{}`", a.rel_path)
                        } else {
                            format!("oversize:{:.1}МБ", a.oversize_mb.unwrap_or(20.0))
                        }
                    })
                    .collect();
                lines.push(format!("  - *Файлы:* {}", items.join(", ")));
            }
        }
        lines.push(String::new());
    }

    if let Some(parent) = queue_path.parent() {
        fs::create_dir_all(parent)?;
    }
    let body = format!("{}\n", lines.join("\n").trim_end());
    fs::write(queue_path, body)?;
    Ok(())
}
