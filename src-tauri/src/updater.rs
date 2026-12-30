use crate::config::{read_bridge_heartbeat, HubConfig};
use crate::poller::RuntimeStatus;
use crate::roster::HubStateStore;
use anyhow::{bail, Context, Result};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

pub const APP_SLUG: &str = "feedback-hub";
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const GIT_SHA: &str = env!("FEEDBACK_HUB_GIT_SHA");
pub const BUILT_AT: &str = env!("FEEDBACK_HUB_BUILT_AT");
pub const CONTRACT_VERSION: u32 = 1;
const DEFAULT_GITHUB_LATEST_API: &str =
    "https://api.github.com/repos/alenkimov/feedback-hub/releases/latest";

/// VER-05 unified version payload.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VersionInfo {
    pub app: String,
    pub version: String,
    pub git_sha: String,
    pub built_at: String,
    pub contract_version: u32,
    pub modules: BTreeMap<String, String>,
}

pub fn current_version_info() -> VersionInfo {
    let mut modules = BTreeMap::new();
    modules.insert("desktop".to_string(), APP_VERSION.to_string());
    VersionInfo {
        app: APP_SLUG.to_string(),
        version: APP_VERSION.to_string(),
        git_sha: GIT_SHA.to_string(),
        built_at: BUILT_AT.to_string(),
        contract_version: CONTRACT_VERSION,
        modules,
    }
}

/// API-01 unified health payload.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HealthInfo {
    pub ok: bool,
    pub status: String,
    pub service: String,
    pub version: String,
    pub uptime_sec: u64,
    pub checks: BTreeMap<String, String>,
}

pub fn build_health_info(
    cfg: &HubConfig,
    runtime: Option<&RuntimeStatus>,
    uptime_sec: u64,
) -> HealthInfo {
    let mut checks = BTreeMap::new();
    let db_ok = HubStateStore::open(&cfg.hub_db_path()).is_ok();
    checks.insert(
        "hub_db".to_string(),
        if db_ok { "ok" } else { "unhealthy" }.to_string(),
    );

    let tg_status = match runtime.map(|r| r.telegram_state.as_str()) {
        Some("connected") => "ok",
        Some("starting" | "reconnecting") => "degraded",
        Some(_) => "degraded",
        None => {
            if cfg.bot_token.is_some() {
                "ok"
            } else {
                "degraded"
            }
        }
    };
    checks.insert("telegram".to_string(), tg_status.to_string());

    let bridge_ok = read_bridge_heartbeat(&cfg.hub_root)
        .as_ref()
        .is_some_and(|hb| hb.is_alive(25));
    checks.insert(
        "helium_bridge".to_string(),
        if bridge_ok { "ok" } else { "degraded" }.to_string(),
    );

    let overall = if !db_ok {
        "unhealthy"
    } else if tg_status == "ok" && bridge_ok {
        "healthy"
    } else {
        "degraded"
    };

    HealthInfo {
        ok: db_ok,
        status: overall.to_string(),
        service: APP_SLUG.to_string(),
        version: APP_VERSION.to_string(),
        uptime_sec,
        checks,
    }
}

/// VER-08 strict numerical CalVer tuple `(year, month, release)` — never lexicographical string compare.
pub fn parse_calver(raw: &str) -> Option<(u32, u32, u32)> {
    let clean = raw.trim().trim_start_matches('v').trim_start_matches('V');
    let mut parts = clean.split('.');
    let y = parts.next()?.parse::<u32>().ok()?;
    let m = parts.next()?.parse::<u32>().ok()?;
    let n = parts.next()?.parse::<u32>().ok()?;
    if parts.next().is_some() || !(1..=12).contains(&m) {
        return None;
    }
    Some((y, m, n))
}

pub fn is_newer_version(candidate: &str, current: &str) -> bool {
    match (parse_calver(candidate), parse_calver(current)) {
        (Some(cand), Some(curr)) => cand > curr,
        _ => false,
    }
}

pub fn is_below_min_version(current: &str, min_supported: Option<&str>) -> bool {
    match (min_supported.and_then(parse_calver), parse_calver(current)) {
        (Some(min_v), Some(curr)) => curr < min_v,
        _ => false,
    }
}

#[derive(Debug, Clone, Deserialize)]
struct PlatformAsset {
    url: String,
    #[serde(default)]
    sha256: Option<String>,
    #[serde(default)]
    size_bytes: Option<u64>,
}

#[derive(Debug, Clone, Deserialize)]
struct UnifiedReleaseManifest {
    version: String,
    #[serde(default)]
    published_at: Option<String>,
    #[serde(default = "default_urgency")]
    urgency: String,
    #[serde(default)]
    min_supported_version: Option<String>,
    #[serde(default)]
    title_ru: Option<String>,
    #[serde(default)]
    release_notes_ru: Vec<String>,
    #[serde(default)]
    technical_notes: Option<String>,
    #[serde(default)]
    platforms: BTreeMap<String, PlatformAsset>,
}

