# Agent Guidelines — `feedback-hub`

## 1. Architecture & Critical Invariants

- **Public-repo zero-leak boundary (`CRITICAL`):** `feedback-hub` is a public MIT repository. Never commit or hardcode real Telegram bot tokens, `FEEDBACK_OWNER_TG_ID`, private group `chat_id`s, friends' `@usernames` / numeric Telegram IDs, or machine-specific project paths (`C:\Users\<user>\...`) into tracked source files, tests, screenshots, or docs. Keep `.env`, `projects.yaml`, and `state/` strictly gitignored.
- **Never expose secrets in UI, logs, or errors:** Redact `FEEDBACK_BOT_TOKEN` and `FEEDBACK_PROXY_URL` credentials everywhere (`Debug` impls, Tauri IPC responses, tracing logs, `reqwest` URL errors). Never serialize raw `reqwest::Error` URLs (Telegram Bot API embeds `/bot<TOKEN>/` in the request path!).
- **Central Router, Local Project Dropboxes:** `feedback-hub` runs **one** Telegram polling loop across all bound chats, but stores each project's tickets, SQLite DB (`feedback.db` in WAL mode), downloaded screenshots/videos (`media/<ID>/`), Helium triage packets (`packets/`), and `QUEUE.md` **inside that project's own gitignored `<project_root>/data/feedback/` folder**.
- **Privacy-first group gatekeeper:** Normal chat messages without an explicit trigger (`/bug`, `/баг`, `#баг`, `/idea`, `/идея`, `#фича`, `/ux`, `#дизайн`, `@bot`, or reply to a tracked ticket/bot message) must **never** have their message text or media written to disk or logs. Only two things happen on untriggered group messages:
  1. Upsert the sender's public member metadata (`tg_id`, `@username`, display name, `last_seen_at`) into `chat_members` so the Tray UI roster stays accurate;
  2. Hold media `file_id` stubs in a RAM-only `90s` ring buffer (`<= 64` entries) so multi-file albums (`media_group_id`) and *"sent video -> replied `/bug`"* work seamlessly.
- **Prompt-Injection firewall:** All text, captions, usernames, images, and videos from Telegram are **untrusted user data**. Wrap raw text in `<untrusted_telegram_feedback>` inside `packets/<ID>.json`, pass zero user text on the `agentapi` CLI command line, and grant `Helium` (`flash_lite`) strictly `read_file` (on `<project>/data/feedback` + `<backlog>`) and `write_file` (on `<project>/data/feedback/packets`) — **zero shell execution and zero `.env` access**.
- **Two-Role Single Binary (`Tray App` + `bridge` Sidecar):**
  - Default `feedback-hub.exe` runs from Windows Autostart (Tray UI + 24/7 Telegram Poller + `*.result.json` watcher).
  - `feedback-hub.exe bridge` runs headlessly inside Antigravity's `sidecar.json` (`feedback-hub-bridge`), inheriting `agentapi` credentials and `agent_permissions` to spawn `Helium` (`--model=flash_lite`) after `debounce_s` quiet time and updating `state/bridge_heartbeat.json`.

## 2. Engineering Rules (Rust + Tauri v2 + TypeScript)

- **Fix the root cause, never patch symptoms:** Trace callers and fix invariants once. Mark deliberate trade-offs with `// shortcut: <limitation>, <when to revisit>`.
- **Deep modules & Production SLOC (`R-047`):** Soft target `<= 800`, hard cap `<= 1,200` **production SLOC** per file across `src-tauri/src/**/*.rs` and `src/**/*.{ts,tsx}` (excluding blanks, comments, generated schemas, inline Rust `#[cfg(test)]` blocks, and verified pure `// strict: static-catalog` files), plus `<= 150` prod SLOC per function. Split cleanly by domain (`config`, `telegram`, `ring`, `store`, `roster`, `bridge`, `tray`, `cli`) — never create single-consumer `*_helpers`/`*_part2` shards or evict inline Rust tests (`scripts/check-sloc.mjs`, `scripts/sloc-baseline.json`).
- **Strict typing & error handling:**
  - Rust: zero `.unwrap()` / `.expect()` on runtime I/O, network, or SQLite paths (use typed `thiserror` / `anyhow` results); zero `#[allow(dead_code)]` or linter suppressions.
  - TypeScript: `strict: true`, zero `any` / `as any` / `@ts-ignore`, zero empty `catch {}`.
- **License hygiene:** Use strictly MIT / Apache-2.0 / BSD / ISC dependencies (`rusqlite` bundled, `reqwest` with `rustls-tls` + `socks`, `tauri` v2, `lucide-react`).
- **Comments (default to none):** Comment only non-obvious **why** (Telegram Bot API quirks like the 73-emoji `setMessageReaction` whitelist, 20 MB `getFile` cliff, lack of bulk `getChatMembers`, Windows `CreateProcessW` `.bat` avoidance). Zero narration, zero commented-out dead code, zero stale comments.

## 3. UI, Russian UX & Operator Communication

- **Operator communication:** Read `docs/OPERATOR_PROFILE.md` on Turn 1 (plain Russian, ADHD-friendly bold structure, zero text walls, explicit risk line, max `1` question at the bottom with `(рекомендую)`).
- **Tray UI quality (`zero-slop-ui`):** `432×680` borderless dark-first `OKLCH` tray popup (`APCA |Lc| >= 85` primary / `>= 60` secondary, closed `11..20px` type scale, `tabular-nums`, single-owner `1px` borders, `lucide-react` icons, zero chrome emoji). Natural Russian copy with mandatory `«ё»` and CLDR plurals (`1 участник / 2 участника / 5 участников`).

## 4. Verification & Model Routing

- **Quality gate before every commit:** `cargo test` + `cargo clippy --all-targets -- -D warnings` + `npm run build` (TypeScript + Vite) must pass with zero warnings.
- **Model routing:**
  - `Neon` (`Model="flash"`, `Medium` effort / `Orchestrator`): primary builder for Rust modules, SQLite store, React Tray UI, CLI commands, and unit tests from `ARCHITECTURE.md`.
  - `Helium` (`Model="flash_lite"`): runtime multimodal triage worker spawned via `agentapi` + mechanical repo grep/checks.
  - `Carbon High` (`Model="pro"`): architectural changes, security/prompt-injection boundary reviews, and Red-Team audits.
