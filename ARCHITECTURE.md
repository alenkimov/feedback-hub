# Architecture & Implementation Blueprint — `feedback-hub`

> Complete technical specification for building `feedback-hub`: a single lightweight Rust + Tauri v2 Windows System Tray daemon & CLI that routes Telegram feedback (text, multi-file albums, screenshots, and `.mp4` videos) from separate project group chats into each project's local `<project>/data/feedback/` folder with on-the-fly `Helium` (`flash_lite`) multimodal triage.

---

## 1. System Topology (Two Roles, One Binary `feedback-hub.exe`)

```mermaid
flowchart LR
    TG1["TG Chat A (HomeMusic + friends)"] --> TP["feedback-hub.exe (Windows Tray + Poller)<br/>Autostart · 24/7 · ~15 MB RAM"]
    TG2["TG Chat B (Project 2 + friends)"] --> TP
    TP -->|"SQLite WAL + media/ + packets/*.json"| DB1["<Project A>/data/feedback/"]
    TP -->|"SQLite WAL + media/ + packets/*.json"| DB2["<Project B>/data/feedback/"]
    BR["feedback-hub.exe bridge<br/>(Antigravity Sidecar · agent_permissions)"] -->|"polls pending_triage -> spawns Helium"| DB1
    BR -->|"polls pending_triage -> spawns Helium"| DB2
    DB1 -->|"packets/*.result.json"| TP
    DB2 -->|"packets/*.result.json"| TP
```

### Why Two Cooperating Processes from the Same `.exe`?
1. **Tray App (`feedback-hub.exe`, launched at Windows login via `tauri-plugin-autostart`):**
   - Keeps the tray icon and Telegram bot online **24/7 even when Antigravity IDE/App is closed**.
   - Captures 100% of triggered reports, albums, screenshots, `.mp4` videos, chat avatars, and member rosters into SQLite immediately and reacts `👀` (no other reactions are set or overwritten later).
   - Watches `<project>/data/feedback/packets/*.result.json` every `2s` and sends `Helium`'s compact 3-line HTML summary reply back to Telegram (so `Helium` never touches `FEEDBACK_BOT_TOKEN`!).
2. **Helium Bridge (`feedback-hub.exe bridge`, launched by `~/.gemini/config/sidecars/feedback-hub-bridge/sidecar.json`):**
   - Runs inside Antigravity's sidecar environment, automatically inheriting `ANTIGRAVITY_LS_ADDRESS`, `ANTIGRAVITY_CSRF_TOKEN`, and pre-approved `agent_permissions` (`read_file` / `write_file`).
   - Writes `state/bridge_heartbeat.json` every `5s` (`{"pid": ..., "updated_at": "...", "daily_count": ...}`) so the Tray UI displays live status: **`🟢 Helium активен`** vs **`🟡 Ждёт запуска Antigravity`**.
   - Resolves `language_server.exe` directly (`%LOCALAPPDATA%\Programs\antigravity\resources\bin\language_server.exe agentapi new-conversation --model=flash_lite ...`) via `tokio::process::Command` — **never through `cmd.exe /c agentapi.bat`**, preventing Windows batch newline/quote mangling.

---

## 2. Repository Layout

