use crate::config::{
    load_hub_config, load_projects, save_projects, HubConfig, ProjectConfig, ProjectsFile,
};
use crate::poller_io::{download_media_list, ingest_all_result_files};
use crate::ring::{
    detect_report_trigger, extract_media_refs, match_leading_command, MediaRef, MediaRing,
    TicketKind,
};
use crate::roster::{record_passive_member, refresh_chat, HubStateStore};
use crate::store::{
    iso_now, plural_ru, status_label_ru, truncate_chars, write_queue_markdown, FeedbackStore,
    NewTicketInput, OPEN_STATUSES,
};
use crate::telegram::{escape_html, Message, TelegramClient, TelegramError, Update};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
use tracing::{debug, info, warn};

pub const REACTION_ACCEPT: &str = "👀";

const ALLOWED_UPDATES: [&str; 4] = ["message", "edited_message", "my_chat_member", "chat_member"];
const ROSTER_REFRESH_INTERVAL: Duration = Duration::from_secs(30 * 60);
const RESULT_WATCH_INTERVAL: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Serialize)]
pub struct RuntimeStatus {
    pub bot_username: Option<String>,
    pub telegram_state: String,
    pub last_error: Option<String>,
    pub last_sync_at: Option<String>,
}

impl Default for RuntimeStatus {
    fn default() -> Self {
        Self {
            bot_username: None,
            telegram_state: "starting".to_string(),
            last_error: None,
            last_sync_at: None,
        }
    }
}

pub enum PollerCommand {
    RefreshChats,
}

pub async fn run_poller_loop(
    hub_root: PathBuf,
    status: Arc<RwLock<RuntimeStatus>>,
    mut cmd_rx: mpsc::Receiver<PollerCommand>,
) {
    let mut ring = MediaRing::new(load_hub_config(&hub_root).ring_ttl_s);

    loop {
        let cfg = load_hub_config(&hub_root);
        let Some(token) = cfg.bot_token.clone() else {
            set_status(
                &status,
                None,
                "no_token",
                Some("Заполните FEEDBACK_BOT_TOKEN в .env".into()),
            );
            tokio::select! {
                _ = tokio::time::sleep(Duration::from_secs(5)) => {}
                _ = cmd_rx.recv() => {}
            }
            continue;
        };

        let client = match TelegramClient::new(token, cfg.proxy_url.as_ref()) {
            Ok(c) => c,
            Err(err) => {
                set_status(&status, None, "config_error", Some(err.to_string()));
                tokio::time::sleep(Duration::from_secs(10)).await;
                continue;
            }
        };

        let bot_username = match client.get_me().await {
            Ok(me) => {
                let uname = me.username.unwrap_or_default();
                set_status(&status, Some(uname.clone()), "connected", None);
                info!("Feedback Hub poller connected as @{uname}");
                uname
            }
            Err(TelegramError::Unauthorized) => {
                set_status(
                    &status,
                    None,
                    "auth_error",
                    Some(TelegramError::Unauthorized.to_string()),
                );
                tokio::time::sleep(Duration::from_secs(15)).await;
                continue;
            }
            Err(err) => {
                set_status(&status, None, "reconnecting", Some(err.to_string()));
                tokio::time::sleep(Duration::from_secs(5)).await;
                continue;
            }
        };

        refresh_all_bound_chats(&client, &hub_root).await;
        touch_sync(&status);
        let mut last_roster_sync = Instant::now();
        let mut last_result_scan = Instant::now() - RESULT_WATCH_INTERVAL;

        loop {
            while let Ok(cmd) = cmd_rx.try_recv() {
                match cmd {
                    PollerCommand::RefreshChats => {
                        refresh_all_bound_chats(&client, &hub_root).await;
                        touch_sync(&status);
                        last_roster_sync = Instant::now();
                    }
                }
            }

            if last_result_scan.elapsed() >= RESULT_WATCH_INTERVAL {
                let _ = ingest_all_result_files(&client, &hub_root).await;
                last_result_scan = Instant::now();
            }

            if last_roster_sync.elapsed() >= ROSTER_REFRESH_INTERVAL {
                refresh_all_bound_chats(&client, &hub_root).await;
                touch_sync(&status);
                last_roster_sync = Instant::now();
            }

            let current_offset = HubStateStore::open(&cfg.hub_db_path())
                .ok()
                .and_then(|s| s.update_offset().ok().flatten());

            let updates_fut = client.get_updates(current_offset, 10, &ALLOWED_UPDATES);
            let updates_res = tokio::select! {
                res = updates_fut => Some(res),
                maybe_cmd = cmd_rx.recv() => {
                    if let Some(PollerCommand::RefreshChats) = maybe_cmd {
                        refresh_all_bound_chats(&client, &hub_root).await;
                        touch_sync(&status);
                        last_roster_sync = Instant::now();
                    }
                    None
                }
            };

            let Some(res) = updates_res else {
                continue;
            };

            if apply_poll_result(&client, &hub_root, &status, &bot_username, &mut ring, res).await {
                break;
            }
        }
    }
}