fn default_urgency() -> String {
    "normal".to_string()
}

#[derive(Debug, Clone, Deserialize)]
struct GithubAsset {
    name: String,
    browser_download_url: String,
    size: u64,
}

#[derive(Debug, Clone, Deserialize)]
struct GithubRelease {
    tag_name: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    published_at: Option<String>,
    html_url: String,
    #[serde(default)]
    assets: Vec<GithubAsset>,
}

/// UPD-04 update check response returned to the Tray UI.
#[derive(Debug, Clone, Serialize)]
pub struct UpdateCheckResult {
    pub current_version: String,
    pub available: bool,
    pub offline: bool,
    pub latest_version: Option<String>,
    pub urgency: String,
    pub title_ru: Option<String>,
    pub release_notes_ru: Vec<String>,
    pub technical_notes: Option<String>,
    pub download_url: Option<String>,
    pub sha256: Option<String>,
    pub size_bytes: Option<u64>,
    pub published_at: Option<String>,
}

impl UpdateCheckResult {
    fn up_to_date(offline: bool) -> Self {
        Self {
            current_version: APP_VERSION.to_string(),
            available: false,
            offline,
            latest_version: None,
            urgency: "normal".to_string(),
            title_ru: None,
            release_notes_ru: Vec::new(),
            technical_notes: None,
            download_url: None,
            sha256: None,
            size_bytes: None,
            published_at: None,
        }
    }
}

fn build_http_client(cfg: &HubConfig) -> Result<Client> {
    let mut builder = Client::builder()
        .connect_timeout(Duration::from_secs(6))
        .timeout(Duration::from_secs(12))
        .user_agent(format!("{APP_SLUG}/{APP_VERSION}"));
    if let Some(proxy) = &cfg.proxy_url {
        if let Ok(parsed) = reqwest::Proxy::all(proxy.expose()) {
            builder = builder.proxy(parsed);
        }
    }
    Ok(builder.build()?)
}

fn manifest_to_result(m: UnifiedReleaseManifest) -> UpdateCheckResult {
    let clean_ver = m
        .version
        .trim()
        .trim_start_matches('v')
        .trim_start_matches('V')
        .to_string();
    // UPD-09: never propose a downgrade or identical version.
    if !is_newer_version(&clean_ver, APP_VERSION) {
        return UpdateCheckResult::up_to_date(false);
    }
    let urgency = if is_below_min_version(APP_VERSION, m.min_supported_version.as_deref()) {
        "critical".to_string()
    } else if matches!(m.urgency.as_str(), "silent" | "normal" | "critical") {
        m.urgency
    } else {
        "normal".to_string()
    };
    let win_asset = m.platforms.get("windows");
    UpdateCheckResult {
        current_version: APP_VERSION.to_string(),
        available: true,
        offline: false,
        latest_version: Some(clean_ver.clone()),
        urgency,
        title_ru: m
            .title_ru
            .or_else(|| Some(format!("Доступно обновление {clean_ver}"))),
        release_notes_ru: if m.release_notes_ru.is_empty() {
            vec!["Исправления ошибок и улучшения стабильности.".to_string()]
        } else {
            m.release_notes_ru
        },
        technical_notes: m.technical_notes,
        download_url: win_asset.map(|a| a.url.clone()),
        sha256: win_asset.and_then(|a| a.sha256.clone()),
        size_bytes: win_asset.and_then(|a| a.size_bytes),
        published_at: m.published_at,
    }
}

fn extract_bullet_notes(body: Option<&str>) -> Vec<String> {
    let Some(raw) = body else {
        return vec!["Исправления ошибок и улучшения стабильности.".to_string()];
    };
    let items: Vec<String> = raw
        .lines()
        .map(str::trim)
        .filter_map(|l| {
            l.strip_prefix("- ")
                .or_else(|| l.strip_prefix("* "))
                .or_else(|| l.strip_prefix("• "))
        })
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .take(5)
        .collect();
    if items.is_empty() {
        vec!["Исправления ошибок и улучшения стабильности.".to_string()]
    } else {
        items
    }
}

