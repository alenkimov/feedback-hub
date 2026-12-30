use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Redacted wrapper around Telegram bot token so Debug/logs never leak secrets.
#[derive(Clone, PartialEq, Eq)]
pub struct BotToken(String);

impl BotToken {
    pub fn new(raw: impl Into<String>) -> Option<Self> {
        let trimmed = raw.into().trim().to_string();
        if trimmed.is_empty() {
            None
        } else {
            Some(Self(trimmed))
        }
    }

    pub fn expose(&self) -> &str {
        &self.0
    }

    pub fn is_plausible(&self) -> bool {
        static TOKEN_RX: OnceLock<Regex> = OnceLock::new();
        let rx = TOKEN_RX.get_or_init(|| {
            Regex::new(r"^\d{6,15}:[A-Za-z0-9_-]{20,}$").unwrap_or_else(|_| unreachable!())
        });
        rx.is_match(&self.0)
    }
}

impl fmt::Debug for BotToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[REDACTED_BOT_TOKEN]")
    }
}

/// Redacted wrapper around optional proxy URL (may embed user:pass credentials).
#[derive(Clone, PartialEq, Eq)]
pub struct ProxyUrl(String);

impl ProxyUrl {
    pub fn new(raw: impl Into<String>) -> Option<Self> {
        let trimmed = raw.into().trim().to_string();
        if trimmed.is_empty() {
            None
        } else {
            Some(Self(trimmed))
        }
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for ProxyUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[REDACTED_PROXY_URL]")
    }
}