```text
feedback-hub/
├── AGENTS.md
├── ARCHITECTURE.md
├── README.md
├── LICENSE
├── .gitignore
├── .env.example
├── projects.example.yaml
├── docs/
│   └── OPERATOR_PROFILE.md
├── skills/
│   └── feedback-inbox/
│       └── SKILL.md          # Portable skill (installed to ~/.agents/skills/feedback-inbox/)
├── scripts/
│   └── setup.ps1             # 1-command bootstrap for a new Windows PC
├── package.json              # React 19 + TypeScript + Vite + Tailwind v4 + lucide-react
├── index.html
├── src/                      # Tray popup frontend (432x680 borderless dark UI)
│   ├── main.tsx
│   ├── App.tsx               # Header + project cards + chat avatar + roster + tickets
│   ├── types.ts
│   └── index.css             # OKLCH tokens (@layer theme / components)
└── src-tauri/
    ├── Cargo.toml
    ├── build.rs
    ├── tauri.conf.json
    └── src/
        ├── main.rs           # Dispatches CLI (`clap`) vs Tauri Tray GUI
        ├── lib.rs            # Tauri builder, tray icon, single-instance, IPC commands
        ├── config.rs         # .env + projects.yaml loader/writer + context path resolution + sidecar.json sync
        ├── context.rs        # Tiered Zero-Bloat Context: FEEDBACK_CONTEXT.md Lorebook parser + Zero-LLM backlog digest
        ├── telegram.rs       # Typed Bot API client via reqwest (never leaks token in errors!)
        ├── ring.rs           # 90s RAM-only MediaRing (<= 64 stubs) + 120s active_albums
        ├── store.rs          # Per-project rusqlite WAL store + v1->v2->v3 (FTS5 BM25) migrations + QUEUE.md
        ├── roster.rs         # Chat avatar + getChatAdministrators + passive chat_members cache
        ├── poller.rs         # 24/7 getUpdates router (/bind, triggers, >20MB video fallback, result watcher)
        ├── bridge.rs         # Headless Helium dispatcher (`Semaphore(1)`, daily quota, tiered packet, heartbeat)
        └── cli.rs            # `queue`, `act`, `add-project`, `triage-now`, `install-skill`
```

---

## 3. Exact Rust & Frontend Stack (Proven on This Machine)

- **Rust (`edition = "2021"` or `"2024"`, `cargo 1.100+`):**
  - `tauri = { version = "2", features = ["tray-icon", "image-png"] }`
  - `tauri-plugin-autostart = "2"`
  - `tauri-plugin-single-instance = "2"`
  - `tauri-plugin-opener = "2"`
  - `clap = { version = "4.5", features = ["derive"] }`
  - `tokio = { version = "1", features = ["rt-multi-thread", "macros", "time", "sync", "process", "fs"] }`
  - `reqwest = { version = "0.12", default-features = false, features = ["rustls-tls", "json", "socks"] }`
  - `rusqlite = { version = "0.32", features = ["bundled"] }`
  - `serde = { version = "1", features = ["derive"] }`, `serde_json = "1"`, `serde_yaml = "0.9"`
  - `chrono = { version = "0.4", features = ["serde"] }`, `sha2 = "0.10"`, `base64 = "0.22"`, `regex = "1"`, `thiserror = "2"`, `anyhow = "1"`, `tracing = "0.1"`, `tracing-subscriber = { version = "0.3", features = ["env-filter"] }`
- **Frontend (`package.json`):** React 19, TypeScript, Vite, `@tailwindcss/vite` v4, `@tauri-apps/api` v2, `lucide-react`.

---

## 4. Storage Schema, Full Author Attribution & Lossless `HomeMusic` Migration

### 4.1 Central State (`feedback-hub/state/`, gitignored)
- `state/hub.db` (or `state/offset.json` + `state/bridge_heartbeat.json`):
  - `update_offset` (global Telegram `getUpdates` offset for the single bot token);
  - `daily_triage_day` & `daily_triage_count` (global daily Helium budget across all projects, default `50/day`);
  - `chats(chat_id INTEGER PRIMARY KEY, project_slug TEXT, title TEXT, kind TEXT, member_count INTEGER, avatar_rel_path TEXT, photo_unique_id TEXT, updated_at TEXT)`;
  - `chat_members(chat_id INTEGER, tg_id INTEGER, username TEXT, full_name TEXT, role TEXT, avatar_rel_path TEXT, last_seen_at TEXT, PRIMARY KEY (chat_id, tg_id))`;
  - `state/avatars/chat_<chat_id>.jpg` & `state/avatars/user_<tg_id>.jpg` (cached `<= 160px` thumbnails served to Tray UI as base64 data URIs or safe local bytes).