async fn apply_poll_result(
    client: &TelegramClient,
    hub_root: &Path,
    status: &Arc<RwLock<RuntimeStatus>>,
    bot_username: &str,
    ring: &mut MediaRing,
    res: Result<Vec<Update>, TelegramError>,
) -> bool {
    match res {
        Ok(updates) => {
            set_status(status, Some(bot_username.to_string()), "connected", None);
            let fresh_cfg = load_hub_config(hub_root);
            for upd in updates {
                let next_offset = upd.update_id + 1;
                if let Err(err) = handle_update(client, &fresh_cfg, bot_username, ring, upd).await {
                    warn!("Ошибка обработки обновления Telegram: {err}");
                }
                if let Ok(hub_store) = HubStateStore::open(&fresh_cfg.hub_db_path()) {
                    let _ = hub_store.set_update_offset(next_offset);
                }
            }
            touch_sync(status);
            false
        }
        Err(TelegramError::RetryAfter(wait)) => {
            set_status(
                status,
                Some(bot_username.to_string()),
                "reconnecting",
                Some(format!("Пауза Telegram: {wait} с")),
            );
            tokio::time::sleep(Duration::from_secs(wait + 1)).await;
            false
        }
        Err(TelegramError::Conflict) => {
            set_status(
                status,
                Some(bot_username.to_string()),
                "conflict",
                Some(TelegramError::Conflict.to_string()),
            );
            warn!("Обнаружен 409 Conflict — жду 15 с перед повтором");
            tokio::time::sleep(Duration::from_secs(15)).await;
            false
        }
        Err(TelegramError::Unauthorized | TelegramError::Forbidden) => {
            set_status(
                status,
                Some(bot_username.to_string()),
                "auth_error",
                Some("Ошибка авторизации бота (401/403)".to_string()),
            );
            tokio::time::sleep(Duration::from_secs(20)).await;
            true
        }
        Err(err) => {
            set_status(
                status,
                Some(bot_username.to_string()),
                "reconnecting",
                Some(err.to_string()),
            );
            tokio::time::sleep(Duration::from_secs(3)).await;
            false
        }
    }
}

fn set_status(
    status: &Arc<RwLock<RuntimeStatus>>,
    bot_username: Option<String>,
    state: &str,
    last_error: Option<String>,
) {
    if let Ok(mut guard) = status.write() {
        if bot_username.is_some() {
            guard.bot_username = bot_username;
        }
        guard.telegram_state = state.to_string();
        guard.last_error = last_error;
    }
}

fn touch_sync(status: &Arc<RwLock<RuntimeStatus>>) {
    if let Ok(mut guard) = status.write() {
        guard.last_sync_at = Some(iso_now());
    }
}

pub async fn refresh_all_bound_chats(client: &TelegramClient, hub_root: &Path) {
    let Ok(projects) = load_projects(hub_root) else {
        return;
    };
    let Ok(hub_store) = HubStateStore::open(&hub_root.join("state").join("hub.db")) else {
        return;
    };
    for (slug, proj) in &projects.projects {
        if let Some(chat_id) = proj.chat_id {
            if let Err(err) = refresh_chat(client, hub_root, &hub_store, slug, chat_id).await {
                debug!("Не удалось обновить чат {slug} ({chat_id}): {err}");
            }
        }
    }
}