/// Scrub Telegram tokens, API keys, proxy credentials, and local user paths before logging or writing packets.
pub fn scrub_sensitive(text: &str) -> String {
    static TOKEN_RX: OnceLock<Regex> = OnceLock::new();
    static KEY_RX: OnceLock<Regex> = OnceLock::new();
    static PROXY_CRED_RX: OnceLock<Regex> = OnceLock::new();
    static PATH_RX: OnceLock<Regex> = OnceLock::new();

    let token_rx = TOKEN_RX.get_or_init(|| {
        Regex::new(r"(?:/bot|\b)\d{6,15}:[A-Za-z0-9_-]{20,}\b").unwrap_or_else(|_| unreachable!())
    });
    let key_rx = KEY_RX.get_or_init(|| {
        Regex::new(r"\b(?:sk-|sl_sk_|ghp_)[A-Za-z0-9_-]{16,}\b").unwrap_or_else(|_| unreachable!())
    });
    let proxy_rx = PROXY_CRED_RX
        .get_or_init(|| Regex::new(r"://[^/\s@]+:[^/\s@]+@").unwrap_or_else(|_| unreachable!()));
    let path_rx = PATH_RX.get_or_init(|| {
        Regex::new(r#"(?:[A-Za-z]:(?:\\|/)Users(?:\\|/)|/Users/)[^\s"'<>]+"#)
            .unwrap_or_else(|_| unreachable!())
    });

    let s1 = token_rx.replace_all(text, "[REDACTED_TOKEN]");
    let s2 = key_rx.replace_all(&s1, "[REDACTED_KEY]");
    let s3 = proxy_rx.replace_all(&s2, "://[REDACTED_CREDS]@");
    path_rx.replace_all(&s3, "[LOCAL_PATH]").into_owned()
}

#[derive(Debug, Clone)]
pub struct HubConfig {
    pub hub_root: PathBuf,
    pub bot_token: Option<BotToken>,
    pub owner_tg_id: Option<i64>,
    pub proxy_url: Option<ProxyUrl>,
    pub debounce_s: u64,
    pub ring_ttl_s: u64,
    pub daily_triage_limit: u32,
    pub agentapi_bin: Option<PathBuf>,
    pub releases_url: Option<String>,
}

impl HubConfig {
    pub fn state_dir(&self) -> PathBuf {
        self.hub_root.join("state")
    }

    pub fn hub_db_path(&self) -> PathBuf {
        self.state_dir().join("hub.db")
    }

    pub fn avatars_dir(&self) -> PathBuf {
        self.state_dir().join("avatars")
    }

    pub fn heartbeat_path(&self) -> PathBuf {
        self.state_dir().join("bridge_heartbeat.json")
    }

    pub fn projects_yaml_path(&self) -> PathBuf {
        self.hub_root.join("projects.yaml")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectConfig {
    pub name: String,
    pub prefix: String,
    pub root_path: String,
    #[serde(default = "default_backlog_rel")]
    pub backlog_rel_path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_rel_path: Option<String>,
    #[serde(default)]
    pub chat_id: Option<i64>,
    #[serde(default = "default_areas")]
    pub areas: Vec<String>,
}

fn default_backlog_rel() -> String {
    "docs/BACKLOG.md".to_string()
}

pub fn default_areas() -> Vec<String> {
    vec![
        "ui".to_string(),
        "api".to_string(),
        "core".to_string(),
        "infra".to_string(),
        "other".to_string(),
    ]
}

impl ProjectConfig {
    pub fn root_dir(&self) -> PathBuf {
        PathBuf::from(&self.root_path)
    }

    pub fn feedback_dir(&self) -> PathBuf {
        self.root_dir().join("data").join("feedback")
    }

    pub fn db_path(&self) -> PathBuf {
        self.feedback_dir().join("feedback.db")
    }

    pub fn queue_md_path(&self) -> PathBuf {
        self.feedback_dir().join("QUEUE.md")
    }

    pub fn packets_dir(&self) -> PathBuf {
        self.feedback_dir().join("packets")
    }

    pub fn media_dir(&self) -> PathBuf {
        self.feedback_dir().join("media")
    }

    pub fn backlog_path(&self) -> PathBuf {
        let rel = Path::new(&self.backlog_rel_path);
        if rel.is_absolute() {
            rel.to_path_buf()
        } else {
            self.root_dir().join(rel)
        }
    }

    pub fn resolve_context_path(&self) -> Option<PathBuf> {
        if let Some(raw) = self
            .context_rel_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let rel = Path::new(raw);
            let candidate = if rel.is_absolute() {
                rel.to_path_buf()
            } else {
                self.root_dir().join(rel)
            };
            if candidate.is_file() {
                return Some(candidate);
            }
        }
        for rel in [
            "docs/FEEDBACK_CONTEXT.md",
            "FEEDBACK_CONTEXT.md",
            "llms.txt",
        ] {
            let candidate = self.root_dir().join(rel);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
        None
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProjectsFile {
    #[serde(default)]
    pub projects: BTreeMap<String, ProjectConfig>,
}

impl ProjectsFile {
    pub fn find_by_chat_id(&self, chat_id: i64) -> Option<(&str, &ProjectConfig)> {
        self.projects
            .iter()
            .find(|(_, cfg)| cfg.chat_id == Some(chat_id))
            .map(|(slug, cfg)| (slug.as_str(), cfg))
    }

    pub fn find_by_cwd(&self, cwd: &Path) -> Option<(&str, &ProjectConfig)> {
        let norm_cwd = normalize_path_key(cwd);
        self.projects
            .iter()
            .filter_map(|(slug, cfg)| {
                let norm_root = normalize_path_key(&cfg.root_dir());
                if norm_cwd == norm_root
                    || norm_cwd.starts_with(&format!("{norm_root}/"))
                    || norm_root.starts_with(&format!("{norm_cwd}/"))
                {
                    Some((norm_root.len(), slug.as_str(), cfg))
                } else {
                    None
                }
            })
            .max_by_key(|(len, _, _)| *len)
            .map(|(_, slug, cfg)| (slug, cfg))
    }
}

/// Canonicalize when possible and normalize path separators to POSIX `/` without `\\?\`.
pub fn to_posix_path(path: &Path) -> String {
    let canonical = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let s = canonical.to_string_lossy().replace('\\', "/");
    s.strip_prefix("//?/").unwrap_or(&s).to_string()
}

fn normalize_path_key(p: &Path) -> String {
    let posix = to_posix_path(p);
    let trimmed = posix.trim_end_matches('/');
    if cfg!(windows) {
        trimmed.to_lowercase()
    } else {
        trimmed.to_string()
    }
}

/// Resolve the feedback-hub repository/installation root regardless of current working directory.
pub fn resolve_hub_root() -> PathBuf {
    if let Ok(env_home) = std::env::var("FEEDBACK_HUB_HOME") {
        let trimmed = env_home.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }

    if let Ok(exe) = std::env::current_exe() {
        for ancestor in exe.ancestors().skip(1).take(6) {
            if ancestor.join("projects.yaml").is_file()
                || ancestor.join(".env").is_file()
                || ancestor.join("projects.example.yaml").is_file()
            {
                return ancestor.to_path_buf();
            }
        }
    }

    if let Ok(cwd) = std::env::current_dir() {
        if cwd.join("projects.yaml").is_file() || cwd.join("projects.example.yaml").is_file() {
            return cwd;
        }
    }

    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn load_dotenv_map(hub_root: &Path) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for filename in [".env", ".env.dev"] {
        let path = hub_root.join(filename);
        let Ok(content) = fs::read_to_string(&path) else {
            continue;
        };
        for raw_line in content.lines() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((raw_k, raw_v)) = line.split_once('=') else {
                continue;
            };
            let key = raw_k
                .trim()
                .strip_prefix("export ")
                .unwrap_or(raw_k.trim())
                .trim();
            if key.is_empty() || map.contains_key(key) {
                continue;
            }
            let mut val = raw_v.trim().to_string();
            if val.len() >= 2
                && ((val.starts_with('"') && val.ends_with('"'))
                    || (val.starts_with('\'') && val.ends_with('\'')))
            {
                val = val[1..val.len() - 1].to_string();
            }
            map.insert(key.to_string(), val);
        }
    }
    map
}

pub fn load_hub_config(hub_root: &Path) -> HubConfig {
    let dotenv = load_dotenv_map(hub_root);
    let get = |key: &str| -> String {
        std::env::var(key)
            .ok()
            .filter(|v| !v.trim().is_empty())
            .or_else(|| dotenv.get(key).cloned())
            .unwrap_or_default()
            .trim()
            .to_string()
    };

    let bot_token = BotToken::new(get("FEEDBACK_BOT_TOKEN"));
    let owner_tg_id = get("FEEDBACK_OWNER_TG_ID").parse::<i64>().ok();
    let proxy_url = ProxyUrl::new(get("FEEDBACK_PROXY_URL"));
    let debounce_s = get("FEEDBACK_DEBOUNCE_S")
        .parse::<u64>()
        .ok()
        .filter(|&v| v > 0)
        .unwrap_or(120);
    let ring_ttl_s = get("FEEDBACK_RING_TTL_S")
        .parse::<u64>()
        .ok()
        .filter(|&v| v > 0)
        .unwrap_or(90);
    let daily_triage_limit = get("FEEDBACK_DAILY_TRIAGE_LIMIT")
        .parse::<u32>()
        .ok()
        .filter(|&v| v > 0)
        .unwrap_or(50);

    let agentapi_override = get("FEEDBACK_AGENTAPI_BIN");
    let agentapi_bin = if !agentapi_override.is_empty() {
        Some(PathBuf::from(agentapi_override))
    } else {
        discover_language_server_exe()
    };

    let releases_url = {
        let raw = get("FEEDBACK_RELEASES_URL");
        if raw.is_empty() {
            None
        } else {
            Some(raw)
        }
    };

    HubConfig {
        hub_root: hub_root.to_path_buf(),
        bot_token,
        owner_tg_id,
        proxy_url,
        debounce_s,
        ring_ttl_s,
        daily_triage_limit,
        agentapi_bin,
        releases_url,
    }
}

/// Prefer language_server.exe directly over agentapi.bat to prevent Windows batch quote/newline mangling.
pub fn discover_language_server_exe() -> Option<PathBuf> {
    if let Ok(local_app) = std::env::var("LOCALAPPDATA") {
        let candidate = PathBuf::from(local_app)
            .join("Programs")
            .join("antigravity")
            .join("resources")
            .join("bin")
            .join("language_server.exe");
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

pub fn load_projects(hub_root: &Path) -> Result<ProjectsFile> {
    let path = hub_root.join("projects.yaml");
    if !path.is_file() {
        return Ok(ProjectsFile::default());
    }
    let text =
        fs::read_to_string(&path).with_context(|| format!("Failed to read {}", path.display()))?;
    if text.trim().is_empty() {
        return Ok(ProjectsFile::default());
    }
    let parsed: ProjectsFile = serde_yaml::from_str(&text)
        .with_context(|| format!("Invalid YAML in {}", path.display()))?;
    Ok(parsed)
}

pub fn save_projects(hub_root: &Path, projects: &ProjectsFile) -> Result<()> {
    let path = hub_root.join("projects.yaml");
    let tmp = hub_root.join("projects.yaml.tmp");
    let yaml = serde_yaml::to_string(projects).context("Failed to serialize projects.yaml")?;
    let header = "# Local project registry (gitignored). Managed by feedback-hub.\n";
    fs::write(&tmp, format!("{header}{yaml}"))
        .with_context(|| format!("Failed to write {}", tmp.display()))?;
    fs::rename(&tmp, &path).with_context(|| format!("Failed to replace {}", path.display()))?;
    Ok(())
}

pub fn ensure_gitignore_has_feedback(project_root: &Path) -> Result<bool> {
    let gitignore_path = project_root.join(".gitignore");
    let existing = if gitignore_path.is_file() {
        fs::read_to_string(&gitignore_path)
            .with_context(|| format!("Failed to read {}", gitignore_path.display()))?
    } else {
        String::new()
    };

    let already_ignored = existing.lines().any(|line| {
        let trimmed = line.trim();
        trimmed == "data/feedback"
            || trimmed == "data/feedback/"
            || trimmed == "/data/feedback"
            || trimmed == "/data/feedback/"
            || trimmed == "data/"
            || trimmed == "/data/"
    });

    if already_ignored {
        return Ok(false);
    }

    let mut updated = existing;
    if !updated.is_empty() && !updated.ends_with('\n') {
        updated.push('\n');
    }
    updated.push_str("\n# Local Telegram feedback queue (feedback-hub)\ndata/feedback/\n");
    fs::write(&gitignore_path, updated)
        .with_context(|| format!("Failed to update {}", gitignore_path.display()))?;
    Ok(true)
}

pub fn user_home_dir() -> Result<PathBuf> {
    if let Ok(profile) = std::env::var("USERPROFILE") {
        if !profile.trim().is_empty() {
            return Ok(PathBuf::from(profile));
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        if !home.trim().is_empty() {
            return Ok(PathBuf::from(home));
        }
    }
    anyhow::bail!("Could not determine user home directory (USERPROFILE/HOME unset)")
}

#[derive(Debug, Serialize)]
struct SidecarConfig {
    command: String,
    args: Vec<String>,
    restart_policy: String,
    display_name: String,
    description: String,
    agent_permissions: SidecarPermissions,
}

#[derive(Debug, Serialize)]
struct SidecarPermissions {
    access_grants: Vec<String>,
}

/// Sync `~/.gemini/config/sidecars/feedback-hub-bridge/sidecar.json` with read/write grants for all projects.
pub fn sync_sidecar_json(hub_root: &Path, projects: &ProjectsFile) -> Result<PathBuf> {
    let home = user_home_dir()?;
    let sidecar_dir = home
        .join(".gemini")
        .join("config")
        .join("sidecars")
        .join("feedback-hub-bridge");
    fs::create_dir_all(&sidecar_dir)
        .with_context(|| format!("Failed to create {}", sidecar_dir.display()))?;

    let release_exe = hub_root
        .join("src-tauri")
        .join("target")
        .join("release")
        .join(if cfg!(windows) {
            "feedback-hub.exe"
        } else {
            "feedback-hub"
        });
    let exe_path = if release_exe.is_file() {
        release_exe
    } else {
        std::env::current_exe().unwrap_or(release_exe)
    };

    let mut grants = Vec::new();
    for cfg in projects.projects.values() {
        grants.push(format!("read_file({})", to_posix_path(&cfg.feedback_dir())));
        grants.push(format!("read_file({})", to_posix_path(&cfg.backlog_path())));
        grants.push(format!("write_file({})", to_posix_path(&cfg.packets_dir())));
    }

    let payload = SidecarConfig {
        command: to_posix_path(&exe_path),
        args: vec!["bridge".to_string()],
        restart_policy: "always".to_string(),
        display_name: "Feedback Hub Bridge".to_string(),
        description: "Мультипроектный мост Feedback Hub: запускает мультимодальный разбор багов, скриншотов и видео на Helium (flash_lite) после паузы тишины."
            .to_string(),
        agent_permissions: SidecarPermissions {
            access_grants: grants,
        },
    };

    let sidecar_path = sidecar_dir.join("sidecar.json");
    let json = serde_json::to_string_pretty(&payload)?;
    fs::write(&sidecar_path, format!("{json}\n"))
        .with_context(|| format!("Failed to write {}", sidecar_path.display()))?;
    Ok(sidecar_path)
}

pub fn install_global_skill(hub_root: &Path) -> Result<(PathBuf, PathBuf)> {
    let home = user_home_dir()?;
    let skill_src = hub_root
        .join("skills")
        .join("feedback-inbox")
        .join("SKILL.md");
    let skill_dst_dir = home.join(".agents").join("skills").join("feedback-inbox");
    fs::create_dir_all(&skill_dst_dir)
        .with_context(|| format!("Failed to create {}", skill_dst_dir.display()))?;
    let skill_dst = skill_dst_dir.join("SKILL.md");
    fs::copy(&skill_src, &skill_dst).with_context(|| {
        format!(
            "Failed to copy {} -> {}",
            skill_src.display(),
            skill_dst.display()
        )
    })?;

    let projects = load_projects(hub_root)?;
    let sidecar_path = sync_sidecar_json(hub_root, &projects)?;
    Ok((skill_dst, sidecar_path))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BridgeHeartbeat {
    pub pid: u32,
    pub updated_at: String,
    pub daily_count: u32,
    pub daily_limit: u32,
}

impl BridgeHeartbeat {
    pub fn is_alive(&self, max_age_s: i64) -> bool {
        DateTime::parse_from_rfc3339(&self.updated_at)
            .map(|dt| (Utc::now() - dt.with_timezone(&Utc)).num_seconds() <= max_age_s)
            .unwrap_or(false)
    }
}

pub fn write_bridge_heartbeat(hub_root: &Path, daily_count: u32, daily_limit: u32) -> Result<()> {
    let state_dir = hub_root.join("state");
    fs::create_dir_all(&state_dir)?;
    let hb = BridgeHeartbeat {
        pid: std::process::id(),
        updated_at: Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        daily_count,
        daily_limit,
    };
    let path = state_dir.join("bridge_heartbeat.json");
    let tmp = state_dir.join("bridge_heartbeat.json.tmp");
    fs::write(&tmp, serde_json::to_string_pretty(&hb)?)?;
    fs::rename(&tmp, &path)?;
    Ok(())
}

pub fn read_bridge_heartbeat(hub_root: &Path) -> Option<BridgeHeartbeat> {
    let path = hub_root.join("state").join("bridge_heartbeat.json");
    let raw = fs::read_to_string(path).ok()?;
    serde_json::from_str(&raw).ok()
}

pub fn validate_slug(slug: &str) -> Result<String> {
    let cleaned = slug.trim().to_lowercase();
    if cleaned.is_empty()
        || !cleaned
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
    {
        anyhow::bail!("Некорректный slug проекта (разрешены a-z, 0-9, '-' и '_')");
    }
    Ok(cleaned)
}

pub fn validate_prefix(prefix: &str) -> Result<String> {
    let cleaned = prefix.trim().trim_start_matches('#').to_uppercase();
    if cleaned.is_empty()
        || cleaned.len() > 8
        || !cleaned
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
    {
        anyhow::bail!("Некорректный префикс тикетов (1–8 символов A-Z / 0-9)");
    }
    Ok(cleaned)
}

#[derive(Debug, Serialize)]
pub struct ProjectSuggestion {
    pub name: String,
    pub slug: String,
    pub prefix: String,
    pub backlog_rel_path: String,
}

/// Auto-detect clean name, slug, 2–4 letter prefix, and backlog path from a picked folder.
pub fn suggest_project_from_folder(path: &str) -> ProjectSuggestion {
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

    ProjectSuggestion {
        name: base.to_string(),
        slug,
        prefix,
        backlog_rel_path,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_tokens_keys_and_paths() {
        let token = BotToken::new("123456789:ABCDEFGHIJKLMNOPQRSTUVWXYZ12345");
        assert_eq!(format!("{:?}", token), "Some([REDACTED_BOT_TOKEN])");
        let scrubbed = scrub_sensitive(
            "err https://api.telegram.org/bot123456789:ABCDEFGHIJKLMNOPQRSTUVWXYZ12345/getMe C:\\Users\\alice\\secret C:/Users/alice/posix/secret /Users/bob/docs socks5://u:p@127.0.0.1:1080",
        );
        assert!(!scrubbed.contains("ABCDEFGHIJKLMNOPQRSTUVWXYZ12345"));
        assert!(!scrubbed.contains("alice"));
        assert!(!scrubbed.contains("bob"));
        assert!(!scrubbed.contains("u:p@"));
        assert_eq!(
            scrub_sensitive("C:/Users/alice/posix/secret"),
            "[LOCAL_PATH]"
        );
    }

    #[test]
    fn projects_yaml_roundtrip_and_gitignore() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut file = ProjectsFile::default();
        file.projects.insert(
            "demo".to_string(),
            ProjectConfig {
                name: "Demo".to_string(),
                prefix: "DM".to_string(),
                root_path: dir.path().to_string_lossy().to_string(),
                backlog_rel_path: "docs/BACKLOG.md".to_string(),
                context_rel_path: None,
                chat_id: Some(-100123456),
                areas: default_areas(),
            },
        );
        save_projects(dir.path(), &file).expect("save");
        let loaded = load_projects(dir.path()).expect("load");
        assert_eq!(loaded.projects["demo"].prefix, "DM");
        assert_eq!(loaded.projects["demo"].resolve_context_path(), None);

        let llms = dir.path().join("llms.txt");
        fs::write(&llms, "# Demo").expect("write llms");
        assert_eq!(loaded.projects["demo"].resolve_context_path(), Some(llms));

        let docs_ctx = dir.path().join("docs").join("FEEDBACK_CONTEXT.md");
        fs::create_dir_all(docs_ctx.parent().expect("parent")).expect("mkdir");
        fs::write(&docs_ctx, "# Context").expect("write ctx");
        assert_eq!(
            loaded.projects["demo"].resolve_context_path(),
            Some(docs_ctx)
        );

        assert!(ensure_gitignore_has_feedback(dir.path()).expect("gitignore 1"));
        assert!(!ensure_gitignore_has_feedback(dir.path()).expect("gitignore 2"));
    }
}