### 4.2 Per-Project Store (`<project_root>/data/feedback/feedback.db` + `QUEUE.md`)
Must open existing `HomeMusic/data/feedback/feedback.db` (`28` live tickets `F-001..F-028`!) **without losing a single row**:
- Keep existing columns (`id`, `chat_id`, `trigger_message_id`, `author_label`, `author_hash`, `kind`, `status`, `raw_text`, `ai_title`, `ai_summary_ru`, `ai_area`, `ai_media_notes_ru`, `ai_duplicate_of`, `triage_attempts`, `triage_inflight`, `created_at`, `updated_at`, `triaged_at`, `resolution_note`) + existing tables `meta`, `ticket_messages`, `attachments`.
- Run idempotent migrations on open (`PRAGMA table_info(tickets)` + `tickets_fts`):
  - v1 -> v2: add `author_tg_id INTEGER` (nullable for legacy v1 rows `F-001..F-028`) and `author_username TEXT` (e.g. `"@nick"` or `None`);
  - v2 -> v3: create `tickets_fts USING fts5(ticket_id UNINDEXED, content, tokenize='unicode61')` and backfill existing non-trashed tickets for BM25 similarity lookup (`find_related_tickets`).
- **New Ticket IDs:** Use `<PREFIX>-001` (e.g. `HM-029` when continuing `HomeMusic` from `next_seq = 29`, `P2-001` in Project 2), while accepting both `F-001` and `HM-029` in `act` / `queue`!
- **Full Attribution in `QUEUE.md` & Tray UI (per Operator requirement):**
  - When a ticket is created by replying `/bug` or `/idea` to another friend's untracked message (`parent`), credit **`parent.from` as the author** (unless `parent.from` is a bot, in which case credit `msg.from`) so forwarding/tagging a friend's idea preserves the real author's `@username` and `tg_id`.
  - Format every ticket header in `QUEUE.md` with explicit author identity:
    `- **HM-029** · Идея · Плеер · Автор: Иван (@ivan_dev, id: 41829301) · Плавные переходы между треками`
  - Legacy rows without `author_tg_id` fall back gracefully to `author_label`.

### 4.3 Tiered Zero-Bloat Context (`context.rs` + `bridge.rs`)

Each `packets/<ID>.json` is self-contained for single-ticket Helium triage (eliminating extra `read_file` calls on full `BACKLOG.md`):
- `project_context` (`<= 1 800` chars): base sections from `docs/FEEDBACK_CONTEXT.md` (or `FEEDBACK_CONTEXT.md` / `llms.txt`), scrubbed via `scrub_sensitive`.
- `topic_snippets` (`<= 2` items, `<= 600` chars each): mini-Lorebook sections (`## [tag1, tag2]` / `### [tag1, tag2]`) ranked by trigger hits against `ticket.kind` and `ticket.raw_text`.
- `backlog_digest` (`<= 2 500` chars): Zero-LLM compression of `BACKLOG.md` giving priority (`<= 1 100` chars, or more when normal backlog is short) to graveyard/anti-goal headings (`кладбищ`, `graveyard`, `отклон`, `rejected`, `не делаем`, `anti-goals`).
- `related_tickets`: up to `6` FTS5/BM25 matches (`match_source: "fts5"`) supplemented with up to `5` recent open tickets (`match_source: "recent"`), falling back to recent open tickets when `raw_text` is empty or yields no FTS5 hits.

---

## 5. Telegram Bot API Mechanics (All Edge Cases Solved)

