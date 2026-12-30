use crate::config::{scrub_sensitive, BotToken, ProxyUrl};
use reqwest::Client;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::path::Path;
use std::time::Duration;
use thiserror::Error;

/// Telegram Bot API errors. Never stores raw reqwest::Error URLs because `/bot<TOKEN>/` sits in the path.
#[derive(Debug, Error)]
pub enum TelegramError {
    #[error("Токен бота не задан в .env")]
    NoToken,
    #[error("Некорректный формат FEEDBACK_BOT_TOKEN")]
    InvalidToken,
    #[error("Telegram отклонил токен бота (401 Unauthorized)")]
    Unauthorized,
    #[error("Доступ запрещён Telegram (403 Forbidden)")]
    Forbidden,
    #[error("Конфликт опроса: запущен второй экземпляр бота (409 Conflict)")]
    Conflict,
    #[error("Telegram попросил паузу {0} с (429 Too Many Requests)")]
    RetryAfter(u64),
    #[error("Файл превышает лимит Telegram Bot API (20 МБ)")]
    FileTooBig,
    #[error("Ошибка Telegram API ({code}): {description}")]
    Api { code: i64, description: String },
    #[error(
        "Сетевая ошибка Telegram (status={status:?}, timeout={is_timeout}, connect={is_connect})"
    )]
    Network {
        status: Option<u16>,
        is_timeout: bool,
        is_connect: bool,
    },
    #[error("Ошибка настройки HTTP-клиента: {0}")]
    ClientBuild(String),
    #[error("Ошибка чтения ответа Telegram: {0}")]
    Decode(String),
    #[error("Ошибка записи файла: {0}")]
    Io(#[from] std::io::Error),
}

impl TelegramError {
    fn from_reqwest(err: &reqwest::Error) -> Self {
        Self::Network {
            status: err.status().map(|s| s.as_u16()),
            is_timeout: err.is_timeout(),
            is_connect: err.is_connect(),
        }
    }
}

#[derive(Debug, Deserialize)]
struct ApiResponse<T> {
    ok: bool,
    result: Option<T>,
    error_code: Option<i64>,
    description: Option<String>,
    parameters: Option<ApiParameters>,
}