async fn handle_update(
    client: &TelegramClient,
    cfg: &HubConfig,
    bot_username: &str,
    ring: &mut MediaRing,
    upd: Update,
) -> anyhow::Result<()> {
    if let Some(ev) = upd.chat_member.or(upd.my_chat_member) {
        let projects = load_projects(&cfg.hub_root)?;
        if projects.find_by_chat_id(ev.chat.id).is_some() {
            let hub_store = HubStateStore::open(&cfg.hub_db_path())?;
            let status = ev.new_chat_member.status.as_str();
            if matches!(status, "left" | "kicked") {
                hub_store.remove_member(ev.chat.id, ev.new_chat_member.user.id)?;
            } else {
                let role = match status {
                    "creator" => Some("creator"),
                    "administrator" => Some("admin"),
                    _ => Some("member"),
                };
                record_passive_member(
                    Some(client),
                    &cfg.hub_root,
                    &hub_store,
                    ev.chat.id,
                    &ev.new_chat_member.user,
                    role,
                )
                .await;
            }
        }
    }

    if let Some(msg) = upd.message {
        handle_message(client, cfg, bot_username, ring, &msg, false).await?;
    } else if let Some(msg) = upd.edited_message {
        handle_message(client, cfg, bot_username, ring, &msg, true).await?;
    }

    Ok(())
}

async fn handle_message(
    client: &TelegramClient,
    cfg: &HubConfig,
    bot_username: &str,
    ring: &mut MediaRing,
    msg: &Message,
    is_edit: bool,
) -> anyhow::Result<()> {
    if let Some(new_chat_id) = msg.migrate_to_chat_id {
        migrate_chat_everywhere(cfg, ring, msg.chat.id, new_chat_id)?;
        return Ok(());
    }

    let Some(sender) = &msg.from else {
        return Ok(());
    };
    if sender.is_bot {
        return Ok(());
    }

    let text = msg.text.as_deref().or(msg.caption.as_deref()).unwrap_or("");

    // /claim <code> (works in DM or group when owner isn't locked yet) & /whoami in private chat
    if !is_edit {
        if let Some((cmd, rest)) = match_leading_command(text, bot_username) {
            if cmd == "claim" {
                handle_claim_command(client, cfg, msg, sender.id, &rest).await?;
                return Ok(());
            }
            if msg.chat.kind == "private" && cmd == "whoami" {
                let reply = format!("Ваш Telegram ID: <code>{}</code>", sender.id);
                let _ = client
                    .send_message(msg.chat.id, &reply, Some("HTML"), Some(msg.message_id))
                    .await;
                return Ok(());
            }
        }
    }

    if !matches!(msg.chat.kind.as_str(), "group" | "supergroup") {
        return Ok(());
    }

    // Owner-locked /bind <slug>
    if !is_edit {
        if let Some((cmd, rest)) = match_leading_command(text, bot_username) {
            if cmd == "bind" {
                handle_bind_command(client, cfg, msg, sender.id, &rest).await?;
                return Ok(());
            }
        }
    }

    let projects = load_projects(&cfg.hub_root)?;
    let Some((_slug, project)) = projects.find_by_chat_id(msg.chat.id) else {
        // Unbound chats consume 0 tokens and 0 disk writes.
        return Ok(());
    };

    // Privacy-first passive roster upsert: records only public member metadata, never message text.
    record_chat_presence(client, cfg, msg, sender).await;

    let media_refs = extract_media_refs(msg);
    let store = FeedbackStore::open(&project.db_path())?;

    if is_edit {
        handle_edited_message(&store, project, msg, text, bot_username)?;
        return Ok(());
    }

    // Active album continuation (remaining photos/videos of an already triggered album)
    if let Some(gid) = &msg.media_group_id {
        if let Some(album_ticket_id) = ring.get_active_album(msg.chat.id, gid) {
            store.append_to_ticket(
                &album_ticket_id,
                msg.chat.id,
                msg.message_id,
                text.trim(),
                true,
            )?;
            download_media_list(
                client,
                &store,
                project,
                &album_ticket_id,
                msg.chat.id,
                msg.message_id,
                &media_refs,
            )
            .await;
            write_queue_markdown(&store, &project.name, &project.queue_md_path())?;
            return Ok(());
        }
    }

    // Utility commands /list and /help
    if let Some((cmd, _)) = match_leading_command(msg.text.as_deref().unwrap_or(""), bot_username) {
        if cmd == "list" {
            reply_list(client, &store, msg.chat.id, msg.message_id).await;
            return Ok(());
        }
        if cmd == "help" {
            reply_help(client, msg.chat.id, msg.message_id).await;
            return Ok(());
        }
    }

    // Reply to an existing tracked ticket or bot reply -> append as follow-up (ignore trashed tickets)
    if handle_reply_followup(client, &store, project, ring, msg, text, &media_refs).await? {
        return Ok(());
    }

    // Explicit report trigger (/bug, #баг, /idea, #идея, /ux, #дизайн, @bot)
    if let Some((kind, cleaned_text)) = detect_report_trigger(text, bot_username) {
        create_ticket_from_trigger(
            client,
            &store,
            project,
            ring,
            msg,
            TriggerPayload {
                kind,
                cleaned_text: &cleaned_text,
                own_media: &media_refs,
            },
        )
        .await?;
        return Ok(());
    }

    // Untriggered message: ONLY keep RAM-only media stubs for 90s; immediately drop message text.
    if !media_refs.is_empty() {
        ring.push_stub(
            msg.chat.id,
            msg.message_id,
            msg.media_group_id.clone(),
            media_refs,
        );
    }

    Ok(())
}