1. **Owner-Locked Chat Binding (`/bind <slug>` & `/whoami`):**
   - `/whoami` in private chat replies with the caller's numeric Telegram `user.id` so the owner can paste `FEEDBACK_OWNER_TG_ID=<id>` into `.env` on first setup.
   - `/bind <slug>` in a group/supergroup checks:
     1) `msg.from.id == config.owner_tg_id` (if `owner_tg_id` is unset or doesn't match -> silently ignore!);
     2) `<slug>` exists in `projects.yaml`;
     3) Binds `chat_id -> slug` in `projects.yaml`, fetches `getChat` (title + group photo) + `getChatMemberCount` + `getChatAdministrators` immediately, and replies: *«Чат привязан к проекту **{name}** (`#{prefix}`). Команды: `/bug`, `/idea`, `/ux`, `#баг`, `#идея`, `/list`.»*
   - Unbound chats & random DMs consume **0 tokens and 0 disk writes**.
2. **Group Avatar & Member Roster (`roster.rs` — Honest Bot API Solution):**
   - Telegram Bot API has **no** bulk `getChatMembers` endpoint for silent non-admin members. Combine 3 official signals:
     1. On startup / `/bind` / every `30 min`: call `getChat(chat_id)` (downloads `photo.small_file_id` when `small_file_unique_id` changes), `getChatMemberCount(chat_id)` (exact total `N`), and `getChatAdministrators(chat_id)` (upserts creator & all admins with `role = "creator" | "admin"`).
     2. On `chat_member` / `new_chat_members` / `left_chat_member` updates: add or remove members immediately.
     3. On **any** incoming message in a bound group (even untriggered chat): upsert `{tg_id, @username, full_name, last_seen_at}` into `chat_members` (fetching `getUserProfilePhotos(user_id, limit=1)` once if no cached avatar exists), and **immediately drop the message text**.
   - In the Tray UI, display: **`Участники · {known_count} из {member_count}`** (with avatar, name, `@username`, and `id: <tg_id>`).
3. **Trigger Grammar (Start, Middle, or End of Text/Caption + Edits + Replies + Albums):**
   - Allowed updates: `["message", "edited_message", "my_chat_member", "chat_member"]`.
   - Commands & hashtags anywhere on whitespace boundaries (never inside URLs `https://.../bug`, and **no** typo `/bag`):
     - Bug: `/bug`, `/баг`, `/ошибка`, `#bug`, `#баг`, `#ошибка`, or `@<bot_username>`
     - Idea: `/idea`, `/feature`, `/идея`, `/фича`, `#idea`, `#feature`, `#идея`, `#фича`
     - UX: `/ux`, `/ui`, `/дизайн`, `#ux`, `#ui`, `#дизайн`
     - Utility: `/list`, `/help`
   - Album assembly (`90s` RAM `MediaRing` + `120s` `active_albums`), reply-to-untracked-media/album sweep, reply-to-ticket follow-up threading, and `> 20 MB` video preview + hint fallback work identically to the battle-tested `HomeMusic` flow.
4. **Validated Bot API Reaction (`setMessageReaction`):**
   - Strictly uses a single reaction `👀` (`REACTION_ACCEPT`) from Telegram's 73-emoji whitelist, applied only when accepting a new ticket or follow-up reply (`act` status updates and trash/restore do not set or overwrite message reactions).

---

## 6. Windows Tray Popup UI Specification (`432×680`, `zero-slop-ui`)

- **Behavior:** Left-click on tray icon toggles popup anchored near Windows tray; losing focus hides popup; right-click native tray menu offers `Открыть панель`, `Обновить чаты`, `Автозапуск с Windows`, `Выход`.
- **Visual Hierarchy (`OKLCH` dark theme `#141416`, `13px` baseline, `tabular-nums`, `lucide-react`):**
  1. **Top Status Strip (`48px`):** Bot `@username` + Telegram status dot + `Helium Bridge` pill (`🟢 Helium` / `🟡 Ждёт AGY`) + daily quota `28 / 50` + Refresh/Settings buttons.
  2. **Project Selector / Cards:** For each project in `projects.yaml`:
     - Project title, `#PREFIX` badge, open tickets counter (`Готово: 28`), button to open `QUEUE.md` / project folder.
     - **Linked Telegram Chat Header:** `36px` circular group avatar (or clean initials fallback), group title, `chat_id`, and member pill **`Участники: 6 / 7`** (click expands the member list showing `24px` user avatar, name, `@username`, `id: 123456`, role).
     - **Recent Open Tickets (`<= 6` visible + scroll/expand):** `#ID`, kind badge (`Баг` / `Идея` / `UX`), AI title/summary, **author chip (`@username · id`)**, and attachment count.
  3. **Add Project Drawer / Form:** Pick folder, slug, `#PREFIX`, `BACKLOG.md` path → writes `projects.yaml`, ensures `data/feedback/` is in target `.gitignore`, and updates `~/.gemini/config/sidecars/feedback-hub-bridge/sidecar.json` `agent_permissions`!