/// UPD-01 + UPD-07: offline-safe check against custom FEEDBACK_RELEASES_URL or GitHub Releases.
pub async fn check_for_updates(cfg: &HubConfig) -> UpdateCheckResult {
    let Ok(client) = build_http_client(cfg) else {
        return UpdateCheckResult::up_to_date(true);
    };

    if let Some(custom_url) = &cfg.releases_url {
        match client.get(custom_url).send().await {
            Ok(resp) if resp.status().is_success() => {
                if let Ok(manifest) = resp.json::<UnifiedReleaseManifest>().await {
                    return manifest_to_result(manifest);
                }
                return UpdateCheckResult::up_to_date(false);
            }
            _ => return UpdateCheckResult::up_to_date(true),
        }
    }

    let resp = match client.get(DEFAULT_GITHUB_LATEST_API).send().await {
        Ok(r) if r.status().is_success() => r,
        Ok(r) if r.status().as_u16() == 404 => return UpdateCheckResult::up_to_date(false),
        _ => return UpdateCheckResult::up_to_date(true),
    };

    let Ok(gh) = resp.json::<GithubRelease>().await else {
        return UpdateCheckResult::up_to_date(true);
    };

    // If the release bundles an official UPD-01 `latest.json` manifest, prefer it directly.
    if let Some(manifest_asset) = gh.assets.iter().find(|a| a.name == "latest.json") {
        if let Ok(m_resp) = client
            .get(&manifest_asset.browser_download_url)
            .send()
            .await
        {
            if m_resp.status().is_success() {
                if let Ok(manifest) = m_resp.json::<UnifiedReleaseManifest>().await {
                    return manifest_to_result(manifest);
                }
            }
        }
    }

    let clean_ver = gh
        .tag_name
        .trim()
        .trim_start_matches('v')
        .trim_start_matches('V')
        .to_string();
    if !is_newer_version(&clean_ver, APP_VERSION) {
        return UpdateCheckResult::up_to_date(false);
    }

    let exe_asset = gh
        .assets
        .iter()
        .find(|a| a.name.ends_with(".exe") || a.name.ends_with(".msi"));

    UpdateCheckResult {
        current_version: APP_VERSION.to_string(),
        available: true,
        offline: false,
        latest_version: Some(clean_ver.clone()),
        urgency: "normal".to_string(),
        title_ru: gh
            .name
            .filter(|n| !n.trim().is_empty())
            .or_else(|| Some(format!("Доступно обновление {clean_ver}"))),
        release_notes_ru: extract_bullet_notes(gh.body.as_deref()),
        technical_notes: Some(format!("GitHub Release {}", gh.tag_name)),
        download_url: Some(
            exe_asset
                .map(|a| a.browser_download_url.clone())
                .unwrap_or(gh.html_url),
        ),
        sha256: None,
        size_bytes: exe_asset.map(|a| a.size),
        published_at: gh.published_at,
    }
}

/// UPD-06: when a direct binary URL + sha256 are supplied, download and verify SHA-256 before launching.
pub async fn download_verified_installer(
    cfg: &HubConfig,
    url: &str,
    expected_sha256: &str,
) -> Result<PathBuf> {
    let client = build_http_client(cfg)?;
    let resp = client
        .get(url)
        .timeout(Duration::from_secs(120))
        .send()
        .await
        .context("Не удалось скачать файл обновления")?;
    if !resp.status().is_success() {
        bail!("Сервер обновлений вернул HTTP {}", resp.status().as_u16());
    }
    let bytes = resp
        .bytes()
        .await
        .context("Ошибка загрузки файла обновления")?;
    let mut hasher = Sha256::new();
    hasher.update(&bytes);
    let actual = format!("{:x}", hasher.finalize());
    if !actual.eq_ignore_ascii_case(expected_sha256.trim()) {
        bail!("Проверка целостности SHA-256 не пройдена — установка отменена");
    }
    let dir = std::env::temp_dir().join("feedback-hub-update");
    tokio::fs::create_dir_all(&dir).await?;
    let filename = url
        .rsplit('/')
        .next()
        .filter(|s| s.ends_with(".exe") || s.ends_with(".msi"))
        .unwrap_or("feedback-hub-setup.exe");
    let dest = dir.join(filename);
    tokio::fs::write(&dest, &bytes).await?;
    Ok(dest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calver_comparison_is_strictly_numerical() {
        assert!(is_newer_version("2026.12.10", "2026.12.2"));
        assert!(!is_newer_version("2026.12.2", "2026.12.10"));
        assert!(!is_newer_version("2026.12.1", "2026.12.1"));
        assert!(is_newer_version("2027.1.0", "2026.12.99"));
        assert!(is_below_min_version("2026.12.1", Some("2026.12.5")));
        assert!(!is_below_min_version("2026.12.5", Some("2026.12.5")));
    }

    #[test]
    fn manifest_forces_critical_when_below_min_supported() {
        let m = UnifiedReleaseManifest {
            version: "2027.1.0".into(),
            published_at: None,
            urgency: "normal".into(),
            min_supported_version: Some("2027.1.0".into()),
            title_ru: None,
            release_notes_ru: vec!["Важный фикс".into()],
            technical_notes: None,
            platforms: BTreeMap::new(),
        };
        let res = manifest_to_result(m);
        assert!(res.available);
        assert_eq!(res.urgency, "critical");
    }

    #[test]
    fn extract_bullet_notes_handles_unicode_bullets() {
        let notes = extract_bullet_notes(Some("• Исправлен баг\n- Вторая строка\n* Третья строка"));
        assert_eq!(
            notes,
            vec!["Исправлен баг", "Вторая строка", "Третья строка"]
        );
    }
}
