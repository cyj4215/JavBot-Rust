use serde::{Deserialize, Serialize};

fn default_unknown_date() -> String {
    "未知".to_string()
}

fn default_unknown_size() -> String {
    "Unknown".to_string()
}

fn default_link_label() -> String {
    "链接".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct SocialLink {
    #[serde(default = "default_link_label")]
    pub label: String,
    #[serde(default)]
    pub url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct WikiExtra {
    #[serde(default)]
    pub bio: String,
    #[serde(default)]
    pub birth_date: String,
    #[serde(default)]
    pub height: String,
    #[serde(default)]
    pub measurements: String,
    #[serde(default)]
    pub cup: String,
    #[serde(default)]
    pub birthplace: String,
    #[serde(default)]
    pub nationality: String,
    #[serde(default)]
    pub blood_type: String,
    #[serde(default)]
    pub nickname: String,
    #[serde(default)]
    pub occupation: String,
    #[serde(default)]
    pub genre: String,
    #[serde(default)]
    pub agency: String,
    #[serde(default)]
    pub contract: String,
    #[serde(default)]
    pub debut: String,
    #[serde(default)]
    pub active_years: String,
    #[serde(default)]
    pub hobby: String,
    #[serde(default)]
    pub awards: String,
    #[serde(default)]
    pub aliases: Vec<String>,
    #[serde(default)]
    pub socials: Vec<SocialLink>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct MagnetLink {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub magnet: String,
    #[serde(default = "default_unknown_size")]
    pub size: String,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub seeders: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct JavBusWork {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub title_cn: String,
    #[serde(default = "default_unknown_date")]
    pub date: String,
    #[serde(default)]
    pub duration: String,
    #[serde(default)]
    pub score: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub img: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub magnets: Vec<MagnetLink>,
    #[serde(default)]
    pub stars: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct JavDbWork {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default = "default_unknown_date")]
    pub date: String,
    #[serde(default)]
    pub img: String,
    #[serde(default)]
    pub url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct MergedWork {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default = "default_unknown_date")]
    pub date: String,
    #[serde(default)]
    pub img: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub magnets: Vec<MagnetLink>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct MissavWork {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default = "default_unknown_date")]
    pub date: String,
    #[serde(default)]
    pub img: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub stars: Vec<String>,
    #[serde(default)]
    pub magnets: Vec<MagnetLink>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct ActorSearchResult {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub avatar: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct StarInfo {
    #[serde(default)]
    pub star_name: String,
    #[serde(default)]
    pub star_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct ActressProfile {
    #[serde(default)]
    pub found: bool,
    #[serde(default)]
    pub query: String,
    #[serde(default)]
    pub star_name: Option<String>,
    #[serde(default)]
    pub star_id: Option<String>,
    #[serde(default)]
    pub wiki_title: Option<String>,
    #[serde(default)]
    pub wiki_url: Option<String>,
    #[serde(default)]
    pub latest_works: Option<Vec<MergedWork>>,
    #[serde(default)]
    pub suggestions: Option<Vec<String>>,
    #[serde(default)]
    pub matched_name: Option<String>,
    #[serde(default)]
    pub extra_info: Option<WikiExtra>,
    #[serde(default)]
    pub avatar_url: Option<String>,
    #[serde(default)]
    pub catalog_url: Option<String>,
    #[serde(default)]
    pub aliases: Vec<String>,
    #[serde(default)]
    pub work_count: Option<i64>,
}

impl ActressProfile {
    pub fn not_found(query: &str, suggestions: Option<Vec<String>>) -> Self {
        Self {
            found: false,
            query: query.to_string(),
            suggestions,
            ..Default::default()
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct FavoriteEntry {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<i64>,
    #[serde(default)]
    pub actress_name: String,
    #[serde(default)]
    pub created_at: Option<String>,
    #[serde(default)]
    pub last_query_at: String,
    #[serde(default = "default_true")]
    pub push_enabled: bool,
    #[serde(default)]
    pub actress_id: Option<String>,
    #[serde(default)]
    pub actress_data: Option<serde_json::Value>,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PushDelivery {
    pub outbox_id: i64,
    pub user_id: i64,
    pub av_id: String,
    pub source_type: String,
    pub source_id: String,
    pub source_name: String,
    pub work: Option<MergedWork>,
    pub mode: String,
    pub attempts: i64,
    pub lease_token: String,
}

pub const DIGEST_WORKS_PER_ACTRESS: i64 = 3;
pub const DIGEST_WORKS_PER_MESSAGE: usize = 15;
pub const PUSH_LEASE_SECONDS: i64 = 120;
// Convenience re-exports for handlers that import Telegram types alongside models.
pub use crate::telegram::types::{CallbackQuery, InlineKeyboardMarkup, Message, Update, User};
