use crate::bridge::{run_bridge_loop, run_triage_tick};
use crate::config::{
    default_areas, ensure_gitignore_has_feedback, install_global_skill, load_hub_config,
    load_projects, resolve_hub_root, save_projects, sync_sidecar_json, validate_prefix,
    validate_slug, ProjectConfig, ProjectsFile,
};
use crate::store::{write_queue_markdown, FeedbackStore, TicketRow, OPEN_STATUSES};
use crate::telegram::TelegramClient;
use crate::updater::{build_health_info, current_version_info};
use anyhow::{bail, Context, Result};
use clap::{Parser, Subcommand, ValueEnum};
use serde_json::json;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::Semaphore;

#[derive(Debug, Parser)]
#[command(
    name = "feedback-hub",
    version,
    about = "Мультипроектный Telegram-роутер обратной связи и системный трей Windows"
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Option<Commands>,
}

#[derive(Debug, Subcommand)]
pub enum Commands {
    /// Запустить окно системного трея Windows и круглосуточный опрос Telegram
    Tray,
    /// Запустить headless-мост Antigravity Sidecar для триажа тикетов на Helium
    Bridge,
    /// Показать очередь открытых тикетов проекта (автоопределение по текущей папке)
    Queue {
        #[arg(long)]
        project: Option<String>,
        #[arg(long)]
        cwd: Option<PathBuf>,
        #[arg(long, default_value = "all")]
        status: QueueStatusFilter,
        #[arg(long)]
        json: bool,
    },
    /// Обновить статус тикета и при необходимости ответить автору в Telegram
    Act {
        ticket_id: String,
        action: TicketAction,
        #[arg(long)]
        project: Option<String>,
        #[arg(long)]
        note: Option<String>,
        #[arg(long)]
        version: Option<String>,
        #[arg(long)]
        reply: bool,
    },
    /// Зарегистрировать проект в projects.yaml, проверить .gitignore и синхронизировать sidecar.json
    AddProject {
        slug: String,
        #[arg(long)]
        name: String,
        #[arg(long)]
        prefix: String,
        #[arg(long)]
        path: PathBuf,
        #[arg(long, default_value = "docs/BACKLOG.md")]
        backlog: String,
        #[arg(long)]
        context: Option<String>,
        #[arg(long)]
        areas: Option<String>,
        #[arg(long)]
        chat_id: Option<i64>,
        /// Импортировать locked_chat_id из существующей feedback.db проекта (для переезда HomeMusic)
        #[arg(long)]
        import_locked_chat: bool,
    },
    /// Принудительно запустить Helium-триаж прямо сейчас без ожидания debounce
    TriageNow {
        #[arg(long)]
        project: Option<String>,
        ticket_id: Option<String>,
    },
    /// Установить глобальный навык feedback-inbox и синхронизировать sidecar.json
    InstallSkill,
    /// Показать единую информацию о версии (VER-05)
    Version {
        #[arg(long)]
        json: bool,
    },
    /// Проверить здоровье локального сервиса и баз данных (API-01)
    Health {
        #[arg(long)]
        json: bool,
    },
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum QueueStatusFilter {
    All,
    Ready,
    PendingTriage,
    NeedsInfo,
    InProgress,
}

impl QueueStatusFilter {
    fn as_statuses(self) -> Vec<&'static str> {
        match self {
            Self::All => OPEN_STATUSES.to_vec(),
            Self::Ready => vec!["ready"],
            Self::PendingTriage => vec!["pending_triage"],
            Self::NeedsInfo => vec!["needs_info"],
            Self::InProgress => vec!["in_progress"],
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum TicketAction {
    InProgress,
    Ask,
    Done,
    Reject,
}

pub fn run_cli_command(cmd: Commands) -> Result<()> {
    let hub_root = resolve_hub_root();
    match cmd {
        Commands::Tray => Ok(()),
        Commands::Bridge => {
            let rt = tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()?;
            rt.block_on(run_bridge_loop(hub_root))
        }
        Commands::Queue {
            project,
            cwd,
            status,
            json: as_json,
        } => cmd_queue(&hub_root, project.as_deref(), cwd.as_deref(), status, as_json),
        Commands::Act {
            ticket_id,
            action,
            project,
            note,
            version,
            reply,
        } => {
            let rt = tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()?;
            rt.block_on(cmd_act(
                &hub_root,
                &ticket_id,
                action,
                project.as_deref(),
                note.as_deref(),
                version.as_deref(),
                reply,
            ))
        }
        Commands::AddProject {
            slug,
            name,
            prefix,
            path,
            backlog,
            context,
            areas,
            chat_id,
            import_locked_chat,
        } => cmd_add_project(
            &hub_root,
            &slug,
            &name,
            &prefix,
            &path,
            &backlog,
            context.as_deref(),
            areas.as_deref(),
            chat_id,
            import_locked_chat,
        ),
        Commands::TriageNow { project, ticket_id } => {
            let rt = tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()?;
            let cfg = load_hub_config(&hub_root);
            let mut inflight = HashMap::new();
            let count = rt.block_on(run_triage_tick(
                &cfg,
                project.as_deref(),
                ticket_id.as_deref(),
                true,
                Arc::new(Semaphore::new(1)),
                &mut inflight,
            ))?;
            println!("Запущено разборов Helium: {count}");
            Ok(())
        }
        Commands::InstallSkill => {
            let (skill_dst, sidecar_path) = install_global_skill(&hub_root)?;
            println!("Установлен навык: {}", skill_dst.display());
            println!("Синхронизирован sidecar: {}", sidecar_path.display());
            Ok(())
        }
        Commands::Version { json: as_json } => {
            let info = current_version_info();
            if as_json {
                println!("{}", serde_json::to_string_pretty(&info)?);
            } else {
                println!("{} v{} ({})", info.app, info.version, info.git_sha);
            }
            Ok(())
        }
        Commands::Health { json: as_json } => {
            let cfg = load_hub_config(&hub_root);
            let health = build_health_info(&cfg, None, 0);
            if as_json {
                println!("{}", serde_json::to_string_pretty(&health)?);
            } else {
                println!("{} [{}] v{}", health.service, health.status, health.version);
            }
            Ok(())
        }
    }
}

fn resolve_target_project<'a>(
    projects: &'a ProjectsFile,
    slug_opt: Option<&str>,
    cwd_opt: Option<&Path>,
) -> Result<(&'a str, &'a ProjectConfig)> {
    if let Some(slug) = slug_opt {
        let key = slug.trim().to_lowercase();
        return projects
            .projects
            .get_key_value(&key)
            .map(|(k, v)| (k.as_str(), v))
            .with_context(|| format!("Проект '{key}' не найден в projects.yaml"));
    }

    let cwd = match cwd_opt {
        Some(p) => p.to_path_buf(),
        None => std::env::current_dir()?,
    };
    if let Some(found) = projects.find_by_cwd(&cwd) {
        return Ok(found);
    }
    if projects.projects.len() == 1 {
        if let Some((k, v)) = projects.projects.iter().next() {
            return Ok((k.as_str(), v));
        }
    }
    bail!(
        "Не удалось определить проект по папке '{}'. Укажите --project <slug>.",
        cwd.display()
    )
}

fn cmd_queue(
    hub_root: &Path,
    project: Option<&str>,
    cwd: Option<&Path>,
    status: QueueStatusFilter,
    as_json: bool,
) -> Result<()> {
    let projects = load_projects(hub_root)?;
    let (slug, proj) = resolve_target_project(&projects, project, cwd)?;
    let store = FeedbackStore::open(&proj.db_path())?;
    write_queue_markdown(&store, &proj.name, &proj.queue_md_path())?;

    let statuses = status.as_statuses();
    let rows = store.list_tickets(Some(&statuses), None)?;
    if as_json {
        let items: Vec<serde_json::Value> = rows
            .iter()
            .map(|r| {
                json!({
                    "id": r.id,
                    "project": slug,
                    "kind": r.kind,
                    "status": r.status,
                    "area": r.ai_area,
                    "title": r.ai_title,
                    "summary_ru": r.ai_summary_ru,
                    "author": r.display_author(),
                    "author_tg_id": r.author_tg_id,
                    "author_username": r.author_username,
                    "raw_text": r.raw_text,
                    "created_at": r.created_at,
                })
            })
            .collect();
        println!("{}", serde_json::to_string_pretty(&items)?);
    } else {
        let md = fs::read_to_string(proj.queue_md_path())?;
        print!("{md}");
    }
    Ok(())
}

async fn cmd_act(
    hub_root: &Path,
    ticket_id: &str,
    action: TicketAction,
    project: Option<&str>,
    note: Option<&str>,
    version: Option<&str>,
    reply: bool,
) -> Result<()> {
    let cfg = load_hub_config(hub_root);
    let projects = load_projects(hub_root)?;

    let (proj, ticket): (&ProjectConfig, TicketRow) = if let Some(slug) = project {
        let (_, p) = resolve_target_project(&projects, Some(slug), None)?;
        let store = FeedbackStore::open(&p.db_path())?;
        let t = store
            .find_ticket_flexible(ticket_id, &p.prefix)?
            .with_context(|| format!("Тикет {ticket_id} не найден в проекте {}", p.name))?;
        (p, t)
    } else {
        let mut found: Option<(&ProjectConfig, TicketRow)> = None;
        for p in projects.projects.values() {
            if !p.db_path().is_file() {
                continue;
            }
            if let Ok(store) = FeedbackStore::open(&p.db_path()) {
                if let Ok(Some(t)) = store.find_ticket_flexible(ticket_id, &p.prefix) {
                    found = Some((p, t));
                    break;
                }
            }
        }
        found.with_context(|| format!("Тикет {ticket_id} не найден ни в одном проекте"))?
    };

    let new_status = match action {
        TicketAction::InProgress => "in_progress",
        TicketAction::Ask => "needs_info",
        TicketAction::Done => "done",
        TicketAction::Reject => "rejected",
    };

    let store = FeedbackStore::open(&proj.db_path())?;
    let updated = store
        .apply_action(&ticket.id, new_status, note)?
        .unwrap_or(ticket);
    write_queue_markdown(&store, &proj.name, &proj.queue_md_path())?;

    let reply_text = build_act_reply_text(action, &updated.id, note, version, reply);
    if let (Some(text), Some(token)) = (reply_text, cfg.bot_token) {
        let client = TelegramClient::new(token, cfg.proxy_url.as_ref())?;
        if let Ok(sent) = client
            .send_message(
                updated.chat_id,
                &text,
                None,
                Some(updated.trigger_message_id),
            )
            .await
        {
            let _ = store.record_message(
                updated.chat_id,
                sent.message_id,
                &updated.id,
                "bot",
                &text,
            );
        }
    }

    println!("{}: {}", updated.id, updated.status);
    Ok(())
}

fn build_act_reply_text(
    action: TicketAction,
    ticket_id: &str,
    note: Option<&str>,
    version: Option<&str>,
    reply: bool,
) -> Option<String> {
    match action {
        TicketAction::Ask => Some(format!(
            "Уточнение по #{ticket_id}: {}",
            note.unwrap_or("подскажи, пожалуйста, чуть подробнее, как это воспроизвести.")
        )),
        TicketAction::Done => {
            let ver_part = version.map(|v| format!(" (версия {v})")).unwrap_or_default();
            let note_part = note.map(|n| format!(" — {n}")).unwrap_or_default();
            Some(format!("✅ Починили #{ticket_id}{ver_part}{note_part}"))
        }
        TicketAction::InProgress if reply => {
            let note_part = note.map(|n| format!(": {n}")).unwrap_or_default();
            Some(format!("Взяли в работу #{ticket_id}{note_part}"))
        }
        TicketAction::Reject if reply => {
            let note_part = note.map(|n| format!(": {n}")).unwrap_or_default();
            Some(format!("Закрыли #{ticket_id}{note_part}"))
        }
        _ => None,
    }
}

#[allow(clippy::too_many_arguments)]
pub fn register_project(
    hub_root: &Path,
    slug: &str,
    name: &str,
    prefix: &str,
    path: &Path,
    backlog: &str,
    context_rel_path: Option<&str>,
    areas_csv: Option<&str>,
    chat_id: Option<i64>,
    import_locked_chat: bool,
) -> Result<ProjectConfig> {
    let clean_slug = validate_slug(slug)?;
    let clean_prefix = validate_prefix(prefix)?;
    let clean_name = name.trim();
    if clean_name.is_empty() {
        bail!("Название проекта не может быть пустым");
    }
    if !path.is_dir() {
        bail!("Папка проекта не найдена: {}", path.display());
    }

    let areas: Vec<String> = match areas_csv {
        Some(csv) if !csv.trim().is_empty() => csv
            .split(',')
            .map(|s| s.trim().to_lowercase())
            .filter(|s| !s.is_empty())
            .collect(),
        _ => default_areas(),
    };

    let canonical_root = fs::canonicalize(path)
        .unwrap_or_else(|_| path.to_path_buf())
        .to_string_lossy()
        .replace('\\', "/")
        .trim_start_matches("//?/")
        .to_string();

    let mut resolved_chat_id = chat_id;
    let existing_db = PathBuf::from(&canonical_root)
        .join("data")
        .join("feedback")
        .join("feedback.db");
    if resolved_chat_id.is_none() && import_locked_chat && existing_db.is_file() {
        if let Ok(store) = FeedbackStore::open(&existing_db) {
            resolved_chat_id = store
                .get_meta("locked_chat_id")
                .ok()
                .flatten()
                .and_then(|v| v.parse::<i64>().ok());
        }
    }

    let mut projects = load_projects(hub_root)?;
    if resolved_chat_id.is_none() {
        resolved_chat_id = projects
            .projects
            .get(&clean_slug)
            .and_then(|p| p.chat_id);
    }

    let resolved_context = context_rel_path
        .map(|s| s.trim().replace('\\', "/"))
        .filter(|s| !s.is_empty())
        .or_else(|| {
            projects
                .projects
                .get(&clean_slug)
                .and_then(|p| p.context_rel_path.clone())
        });

    let cfg = ProjectConfig {
        name: clean_name.to_string(),
        prefix: clean_prefix,
        root_path: canonical_root,
        backlog_rel_path: if backlog.trim().is_empty() {
            "docs/BACKLOG.md".to_string()
        } else {
            backlog.trim().replace('\\', "/")
        },
        context_rel_path: resolved_context,
        chat_id: resolved_chat_id,
        areas,
    };

    ensure_gitignore_has_feedback(&cfg.root_dir())?;
    projects.projects.insert(clean_slug, cfg.clone());
    save_projects(hub_root, &projects)?;
    let _ = sync_sidecar_json(hub_root, &projects);
    Ok(cfg)
}

#[allow(clippy::too_many_arguments)]
fn cmd_add_project(
    hub_root: &Path,
    slug: &str,
    name: &str,
    prefix: &str,
    path: &Path,
    backlog: &str,
    context: Option<&str>,
    areas_csv: Option<&str>,
    chat_id: Option<i64>,
    import_locked_chat: bool,
) -> Result<()> {
    let cfg = register_project(
        hub_root,
        slug,
        name,
        prefix,
        path,
        backlog,
        context,
        areas_csv,
        chat_id,
        import_locked_chat,
    )?;
    println!(
        "Проект '{}' (#{}) добавлен -> {} (chat_id: {:?})",
        cfg.name, cfg.prefix, cfg.root_path, cfg.chat_id
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{build_act_reply_text, TicketAction};

    #[test]
    fn act_reply_text_skips_silent_transitions() {
        assert_eq!(
            build_act_reply_text(TicketAction::InProgress, "HM-001", None, None, false),
            None
        );
        assert_eq!(
            build_act_reply_text(TicketAction::Reject, "HM-001", Some("dup"), None, false),
            None
        );
        assert_eq!(
            build_act_reply_text(TicketAction::InProgress, "HM-001", Some("беру"), None, true),
            Some("Взяли в работу #HM-001: беру".to_string())
        );
        assert_eq!(
            build_act_reply_text(
                TicketAction::Done,
                "HM-001",
                Some("готово"),
                Some("v1.0.0"),
                false
            ),
            Some("✅ Починили #HM-001 (версия v1.0.0) — готово".to_string())
        );
    }
}