async fn record_chat_presence(
    client: &TelegramClient,
    cfg: &HubConfig,
    msg: &Message,
    sender: &crate::telegram::User,
) {
    let hub_store = match HubStateStore::open(&cfg.hub_db_path()) {
        Ok(store) => store,
        Err(err) => {
            warn!("Не удалось открыть hub.db в record_chat_presence: {err}");
            return;
        }
    };
    record_passive_member(
        Some(client),
        &cfg.hub_root,
        &hub_store,
        msg.chat.id,
        sender,
        None,
    )
    .await;
    if let Some(joined) = &msg.new_chat_members {
        for user in joined {
            record_passive_member(
                Some(client),
                &cfg.hub_root,
                &hub_store,
                msg.chat.id,
                user,
                Some("member"),
            )
            .await;
        }
    }
    if let Some(left) = &msg.left_chat_member {
        let _ = hub_store.remove_member(msg.chat.id, left.id);
    }
}

fn handle_edited_message(
    store: &FeedbackStore,
    project: &ProjectConfig,
    msg: &Message,
    text: &str,
    bot_username: &str,
) -> anyhow::Result<()> {
    let Some(ticket_id) = store.find_ticket_by_message(msg.chat.id, msg.message_id)? else {
        return Ok(());
    };
    if store
        .get_ticket(&ticket_id)?
        .is_some_and(|t| t.status == "trashed")
    {
        return Ok(());
    }
    let cleaned = detect_report_trigger(text, bot_username)
        .map(|(_, c)| c)
        .unwrap_or_else(|| text.trim().to_string());
    if !cleaned.is_empty() {
        store.append_to_ticket(
            &ticket_id,
            msg.chat.id,
            msg.message_id,
            &format!("[Правка]: {cleaned}"),
            true,
        )?;
        write_queue_markdown(store, &project.name, &project.queue_md_path())?;
    }
    Ok(())
}

async fn handle_reply_followup(
    client: &TelegramClient,
    store: &FeedbackStore,
    project: &ProjectConfig,
    ring: &mut MediaRing,
    msg: &Message,
    text: &str,
    media_refs: &[MediaRef],
) -> anyhow::Result<bool> {
    let Some(parent) = &msg.reply_to_message else {
        return Ok(false);
    };
    let Some(existing_id) = store.find_ticket_by_message(msg.chat.id, parent.message_id)? else {
        return Ok(false);
    };
    if store
        .get_ticket(&existing_id)?
        .is_some_and(|t| t.status == "trashed")
    {
        return Ok(true);
    }
    store.append_to_ticket(&existing_id, msg.chat.id, msg.message_id, text.trim(), true)?;
    let mut collected = Vec::new();
    if let Some(gid) = &msg.media_group_id {
        collected.extend(ring.pop_album_siblings(msg.chat.id, gid));
        ring.register_album(msg.chat.id, gid.clone(), existing_id.clone());
    }
    collected.extend(media_refs.iter().cloned());
    download_media_list(
        client,
        store,
        project,
        &existing_id,
        msg.chat.id,
        msg.message_id,
        &collected,
    )
    .await;
    let _ = client
        .set_message_reaction(msg.chat.id, msg.message_id, REACTION_ACCEPT)
        .await;
    write_queue_markdown(store, &project.name, &project.queue_md_path())?;
    Ok(true)
}

