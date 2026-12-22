pub mod bridge;
pub mod cli;
pub mod config;
pub mod poller;
pub mod poller_io;
pub mod queue_md;
pub mod ring;
pub mod roster;
pub mod store;
pub mod telegram;
pub mod trash;

use crate::cli::register_project;
use crate::config::{load_hub_config, load_projects, read_bridge_heartbeat, resolve_hub_root};
use crate::poller::{
    run_poller_loop, PollerCommand, RuntimeStatus, REACTION_ACCEPT, REACTION_TRASHED,
};
use crate::roster::{load_avatar_data_uri, HubStateStore};
use crate::store::{write_queue_markdown, FeedbackStore, TicketRow, OPEN_STATUSES};
use crate::telegram::TelegramClient;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use tauri::image::Image;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, PhysicalPosition, State, WindowEvent};
use tauri_plugin_autostart::{MacosLauncher, ManagerExt};
use tauri_plugin_opener::OpenerExt;
use tokio::sync::mpsc;

const POPUP_WIDTH: i32 = 432;
const POPUP_HEIGHT: i32 = 680;
const HEARTBEAT_MAX_AGE_S: i64 = 25;

pub struct AppState {
    pub hub_root: PathBuf,
    pub runtime_status: Arc<RwLock<RuntimeStatus>>,
    pub poller_tx: mpsc::Sender<PollerCommand>,
    pub suppress_blur: Arc<AtomicBool>,
}

#[derive(Debug, Serialize)]
pub struct MemberDto {
    pub tg_id: i64,
    pub username: Option<String>,
    pub full_name: String,
    pub role: String,
    pub avatar_data_uri: Option<String>,
    pub last_seen_at: String,
}

#[derive(Debug, Serialize)]
pub struct TicketDto {
    pub id: String,
    pub kind: String,
    pub status: String,
    pub area: String,
    pub title: String,
    pub summary_ru: Option<String>,
    pub author_display: String,
    pub author_tg_id: Option<i64>,
    pub author_username: Option<String>,
    pub attachment_count: usize,
    pub created_at: String,
}

#[derive(Debug, Serialize)]
pub struct ChatDto {
    pub chat_id: i64,
    pub title: String,
    pub member_count: i64,
    pub known_count: usize,
    pub avatar_data_uri: Option<String>,
    pub members: Vec<MemberDto>,
}

#[derive(Debug, Serialize)]
pub struct ProjectCardDto {
    pub slug: String,
    pub name: String,
    pub prefix: String,
    pub root_path: String,
    pub queue_md_path: String,
    pub open_count: usize,
    pub ready_count: usize,
    pub pending_count: usize,
    pub in_progress_count: usize,
    pub chat: Option<ChatDto>,
    pub tickets: Vec<TicketDto>,
    pub trashed_tickets: Vec<TicketDto>,
}

#[derive(Debug, Serialize)]
pub struct DashboardDto {
    pub bot_username: Option<String>,
    pub telegram_state: String,
    pub last_error: Option<String>,
    pub last_sync_at: Option<String>,
    pub bridge_alive: bool,
    pub daily_triage_count: u32,
    pub daily_triage_limit: u32,
    pub autostart_enabled: bool,
    pub owner_locked: bool,
    pub claim_code: Option<String>,
    pub projects: Vec<ProjectCardDto>,
}

#[derive(Debug, Serialize)]
pub struct ProjectSuggestionDto {
    pub name: String,
    pub slug: String,
    pub prefix: String,
    pub backlog_rel_path: String,
}

#[derive(Debug, Deserialize)]
pub struct AddProjectRequest {
    pub slug: String,
    pub name: String,
    pub prefix: String,
    pub root_path: String,
    pub backlog_rel_path: String,
    pub areas_csv: String,
    pub chat_id: Option<i64>,
}

fn to_ticket_dto(store: &FeedbackStore, r: TicketRow) -> TicketDto {
    let att_count = store.list_attachments(&r.id).map(|a| a.len()).unwrap_or(0);
    TicketDto {
        title: r.display_title(),
        author_display: r.display_author(),
        id: r.id,
        kind: r.kind,
        status: r.status,
        area: r.ai_area.unwrap_or_else(|| "other".to_string()),
        summary_ru: r.ai_summary_ru,
        author_tg_id: r.author_tg_id,
        author_username: r.author_username,
        attachment_count: att_count,
        created_at: r.created_at,
    }
}