---

## 7. CLI Subcommands (`feedback-hub.exe <cmd>`)

- *(no args)* or `tray`: starts the single-instance Windows Tray GUI + 24/7 Telegram Poller.
- `bridge`: runs headless Antigravity Sidecar loop dispatching `pending_triage` packets to `Helium` (`flash_lite`).
- `queue [--project <slug> | --cwd <dir>] [--status all|ready|pending_triage|needs_info|in_progress] [--json]`: auto-detects project from `--cwd` (current working directory!) when `--project` is omitted, refreshes `QUEUE.md`, and prints open tickets with full author `@username` + `tg_id`.
- `act <ticket_id> <in_progress|ask|done|reject> [--project <slug>] [--note TEXT] [--version VER] [--reply]`: finds the project owning `<ticket_id>`, updates SQLite + `QUEUE.md`, and optionally sends a reply to the author's message (without changing Telegram reactions).
- `add-project <slug> --name NAME --prefix PFX --path DIR [--backlog REL_PATH] [--context REL_PATH] [--areas CSV] [--chat-id ID]`: registers project in `projects.yaml`, verifies `.gitignore` contains `data/feedback`, and syncs `sidecar.json` permissions. Auto-resolves `docs/FEEDBACK_CONTEXT.md`, `FEEDBACK_CONTEXT.md`, or `llms.txt` when `--context` is omitted.
- `install-skill`: copies `skills/feedback-inbox/SKILL.md` to `~/.agents/skills/feedback-inbox/SKILL.md` and writes `~/.gemini/config/sidecars/feedback-hub-bridge/sidecar.json`.

---

## 8. Zero-Downtime Cutover Checklist (From `HomeMusic` Python Bot to `feedback-hub`)

Execute **only after** `cargo test`, `npm run build`, and `cargo build --release` succeed:
1. Copy `FEEDBACK_BOT_TOKEN` (and `FEEDBACK_PROXY_URL` if set) from the existing project `.env` into `feedback-hub/.env` (never print the token!).
2. Run `feedback-hub.exe add-project homemusic --name "HomeMusic" --prefix "HM" --path "<PATH_TO_HOMEMUSIC>" --backlog "docs/BACKLOG.md" --areas "player,karaoke,library,search,offline,tidy,server,other"` (reading the existing `locked_chat_id` from `<PATH_TO_HOMEMUSIC>/data/feedback/feedback.db` `meta` table automatically via `--import-locked-chat` or `--chat-id <LOCKED_CHAT_ID>`).
3. Verify `feedback-hub.exe queue --project homemusic` reads all `28+` existing tickets (`F-001..F-028`) from `<PATH_TO_HOMEMUSIC>/data/feedback/feedback.db` cleanly.
4. Run `feedback-hub.exe install-skill` (creates `feedback-hub-bridge` sidecar & global `feedback-inbox` skill).
5. Ask the operator to toggle **OFF** old `HomeMusic Feedback Bot` and toggle **ON** `Feedback Hub Bridge` in `[Open Automations Dashboard](sidecar://dashboard)`, then launch `feedback-hub.exe` (Tray icon appears immediately, zero `TelegramConflictError`!).