async fn handle_claim_command(
    client: &TelegramClient,
    cfg: &HubConfig,
    msg: &Message,
    sender_id: i64,
    code_raw: &str,
) -> anyhow::Result<()> {
    let hub_store = HubStateStore::open(&cfg.hub_db_path())?;
    if let Some(existing_owner) = hub_store.effective_owner_tg_id(cfg.owner_tg_id)? {
        if existing_owner == sender_id {
            let _ = client
                .send_message(
                    msg.chat.id,
                    "Вы уже назначены владельцем бота. Можно привязывать группы командой <code>/bind &lt;slug&gt;</code>.",
                    Some("HTML"),
                    Some(msg.message_id),
                )
                .await;
        }
        return Ok(());
    }

    let expected = hub_store.get_or_create_claim_code()?;
    if code_raw.trim() != expected {
        return Ok(());
    }

    hub_store.set_owner_tg_id(sender_id)?;
    let _ = client
        .send_message(
            msg.chat.id,
            "Готово! Вы назначены владельцем бота. Теперь можно привязывать группы командой <code>/bind &lt;slug&gt;</code>.",
            Some("HTML"),
            Some(msg.message_id),
        )
        .await;
    Ok(())
}

async fn handle_bind_command(
    client: &TelegramClient,
    cfg: &HubConfig,
    msg: &Message,
    sender_id: i64,
    slug_raw: &str,
) -> anyhow::Result<()> {
    let hub_store = HubStateStore::open(&cfg.hub_db_path())?;
    // Strictly owner-locked (either via .env or via one-time /claim code stored in hub.db).
    if hub_store.effective_owner_tg_id(cfg.owner_tg_id)? != Some(sender_id) {
        return Ok(());
    }
    let slug = slug_raw.trim().to_lowercase();
    if slug.is_empty() {
        return Ok(());
    }
    let mut projects: ProjectsFile = load_projects(&cfg.hub_root)?;
    let Some(project) = projects.projects.get_mut(&slug) else {
        let _ = client
            .send_message(
                msg.chat.id,
                &format!(
                    "Проект <code>{}</code> не найден в projects.yaml.",
                    escape_html(&slug)
                ),
                Some("HTML"),
                Some(msg.message_id),
            )
            .await;
        return Ok(());
    };
    project.chat_id = Some(msg.chat.id);
    let name = project.name.clone();
    let prefix = project.prefix.clone();
    save_projects(&cfg.hub_root, &projects)?;

    let _ = refresh_chat(client, &cfg.hub_root, &hub_store, &slug, msg.chat.id).await;

    let reply = format!(
        "Чат привязан к проекту <b>{}</b> (<code>#{}</code>). Команды: <code>/bug</code>, <code>/idea</code>, <code>/ux</code>, <code>#баг</code>, <code>#идея</code>, <code>/list</code>.",
        escape_html(&name),
        escape_html(&prefix)
    );
    let _ = client
        .send_message(msg.chat.id, &reply, Some("HTML"), Some(msg.message_id))
        .await;
    Ok(())
}

struct TriggerPayload<'a> {
    kind: TicketKind,
    cleaned_text: &'a str,
    own_media: &'a [MediaRef],
}

async fn create_ticket_from_trigger(
    client: &TelegramClient,
    store: &FeedbackStore,
    project: &ProjectConfig,
    ring: &mut MediaRing,
    msg: &Message,
    trigger: TriggerPayload<'_>,
) -> anyhow::Result<()> {
    let Some(sender) = &msg.from else {
        return Ok(());
    };

    let mut parent_entry: Option<(i64, String)> = None;
    let mut parts: Vec<String> = Vec::new();
    let mut collected: Vec<MediaRef> = Vec::new();
    let mut author_user = sender;

    if let Some(parent) = &msg.reply_to_message {
        let already_tracked = store
            .find_ticket_by_message(msg.chat.id, parent.message_id)?
            .is_some();
        if !already_tracked {
            if let Some(p_from) = &parent.from {
                if !p_from.is_bot {
                    author_user = p_from;
                }
            }
            let ptext = parent
                .text
                .as_deref()
                .or(parent.caption.as_deref())
                .unwrap_or("")
                .trim()
                .to_string();
            if !ptext.is_empty() {
                parts.push(format!("[Исходное сообщение]: {ptext}"));
            }
            parent_entry = Some((parent.message_id, ptext));
            if let Some(pgid) = &parent.media_group_id {
                collected.extend(ring.pop_album_siblings(msg.chat.id, pgid));
            }
            collected.extend(extract_media_refs(parent));
        }
    }

    if !trigger.cleaned_text.is_empty() {
        parts.push(trigger.cleaned_text.to_string());
    }
    if let Some(gid) = &msg.media_group_id {
        collected.extend(ring.pop_album_siblings(msg.chat.id, gid));
    }

    let mut seen_uids: HashSet<String> = HashSet::new();
    let mut deduped: Vec<MediaRef> = Vec::new();
    for item in collected
        .into_iter()
        .chain(trigger.own_media.iter().cloned())
    {
        if seen_uids.insert(item.file_unique_id.clone()) {
            deduped.push(item);
        }
    }

    let mut hasher = Sha256::new();
    hasher.update(author_user.id.to_string().as_bytes());
    let author_hash = format!("{:x}", hasher.finalize())[..12].to_string();
    let full_name = author_user.display_name();
    let author_label = match author_user.username.as_deref() {
        Some(uname) if !uname.trim().is_empty() => {
            format!("{full_name} (@{}, id: {})", uname.trim(), author_user.id)
        }
        _ => format!("{full_name} (id: {})", author_user.id),
    };

    let ticket = store.create_ticket(NewTicketInput {
        prefix: project.prefix.clone(),
        chat_id: msg.chat.id,
        trigger_message_id: msg.message_id,
        author_label,
        author_hash,
        author_tg_id: Some(author_user.id),
        author_username: author_user.username.clone(),
        kind: trigger.kind.as_str().to_string(),
        raw_text: parts.join("\n").trim().to_string(),
        parent_message: parent_entry,
    })?;

    if let Some(gid) = &msg.media_group_id {
        ring.register_album(msg.chat.id, gid.clone(), ticket.id.clone());
    }

    download_media_list(
        client,
        store,
        project,
        &ticket.id,
        msg.chat.id,
        msg.message_id,
        &deduped,
    )
    .await;

    let _ = client
        .set_message_reaction(msg.chat.id, msg.message_id, REACTION_ACCEPT)
        .await;
    write_queue_markdown(store, &project.name, &project.queue_md_path())?;
    Ok(())
}