#[tauri::command]
fn get_dashboard(app: AppHandle, state: State<'_, AppState>) -> Result<DashboardDto, String> {
    let cfg = load_hub_config(&state.hub_root);
    let projects_file = load_projects(&state.hub_root).map_err(|e| e.to_string())?;
    let hub_store = HubStateStore::open(&cfg.hub_db_path()).ok();

    let status = state
        .runtime_status
        .read()
        .map(|s| s.clone())
        .unwrap_or_default();

    let hb = read_bridge_heartbeat(&state.hub_root);
    let bridge_alive = hb
        .as_ref()
        .is_some_and(|h| h.is_alive(HEARTBEAT_MAX_AGE_S));
    let daily_count = hub_store
        .as_ref()
        .and_then(|s| s.daily_triage_count().ok())
        .or_else(|| hb.as_ref().map(|h| h.daily_count))
        .unwrap_or(0);

    let autostart_enabled = app.autolaunch().is_enabled().unwrap_or(false);
    let mut cards = Vec::new();

    for (slug, proj) in projects_file.projects {
        let mut open_count = 0usize;
        let mut ready_count = 0usize;
        let mut pending_count = 0usize;
        let mut in_progress_count = 0usize;
        let mut tickets_dto = Vec::new();
        let mut trashed_dto = Vec::new();

        if proj.db_path().is_file() {
            if let Ok(store) = FeedbackStore::open(&proj.db_path()) {
                if let Ok(mut rows) = store.list_tickets(Some(&OPEN_STATUSES), None) {
                    open_count = rows.len();
                    for r in &rows {
                        match r.status.as_str() {
                            "ready" => ready_count += 1,
                            "pending_triage" => pending_count += 1,
                            "in_progress" => in_progress_count += 1,
                            _ => {}
                        }
                    }
                    rows.reverse();
                    for r in rows {
                        tickets_dto.push(to_ticket_dto(&store, r));
                    }
                }
                if let Ok(mut trashed) = store.list_tickets(Some(&["trashed"]), None) {
                    trashed.reverse();
                    for r in trashed {
                        trashed_dto.push(to_ticket_dto(&store, r));
                    }
                }
            }
        }

        let chat_dto = proj.chat_id.map(|cid| {
            let rec = hub_store
                .as_ref()
                .and_then(|s| s.get_chat(cid).ok().flatten());
            let members_raw = hub_store
                .as_ref()
                .and_then(|s| s.list_members(cid).ok())
                .unwrap_or_default();
            let members: Vec<MemberDto> = members_raw
                .into_iter()
                .map(|m| MemberDto {
                    tg_id: m.tg_id,
                    username: m.username,
                    full_name: m.full_name,
                    role: m.role,
                    avatar_data_uri: load_avatar_data_uri(
                        &state.hub_root,
                        m.avatar_rel_path.as_deref(),
                    ),
                    last_seen_at: m.last_seen_at,
                })
                .collect();
            let known_count = members.len();
            let member_count = rec
                .as_ref()
                .map(|r| r.member_count)
                .filter(|&c| c > 0)
                .unwrap_or(known_count as i64);
            let title = rec
                .as_ref()
                .map(|r| r.title.clone())
                .unwrap_or_else(|| format!("Чат {cid}"));
            let avatar_data_uri = rec
                .as_ref()
                .and_then(|r| load_avatar_data_uri(&state.hub_root, r.avatar_rel_path.as_deref()));

            ChatDto {
                chat_id: cid,
                title,
                member_count,
                known_count,
                avatar_data_uri,
                members,
            }
        });

        cards.push(ProjectCardDto {
            slug,
            name: proj.name.clone(),
            prefix: proj.prefix.clone(),
            root_path: proj.root_path.clone(),
            queue_md_path: proj.queue_md_path().to_string_lossy().to_string(),
            open_count,
            ready_count,
            pending_count,
            in_progress_count,
            chat: chat_dto,
            tickets: tickets_dto,
            trashed_tickets: trashed_dto,
        });
    }

    let owner_id = hub_store
        .as_ref()
        .and_then(|s| s.effective_owner_tg_id(cfg.owner_tg_id).ok().flatten())
        .or(cfg.owner_tg_id);
    let claim_code = if owner_id.is_none() {
        hub_store
            .as_ref()
            .and_then(|s| s.get_or_create_claim_code().ok())
    } else {
        None
    };

    Ok(DashboardDto {
        bot_username: status.bot_username,
        telegram_state: status.telegram_state,
        last_error: status.last_error,
        last_sync_at: status.last_sync_at,
        bridge_alive,
        daily_triage_count: daily_count,
        daily_triage_limit: cfg.daily_triage_limit,
        autostart_enabled,
        owner_locked: owner_id.is_some(),
        claim_code,
        projects: cards,
    })
}