#[derive(Debug, Deserialize)]
struct ApiParameters {
    retry_after: Option<u64>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct User {
    pub id: i64,
    #[serde(default)]
    pub is_bot: bool,
    #[serde(default)]
    pub first_name: String,
    pub last_name: Option<String>,
    pub username: Option<String>,
}

impl User {
    pub fn display_name(&self) -> String {
        let mut out = self.first_name.trim().to_string();
        if let Some(last) = &self.last_name {
            let trimmed = last.trim();
            if !trimmed.is_empty() {
                if !out.is_empty() {
                    out.push(' ');
                }
                out.push_str(trimmed);
            }
        }
        if out.is_empty() {
            "Участник".to_string()
        } else {
            out
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct Chat {
    pub id: i64,
    #[serde(rename = "type")]
    pub kind: String,
    pub title: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ChatPhoto {
    pub small_file_id: String,
    pub small_file_unique_id: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ChatFullInfo {
    pub id: i64,
    #[serde(rename = "type")]
    pub kind: String,
    pub title: Option<String>,
    pub photo: Option<ChatPhoto>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ChatMember {
    pub status: String,
    pub user: User,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ChatMemberUpdated {
    pub chat: Chat,
    pub new_chat_member: ChatMember,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PhotoSize {
    pub file_id: String,
    pub file_unique_id: String,
    pub file_size: Option<u64>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Video {
    pub file_id: String,
    pub file_unique_id: String,
    pub file_size: Option<u64>,
    pub mime_type: Option<String>,
    pub file_name: Option<String>,
    pub thumbnail: Option<PhotoSize>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Animation {
    pub file_id: String,
    pub file_unique_id: String,
    pub file_size: Option<u64>,
    pub mime_type: Option<String>,
    pub file_name: Option<String>,
    pub thumbnail: Option<PhotoSize>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Document {
    pub file_id: String,
    pub file_unique_id: String,
    pub file_size: Option<u64>,
    pub mime_type: Option<String>,
    pub file_name: Option<String>,
    pub thumbnail: Option<PhotoSize>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Message {
    pub message_id: i64,
    pub chat: Chat,
    pub from: Option<User>,
    pub text: Option<String>,
    pub caption: Option<String>,
    pub media_group_id: Option<String>,
    pub reply_to_message: Option<Box<Message>>,
    pub photo: Option<Vec<PhotoSize>>,
    pub video: Option<Video>,
    pub animation: Option<Animation>,
    pub document: Option<Document>,
    pub migrate_to_chat_id: Option<i64>,
    pub new_chat_members: Option<Vec<User>>,
    pub left_chat_member: Option<User>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Update {
    pub update_id: i64,
    pub message: Option<Message>,
    pub edited_message: Option<Message>,
    pub my_chat_member: Option<ChatMemberUpdated>,
    pub chat_member: Option<ChatMemberUpdated>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct UserProfilePhotos {
    pub photos: Vec<Vec<PhotoSize>>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct TgFile {
    pub file_path: Option<String>,
}

#[derive(Clone)]
pub struct TelegramClient {
    http: Client,
    token: BotToken,
}

impl std::fmt::Debug for TelegramClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TelegramClient")
            .field("token", &self.token)
            .finish()
    }
}

impl TelegramClient {
    pub fn new(token: BotToken, proxy: Option<&ProxyUrl>) -> Result<Self, TelegramError> {
        if !token.is_plausible() {
            return Err(TelegramError::InvalidToken);
        }
        let mut builder = Client::builder()
            .connect_timeout(Duration::from_secs(15))
            .timeout(Duration::from_secs(40));
        if let Some(proxy_url) = proxy {
            let parsed = reqwest::Proxy::all(proxy_url.expose()).map_err(|_| {
                TelegramError::ClientBuild("Некорректный FEEDBACK_PROXY_URL".into())
            })?;
            builder = builder.proxy(parsed);
        }
        let http = builder
            .build()
            .map_err(|_| TelegramError::ClientBuild("Не удалось создать HTTP-клиент".into()))?;
        Ok(Self { http, token })
    }

    fn api_url(&self, method: &str) -> String {
        format!(
            "https://api.telegram.org/bot{}/{method}",
            self.token.expose()
        )
    }

    fn file_url(&self, file_path: &str) -> String {
        format!(
            "https://api.telegram.org/file/bot{}/{file_path}",
            self.token.expose()
        )
    }

    async fn post<B: Serialize, T: DeserializeOwned>(
        &self,
        method: &str,
        body: &B,
    ) -> Result<T, TelegramError> {
        let resp = self
            .http
            .post(self.api_url(method))
            .json(body)
            .send()
            .await
            .map_err(|e| TelegramError::from_reqwest(&e))?;

        let status = resp.status();
        let bytes = resp
            .bytes()
            .await
            .map_err(|e| TelegramError::from_reqwest(&e))?;

        let parsed: ApiResponse<T> = serde_json::from_slice(&bytes).map_err(|_| {
            TelegramError::Decode(format!("HTTP {} для метода {method}", status.as_u16()))
        })?;

        if parsed.ok {
            return parsed
                .result
                .ok_or_else(|| TelegramError::Decode(format!("Пустой result для {method}")));
        }

        let code = parsed.error_code.unwrap_or(status.as_u16() as i64);
        let desc = scrub_sensitive(&parsed.description.unwrap_or_default());
        let desc_low = desc.to_lowercase();

        if code == 401 {
            return Err(TelegramError::Unauthorized);
        }
        if code == 403 {
            return Err(TelegramError::Forbidden);
        }
        if code == 409 {
            return Err(TelegramError::Conflict);
        }
        if code == 429 {
            let wait = parsed.parameters.and_then(|p| p.retry_after).unwrap_or(5);
            return Err(TelegramError::RetryAfter(wait));
        }
        if code == 400 && desc_low.contains("file is too big") {
            return Err(TelegramError::FileTooBig);
        }
        Err(TelegramError::Api {
            code,
            description: desc,
        })
    }

    pub async fn get_me(&self) -> Result<User, TelegramError> {
        self.post("getMe", &json!({})).await
    }

    pub async fn get_updates(
        &self,
        offset: Option<i64>,
        timeout_s: u64,
        allowed_updates: &[&str],
    ) -> Result<Vec<Update>, TelegramError> {
        let mut payload = json!({
            "timeout": timeout_s,
            "allowed_updates": allowed_updates,
        });
        if let Some(off) = offset {
            payload["offset"] = json!(off);
        }
        self.post("getUpdates", &payload).await
    }

    pub async fn send_message(
        &self,
        chat_id: i64,
        text: &str,
        parse_mode: Option<&str>,
        reply_to_message_id: Option<i64>,
    ) -> Result<Message, TelegramError> {
        let mut payload = json!({
            "chat_id": chat_id,
            "text": text,
        });
        if let Some(mode) = parse_mode {
            payload["parse_mode"] = json!(mode);
        }
        if let Some(reply_id) = reply_to_message_id {
            payload["reply_parameters"] = json!({
                "message_id": reply_id,
                "allow_sending_without_reply": true,
            });
        }
        self.post("sendMessage", &payload).await
    }

    /// Telegram's setMessageReaction strictly validates against the 73-emoji whitelist.
    pub async fn set_message_reaction(
        &self,
        chat_id: i64,
        message_id: i64,
        emoji: &str,
    ) -> Result<bool, TelegramError> {
        let payload = json!({
            "chat_id": chat_id,
            "message_id": message_id,
            "reaction": [{ "type": "emoji", "emoji": emoji }],
        });
        self.post("setMessageReaction", &payload).await
    }

    pub async fn get_chat(&self, chat_id: i64) -> Result<ChatFullInfo, TelegramError> {
        self.post("getChat", &json!({ "chat_id": chat_id })).await
    }

    pub async fn get_chat_member_count(&self, chat_id: i64) -> Result<i64, TelegramError> {
        self.post("getChatMemberCount", &json!({ "chat_id": chat_id }))
            .await
    }

    pub async fn get_chat_administrators(
        &self,
        chat_id: i64,
    ) -> Result<Vec<ChatMember>, TelegramError> {
        self.post("getChatAdministrators", &json!({ "chat_id": chat_id }))
            .await
    }

    pub async fn get_user_profile_photos(
        &self,
        user_id: i64,
        limit: u8,
    ) -> Result<UserProfilePhotos, TelegramError> {
        self.post(
            "getUserProfilePhotos",
            &json!({ "user_id": user_id, "limit": limit }),
        )
        .await
    }

    pub async fn get_file(&self, file_id: &str) -> Result<TgFile, TelegramError> {
        self.post("getFile", &json!({ "file_id": file_id })).await
    }

    pub async fn download_file(&self, file_id: &str, dest: &Path) -> Result<u64, TelegramError> {
        let info = self.get_file(file_id).await?;
        let file_path = info.file_path.ok_or_else(|| TelegramError::Api {
            code: 404,
            description: "Telegram не вернул file_path".to_string(),
        })?;
        let resp = self
            .http
            .get(self.file_url(&file_path))
            .send()
            .await
            .map_err(|e| TelegramError::from_reqwest(&e))?;
        if !resp.status().is_success() {
            return Err(TelegramError::Network {
                status: Some(resp.status().as_u16()),
                is_timeout: false,
                is_connect: false,
            });
        }
        let bytes = resp
            .bytes()
            .await
            .map_err(|e| TelegramError::from_reqwest(&e))?;
        if let Some(parent) = dest.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        tokio::fs::write(dest, &bytes).await?;
        Ok(bytes.len() as u64)
    }
}

pub fn escape_html(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}