async fn reply_list(
    client: &TelegramClient,
    store: &FeedbackStore,
    chat_id: i64,
    reply_to_message_id: i64,
) {
    let Ok(tickets) = store.list_tickets(Some(&OPEN_STATUSES), Some(chat_id)) else {
        return;
    };
    if tickets.is_empty() {
        let _ = client
            .send_message(
                chat_id,
                "Открытых багов и идей сейчас нет.",
                None,
                Some(reply_to_message_id),
            )
            .await;
        return;
    }
    let word = plural_ru(
        tickets.len(),
        "активный репорт",
        "активных репорта",
        "активных репортов",
    );
    let mut lines = vec![format!("Сейчас в очереди {} {word}:", tickets.len())];
    for t in tickets.iter().take(12) {
        let title = truncate_chars(&t.display_title(), 60);
        lines.push(format!(
            "• #{} [{}] — {title}",
            t.id,
            status_label_ru(&t.status)
        ));
    }
    let _ = client
        .send_message(chat_id, &lines.join("\n"), None, Some(reply_to_message_id))
        .await;
}

async fn reply_help(client: &TelegramClient, chat_id: i64, reply_to_message_id: i64) {
    let text = "Как передать баг или идею:\n\
• Добавь /bug (/баг, #баг), /idea (/идея, #идея) или /ux (#дизайн) в начало или конец сообщения — можно со скрином или видео.\n\
• Если уже скинул фото или ролик, просто отредактируй подпись или ответь реплаем с тегом #баг или /bug.\n\
• Команда /list покажет открытые репорты.";
    let _ = client
        .send_message(chat_id, text, None, Some(reply_to_message_id))
        .await;
}

fn migrate_chat_everywhere(
    cfg: &HubConfig,
    ring: &mut MediaRing,
    old_chat_id: i64,
    new_chat_id: i64,
) -> anyhow::Result<()> {
    ring.migrate_chat(old_chat_id, new_chat_id);
    if let Ok(hub_store) = HubStateStore::open(&cfg.hub_db_path()) {
        let _ = hub_store.migrate_chat(old_chat_id, new_chat_id);
    }
    let mut projects = load_projects(&cfg.hub_root)?;
    let mut changed = false;
    for proj in projects.projects.values_mut() {
        if proj.chat_id == Some(old_chat_id) {
            proj.chat_id = Some(new_chat_id);
            changed = true;
            if let Ok(store) = FeedbackStore::open(&proj.db_path()) {
                let _ = store.migrate_chat(old_chat_id, new_chat_id);
                let _ = write_queue_markdown(&store, &proj.name, &proj.queue_md_path());
            }
        }
    }
    if changed {
        save_projects(&cfg.hub_root, &projects)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::REACTION_ACCEPT;

    #[test]
    fn only_accept_reaction_is_eyes() {
        assert_eq!(REACTION_ACCEPT, "👀");
    }
}