#[tauri::command]
async fn refresh_chats(state: State<'_, AppState>) -> Result<(), String> {
    state
        .poller_tx
        .send(PollerCommand::RefreshChats)
        .await
        .map_err(|_| "Фоновый процесс опроса недоступен".to_string())
}

#[tauri::command]
async fn add_project(
    state: State<'_, AppState>,
    req: AddProjectRequest,
) -> Result<String, String> {
    let proj = register_project(
        &state.hub_root,
        &req.slug,
        &req.name,
        &req.prefix,
        &PathBuf::from(&req.root_path),
        &req.backlog_rel_path,
        Some(&req.areas_csv),
        req.chat_id,
        true,
    )
    .map_err(|e| e.to_string())?;
    let _ = state.poller_tx.send(PollerCommand::RefreshChats).await;
    Ok(proj.name)
}

#[tauri::command]
fn inspect_project_folder(path: String) -> ProjectSuggestionDto {
    let dir = PathBuf::from(path.trim());
    let base = dir
        .file_name()
        .and_then(|n| n.to_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("project");

    let slug: String = base
        .to_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect::<String>()
        .trim_matches('-')
        .to_string();
    let slug = if slug.is_empty() {
        "project".to_string()
    } else {
        slug
    };

    let words: Vec<String> = base
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect();
    let mut prefix = String::new();
    if words.len() >= 2 {
        for w in words.iter().take(4) {
            if let Some(ch) = w.chars().next() {
                prefix.push(ch.to_ascii_uppercase());
            }
        }
    } else if let Some(single) = words.first() {
        let uppers: String = single.chars().filter(|c| c.is_ascii_uppercase()).collect();
        if uppers.len() >= 2 && uppers.len() <= 4 {
            prefix = uppers;
        } else {
            prefix = single
                .chars()
                .filter(|c| c.is_ascii_alphanumeric())
                .take(3)
                .collect::<String>()
                .to_uppercase();
        }
    }
    if prefix.is_empty() {
        prefix = "PRJ".to_string();
    }

    let backlog_candidates = [
        "docs/BACKLOG.md",
        "BACKLOG.md",
        "docs/ROADMAP.md",
        "ROADMAP.md",
        "TODO.md",
    ];
    let backlog_rel_path = backlog_candidates
        .iter()
        .find(|rel| dir.join(rel).is_file())
        .copied()
        .unwrap_or("docs/BACKLOG.md")
        .to_string();

    ProjectSuggestionDto {
        name: base.to_string(),
        slug,
        prefix,
        backlog_rel_path,
    }
}

fn spawn_ticket_reaction(hub_root: PathBuf, chat_id: i64, message_id: i64, emoji: &'static str) {
    tauri::async_runtime::spawn(async move {
        let cfg = load_hub_config(&hub_root);
        if let Some(token) = cfg.bot_token {
            if let Ok(client) = TelegramClient::new(token, cfg.proxy_url.as_ref()) {
                let _ = client.set_message_reaction(chat_id, message_id, emoji).await;
            }
        }
    });
}

#[tauri::command]
fn trash_ticket(
    state: State<'_, AppState>,
    slug: String,
    ticket_id: String,
) -> Result<(), String> {
    let projects = load_projects(&state.hub_root).map_err(|e| e.to_string())?;
    let proj = projects
        .projects
        .get(&slug)
        .ok_or_else(|| format!("Проект '{slug}' не найден"))?;
    let store = FeedbackStore::open(&proj.db_path()).map_err(|e| e.to_string())?;
    if let Some(updated) = store.trash_ticket(&ticket_id).map_err(|e| e.to_string())? {
        let _ = write_queue_markdown(&store, &proj.name, &proj.queue_md_path());
        spawn_ticket_reaction(
            state.hub_root.clone(),
            updated.chat_id,
            updated.trigger_message_id,
            REACTION_TRASHED,
        );
    }
    Ok(())
}

#[tauri::command]
fn restore_ticket(
    state: State<'_, AppState>,
    slug: String,
    ticket_id: String,
) -> Result<(), String> {
    let projects = load_projects(&state.hub_root).map_err(|e| e.to_string())?;
    let proj = projects
        .projects
        .get(&slug)
        .ok_or_else(|| format!("Проект '{slug}' не найден"))?;
    let store = FeedbackStore::open(&proj.db_path()).map_err(|e| e.to_string())?;
    if let Some(updated) = store.restore_ticket(&ticket_id).map_err(|e| e.to_string())? {
        let _ = write_queue_markdown(&store, &proj.name, &proj.queue_md_path());
        spawn_ticket_reaction(
            state.hub_root.clone(),
            updated.chat_id,
            updated.trigger_message_id,
            REACTION_ACCEPT,
        );
    }
    Ok(())
}

#[tauri::command]
fn purge_ticket(
    state: State<'_, AppState>,
    slug: String,
    ticket_id: String,
) -> Result<(), String> {
    let projects = load_projects(&state.hub_root).map_err(|e| e.to_string())?;
    let proj = projects
        .projects
        .get(&slug)
        .ok_or_else(|| format!("Проект '{slug}' не найден"))?;
    let store = FeedbackStore::open(&proj.db_path()).map_err(|e| e.to_string())?;
    store
        .purge_ticket(&ticket_id, &proj.feedback_dir())
        .map_err(|e| e.to_string())?;
    let _ = write_queue_markdown(&store, &proj.name, &proj.queue_md_path());
    Ok(())
}

#[tauri::command]
fn empty_trash(state: State<'_, AppState>, slug: String) -> Result<usize, String> {
    let projects = load_projects(&state.hub_root).map_err(|e| e.to_string())?;
    let proj = projects
        .projects
        .get(&slug)
        .ok_or_else(|| format!("Проект '{slug}' не найден"))?;
    let store = FeedbackStore::open(&proj.db_path()).map_err(|e| e.to_string())?;
    let count = store
        .empty_trash(&proj.feedback_dir())
        .map_err(|e| e.to_string())?;
    let _ = write_queue_markdown(&store, &proj.name, &proj.queue_md_path());
    Ok(count)
}

#[tauri::command]
fn open_local_path(app: AppHandle, path: String) -> Result<(), String> {
    app.opener()
        .open_path(path, None::<&str>)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn set_autostart(app: AppHandle, enabled: bool) -> Result<bool, String> {
    let mgr = app.autolaunch();
    if enabled {
        mgr.enable().map_err(|e| e.to_string())?;
    } else {
        mgr.disable().map_err(|e| e.to_string())?;
    }
    mgr.is_enabled().map_err(|e| e.to_string())
}

#[tauri::command]
async fn pick_folder(state: State<'_, AppState>) -> Result<Option<String>, String> {
    state.suppress_blur.store(true, Ordering::SeqCst);
    let suppress = Arc::clone(&state.suppress_blur);

    let res = tokio::task::spawn_blocking(move || {
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            let script = "[Console]::OutputEncoding=[System.Text.Encoding]::UTF8; \
                Add-Type -AssemblyName System.Windows.Forms; \
                $d = New-Object System.Windows.Forms.FolderBrowserDialog; \
                $d.Description = 'Выберите папку проекта'; \
                if ($d.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) { Write-Output $d.SelectedPath }";
            let out = std::process::Command::new("powershell.exe")
                .args(["-NoProfile", "-STA", "-Command", script])
                .creation_flags(0x0800_0000)
                .output();
            match out {
                Ok(o) => {
                    let s = String::from_utf8_lossy(&o.stdout).trim().to_string();
                    if s.is_empty() {
                        Ok(None)
                    } else {
                        Ok(Some(s))
                    }
                }
                Err(e) => Err(e.to_string()),
            }
        }
        #[cfg(not(windows))]
        {
            Ok(None)
        }
    })
    .await
    .map_err(|e| e.to_string())?;

    suppress.store(false, Ordering::SeqCst);
    res
}

fn toggle_tray_popup(app: &AppHandle, click_pos: Option<(f64, f64)>) {
    let Some(win) = app.get_webview_window("main") else {
        return;
    };
    if win.is_visible().unwrap_or(false) {
        let _ = win.hide();
        return;
    }
    position_popup_near_tray(&win, click_pos);
    let _ = win.show();
    let _ = win.set_focus();
}

fn position_popup_near_tray(win: &tauri::WebviewWindow, click_pos: Option<(f64, f64)>) {
    let monitor = win
        .current_monitor()
        .ok()
        .flatten()
        .or_else(|| win.primary_monitor().ok().flatten());

    let Some(mon) = monitor else {
        return;
    };
    let scale = mon.scale_factor();
    let work = mon.work_area();
    let popup_w = (f64::from(POPUP_WIDTH) * scale).round() as i32;
    let popup_h = (f64::from(POPUP_HEIGHT) * scale).round() as i32;
    let margin = (12.0 * scale).round() as i32;

    let min_x = work.position.x + margin;
    let max_x = (work.position.x + work.size.width as i32 - popup_w - margin).max(min_x);
    let min_y = work.position.y + margin;
    let max_y = (work.position.y + work.size.height as i32 - popup_h - margin).max(min_y);

    let (x, y) = if let Some((cx, _cy)) = click_pos {
        let target_x = (cx as i32 - popup_w / 2).clamp(min_x, max_x);
        (target_x, max_y)
    } else {
        (max_x, max_y)
    };

    let _ = win.set_position(PhysicalPosition::new(x, y));
}

pub fn run_tray_app() -> anyhow::Result<()> {
    let hub_root = resolve_hub_root();
    let runtime_status = Arc::new(RwLock::new(RuntimeStatus::default()));
    let (poller_tx, poller_rx) = mpsc::channel::<PollerCommand>(16);
    let suppress_blur = Arc::new(AtomicBool::new(false));

    let poller_root = hub_root.clone();
    let poller_status = Arc::clone(&runtime_status);
    let blur_guard = Arc::clone(&suppress_blur);
    let menu_poller_tx = poller_tx.clone();

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            toggle_tray_popup(app, None);
        }))
        .plugin(tauri_plugin_autostart::init(
            MacosLauncher::LaunchAgent,
            None,
        ))
        .plugin(tauri_plugin_opener::init())
        .manage(AppState {
            hub_root,
            runtime_status,
            poller_tx,
            suppress_blur,
        })
        .invoke_handler(tauri::generate_handler![
            get_dashboard,
            refresh_chats,
            add_project,
            inspect_project_folder,
            trash_ticket,
            restore_ticket,
            purge_ticket,
            empty_trash,
            open_local_path,
            set_autostart,
            pick_folder,
        ])
        .setup(move |app| {
            tauri::async_runtime::spawn(run_poller_loop(poller_root, poller_status, poller_rx));

            let open_item = MenuItem::with_id(app, "open", "Открыть панель", true, None::<&str>)?;
            let refresh_item =
                MenuItem::with_id(app, "refresh", "Обновить чаты", true, None::<&str>)?;
            let autostart_on = app.autolaunch().is_enabled().unwrap_or(false);
            let autostart_item = CheckMenuItem::with_id(
                app,
                "autostart",
                "Автозапуск с Windows",
                true,
                autostart_on,
                None::<&str>,
            )?;
            let sep = PredefinedMenuItem::separator(app)?;
            let quit_item = MenuItem::with_id(app, "quit", "Выход", true, None::<&str>)?;

            let menu = Menu::with_items(
                app,
                &[&open_item, &refresh_item, &autostart_item, &sep, &quit_item],
            )?;

            let icon = Image::from_bytes(include_bytes!("../icons/32x32.png"))?;
            let autostart_ref = autostart_item.clone();

            TrayIconBuilder::with_id("feedback-hub-tray")
                .icon(icon)
                .tooltip("Feedback Hub — очередь обратной связи Telegram")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(move |app, event| match event.id().as_ref() {
                    "open" => toggle_tray_popup(app, None),
                    "refresh" => {
                        let tx = menu_poller_tx.clone();
                        tauri::async_runtime::spawn(async move {
                            let _ = tx.send(PollerCommand::RefreshChats).await;
                        });
                    }
                    "autostart" => {
                        let mgr = app.autolaunch();
                        let next = !mgr.is_enabled().unwrap_or(false);
                        let res = if next { mgr.enable() } else { mgr.disable() };
                        if res.is_ok() {
                            let _ = autostart_ref.set_checked(next);
                        }
                    }
                    "quit" => {
                        app.exit(0);
                    }
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        position,
                        ..
                    } = event
                    {
                        toggle_tray_popup(tray.app_handle(), Some((position.x, position.y)));
                    }
                })
                .build(app)?;

            if let Some(win) = app.get_webview_window("main") {
                let win_ref = win.clone();
                let blur_flag = Arc::clone(&blur_guard);
                win.on_window_event(move |ev| {
                    if let WindowEvent::Focused(false) = ev {
                        if !blur_flag.load(Ordering::SeqCst) {
                            let _ = win_ref.hide();
                        }
                    }
                });
            }

            Ok(())
        })
        .run(tauri::generate_context!())?;

    Ok(())
}
