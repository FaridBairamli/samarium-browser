pub mod sync;

use directories::ProjectDirs;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum StorageError {
    #[error("SQLite error: {0}")]
    Sql(#[from] rusqlite::Error),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Serialization error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("Encryption error: {0}")]
    Crypto(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub id: i64,
    pub url: String,
    pub title: String,
    pub visited_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Bookmark {
    pub id: i64,
    pub url: String,
    pub title: String,
    pub folder: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Note {
    pub id: i64,
    pub title: String,
    pub body: String,
    pub source_url: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserScript {
    pub id: i64,
    pub name: String,
    pub match_pattern: String,
    pub code: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadRecord {
    pub id: i64,
    pub url: String,
    pub filename: String,
    pub save_path: String,
    pub bytes_received: i64,
    pub status: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VaultEntry {
    pub id: i64,
    pub site: String,
    pub username: String,
    pub password: String,
    pub notes: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Workspace {
    pub id: String,
    pub name: String,
    pub color_rgb: [u8; 3],
}

impl Workspace {
    pub fn default_list() -> Vec<Self> {
        vec![
            Self {
                id: "personal".to_string(),
                name: "Personal".to_string(),
                color_rgb: [99, 102, 241],
            },
            Self {
                id: "work".to_string(),
                name: "Work".to_string(),
                color_rgb: [16, 185, 129],
            },
        ]
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedTab {
    pub url: String,
    pub title: String,
    pub pinned: bool,
    #[serde(default = "default_workspace_id")]
    pub workspace_id: String,
    #[serde(default)]
    pub group: Option<String>,
}

fn default_workspace_id() -> String {
    "personal".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SavedSession {
    pub tabs: Vec<SavedTab>,
    pub active_index: usize,
    #[serde(default = "Workspace::default_list")]
    pub workspaces: Vec<Workspace>,
    #[serde(default = "default_workspace_id")]
    pub active_workspace_id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TabPosition {
    Left,
    Top,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum NewTabMode {
    InstantSearch,
    Dashboard,
    Blank,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum StartupMode {
    RestoreSession,
    NewTab,
    CustomHomepage,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AiProvider {
    Gemini,
    Claude,
    OpenAi,
    Kimi,
    CustomOpenAi,
}

impl AiProvider {
    pub fn all() -> &'static [AiProvider] {
        &[
            AiProvider::Gemini,
            AiProvider::Claude,
            AiProvider::OpenAi,
            AiProvider::Kimi,
            AiProvider::CustomOpenAi,
        ]
    }

    pub fn name(self) -> &'static str {
        match self {
            AiProvider::Gemini => "Gemini",
            AiProvider::Claude => "Claude",
            AiProvider::OpenAi => "ChatGPT",
            AiProvider::Kimi => "Kimi",
            AiProvider::CustomOpenAi => "Custom",
        }
    }

    pub fn default_model(self) -> &'static str {
        match self {
            AiProvider::Gemini => "gemini-2.5-flash",
            AiProvider::Claude => "claude-3-7-sonnet-latest",
            AiProvider::OpenAi => "gpt-4o-mini",
            AiProvider::Kimi => "moonshot-v1-8k",
            AiProvider::CustomOpenAi => "gpt-4o-mini",
        }
    }

    pub fn default_base_url(self) -> &'static str {
        match self {
            AiProvider::Gemini => "https://generativelanguage.googleapis.com",
            AiProvider::Claude => "https://api.anthropic.com/v1/messages",
            AiProvider::OpenAi => "https://api.openai.com/v1/chat/completions",
            AiProvider::Kimi => "https://api.moonshot.cn/v1/chat/completions",
            AiProvider::CustomOpenAi => "http://127.0.0.1:11434/v1/chat/completions",
        }
    }

    pub fn env_var_name(self) -> &'static str {
        match self {
            AiProvider::Gemini => "GEMINI_API_KEY",
            AiProvider::Claude => "ANTHROPIC_API_KEY",
            AiProvider::OpenAi => "OPENAI_API_KEY",
            AiProvider::Kimi => "MOONSHOT_API_KEY",
            AiProvider::CustomOpenAi => "CUSTOM_AI_API_KEY",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SearchEnginePref {
    Brave,
    Google,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DohPref {
    Off,
    Cloudflare,
    Quad9,
    Google,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThemePreset {
    #[serde(alias = "AetherDark")]
    SamariumDark,
    #[serde(alias = "AetherLight")]
    SamariumLight,
    Nord,
    CatppuccinMocha,
    EmeraldNight,
}

impl ThemePreset {
    pub fn name(&self) -> &'static str {
        match self {
            ThemePreset::SamariumDark => "Samarium Dark",
            ThemePreset::SamariumLight => "Samarium Light",
            ThemePreset::Nord => "Nord",
            ThemePreset::CatppuccinMocha => "Catppuccin Mocha",
            ThemePreset::EmeraldNight => "Emerald Night",
        }
    }

    pub fn is_dark(&self) -> bool {
        !matches!(self, ThemePreset::SamariumLight)
    }

    pub fn all() -> &'static [ThemePreset] {
        &[
            ThemePreset::SamariumDark,
            ThemePreset::SamariumLight,
            ThemePreset::Nord,
            ThemePreset::CatppuccinMocha,
            ThemePreset::EmeraldNight,
        ]
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SitePermissions {
    pub domain: String,
    pub adblock_enabled: bool,
    pub allow_images: bool,
    pub allow_scripts: bool,
}

impl SitePermissions {
    pub fn default_for(domain: &str) -> Self {
        Self {
            domain: domain.to_string(),
            adblock_enabled: true,
            allow_images: true,
            allow_scripts: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BrowserSettings {
    pub tab_position: TabPosition,
    pub show_address_bar: bool,
    pub new_tab_mode: NewTabMode,
    pub search_engine: SearchEnginePref,
    pub dark_mode: bool,
    #[serde(default = "default_theme")]
    pub theme: ThemePreset,
    #[serde(default = "default_true")]
    pub adblock_enabled: bool,
    #[serde(default = "default_true")]
    pub block_third_party_cookies: bool,
    #[serde(default = "default_doh")]
    pub doh_provider: DohPref,
    #[serde(default = "default_true")]
    pub vim_navigation: bool,
    #[serde(default = "default_hibernate_mins")]
    pub auto_hibernate_minutes: u32,
    #[serde(default)]
    pub gemini_api_key: String,
    #[serde(default = "default_gemini_model")]
    pub gemini_model: String,
    #[serde(default = "default_true")]
    pub mcp_enabled: bool,
    #[serde(default = "default_mcp_port")]
    pub mcp_port: u16,
    #[serde(default = "default_sync_folder")]
    pub sync_folder: String,
    #[serde(default = "default_profile_name")]
    pub active_profile: String,
    #[serde(default = "default_true")]
    pub auto_webview2: bool,
    #[serde(default = "default_true")]
    pub default_engine_webview2: bool,
    #[serde(default = "default_true")]
    pub sidebar_auto_collapse: bool,
    #[serde(default = "default_startup_mode")]
    pub startup_mode: StartupMode,
    #[serde(default = "default_homepage_url")]
    pub homepage_url: String,
    #[serde(default = "default_true")]
    pub search_suggestions_enabled: bool,
    #[serde(default = "default_download_dir")]
    pub download_dir: String,
    #[serde(default)]
    pub ask_where_to_save: bool,
    #[serde(default = "default_language")]
    pub preferred_language: String,
    #[serde(default = "default_true")]
    pub show_extensions_bar: bool,
    #[serde(default = "default_zoom")]
    pub default_zoom_percent: u32,
    #[serde(default = "default_font_size")]
    pub default_font_size: u32,
    #[serde(default = "default_true")]
    pub smooth_scrolling: bool,
    #[serde(default = "default_true")]
    pub send_do_not_track: bool,
    #[serde(default = "default_true")]
    pub https_only_mode: bool,
    #[serde(default = "default_ai_provider")]
    pub ai_provider: AiProvider,
    #[serde(default)]
    pub ai_api_key: String,
    #[serde(default)]
    pub ai_model: String,
    #[serde(default)]
    pub ai_base_url: String,
    #[serde(default = "default_true")]
    pub strip_tracking_params: bool,
    #[serde(default = "default_true")]
    pub auto_reject_cookies: bool,
    #[serde(default)]
    pub adblock_allowlist: Vec<String>,
    #[serde(default)]
    pub adblock_custom_rules: Vec<String>,
    #[serde(default)]
    pub site_zooms: std::collections::HashMap<String, u32>,
    #[serde(default = "default_true")]
    pub auto_check_updates: bool,
    #[serde(default)]
    pub mcp_auth_token: String,
    #[serde(default)]
    pub block_private_network: bool,
    #[serde(default)]
    pub anti_fingerprinting_enabled: bool,
    #[serde(default)]
    pub fingerprint_seed: u32,
    #[serde(default)]
    pub profile_proxy: String,
    #[serde(default)]
    pub profile_timezone: String,
    #[serde(default)]
    pub cdp_remote_debugging_port: u16,
    #[serde(default = "default_adblock_subscriptions")]
    pub adblock_subscription_urls: Vec<String>,
}

fn default_adblock_subscriptions() -> Vec<String> {
    vec![
        "https://easylist.to/easylist/easylist.txt".to_string(),
        "https://easylist.to/easylist/easyprivacy.txt".to_string(),
    ]
}

fn default_ai_provider() -> AiProvider {
    AiProvider::Gemini
}

fn default_theme() -> ThemePreset {
    ThemePreset::SamariumDark
}
fn default_true() -> bool {
    true
}
fn default_doh() -> DohPref {
    DohPref::Cloudflare
}
fn default_hibernate_mins() -> u32 {
    15
}
fn default_gemini_model() -> String {
    "gemini-2.5-flash".to_string()
}
fn default_mcp_port() -> u16 {
    47777
}
fn default_sync_folder() -> String {
    "G:\\My Drive\\SamariumSync".to_string()
}
fn default_profile_name() -> String {
    "Default".to_string()
}
fn default_startup_mode() -> StartupMode {
    StartupMode::RestoreSession
}
fn default_homepage_url() -> String {
    "https://www.google.com".to_string()
}
fn default_download_dir() -> String {
    directories::UserDirs::new()
        .and_then(|u| u.download_dir().map(|p| p.to_string_lossy().to_string()))
        .unwrap_or_else(|| "C:\\Users\\Downloads".to_string())
}
fn default_language() -> String {
    "en-US".to_string()
}
fn default_zoom() -> u32 {
    100
}
fn default_font_size() -> u32 {
    15
}

impl Default for BrowserSettings {
    fn default() -> Self {
        Self {
            tab_position: TabPosition::Left,
            show_address_bar: true,
            new_tab_mode: NewTabMode::InstantSearch,
            search_engine: SearchEnginePref::Brave,
            dark_mode: true,
            theme: ThemePreset::SamariumDark,
            adblock_enabled: true,
            block_third_party_cookies: true,
            doh_provider: DohPref::Cloudflare,
            vim_navigation: true,
            auto_hibernate_minutes: 15,
            gemini_api_key: String::new(),
            gemini_model: default_gemini_model(),
            mcp_enabled: true,
            mcp_port: default_mcp_port(),
            sync_folder: default_sync_folder(),
            active_profile: default_profile_name(),
            auto_webview2: true,
            default_engine_webview2: true,
            sidebar_auto_collapse: true,
            startup_mode: default_startup_mode(),
            homepage_url: default_homepage_url(),
            search_suggestions_enabled: true,
            download_dir: default_download_dir(),
            ask_where_to_save: false,
            preferred_language: default_language(),
            show_extensions_bar: true,
            default_zoom_percent: default_zoom(),
            default_font_size: default_font_size(),
            smooth_scrolling: true,
            send_do_not_track: true,
            https_only_mode: true,
            ai_provider: AiProvider::Gemini,
            ai_api_key: String::new(),
            ai_model: String::new(),
            ai_base_url: String::new(),
            strip_tracking_params: true,
            auto_reject_cookies: true,
            adblock_allowlist: Vec::new(),
            adblock_custom_rules: Vec::new(),
            site_zooms: std::collections::HashMap::new(),
            auto_check_updates: true,
            mcp_auth_token: String::new(),
            block_private_network: false,
            anti_fingerprinting_enabled: false,
            fingerprint_seed: 0,
            profile_proxy: String::new(),
            profile_timezone: String::new(),
            cdp_remote_debugging_port: 0,
            adblock_subscription_urls: default_adblock_subscriptions(),
        }
    }
}

pub struct Storage {
    conn: Connection,
    pub profile_name: String,
}

impl Storage {
    pub fn open_default() -> Result<Self, StorageError> {
        Self::open_profile("Default")
    }

    pub fn open_profile(profile: &str) -> Result<Self, StorageError> {
        let clean = sanitize_profile(profile);
        let dir = data_dir()?;
        std::fs::create_dir_all(&dir)?;
        let filename = if clean.eq_ignore_ascii_case("default") {
            "samarium.db".to_string()
        } else {
            format!("samarium_{clean}.db")
        };
        let conn = Connection::open(dir.join(filename))?;
        let storage = Self {
            conn,
            profile_name: profile.to_string(),
        };
        storage.init_schema()?;
        Ok(storage)
    }

    pub fn list_profiles() -> Vec<String> {
        let mut profiles = vec!["Default".to_string()];
        if let Ok(dir) = data_dir() {
            if let Ok(entries) = std::fs::read_dir(dir) {
                for entry in entries.flatten() {
                    let name = entry.file_name().to_string_lossy().to_string();
                    if let Some(rest) = name.strip_prefix("samarium_").and_then(|s| s.strip_suffix(".db")) {
                        if !rest.is_empty() && !profiles.iter().any(|p| p.eq_ignore_ascii_case(rest)) {
                            profiles.push(rest.to_string());
                        }
                    }
                }
            }
        }
        profiles
    }

    pub fn open_in_memory() -> Result<Self, StorageError> {
        let conn = Connection::open_in_memory()?;
        let storage = Self {
            conn,
            profile_name: "Memory".to_string(),
        };
        storage.init_schema()?;
        Ok(storage)
    }

    fn init_schema(&self) -> Result<(), StorageError> {
        self.conn.execute_batch(
            r#"
            PRAGMA journal_mode = WAL;
            CREATE TABLE IF NOT EXISTS history (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                url TEXT NOT NULL,
                title TEXT NOT NULL,
                visited_at INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_history_visited ON history(visited_at DESC);

            CREATE TABLE IF NOT EXISTS bookmarks (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                url TEXT NOT NULL UNIQUE,
                title TEXT NOT NULL,
                folder TEXT NOT NULL DEFAULT 'General',
                created_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS site_permissions (
                domain TEXT PRIMARY KEY,
                adblock_enabled INTEGER NOT NULL DEFAULT 1,
                allow_images INTEGER NOT NULL DEFAULT 1,
                allow_scripts INTEGER NOT NULL DEFAULT 1
            );

            CREATE TABLE IF NOT EXISTS notes (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                title TEXT NOT NULL,
                body TEXT NOT NULL,
                source_url TEXT NOT NULL DEFAULT '',
                created_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS user_scripts (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                name TEXT NOT NULL UNIQUE,
                match_pattern TEXT NOT NULL DEFAULT '*',
                code TEXT NOT NULL,
                enabled INTEGER NOT NULL DEFAULT 1
            );

            CREATE TABLE IF NOT EXISTS downloads (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                url TEXT NOT NULL,
                filename TEXT NOT NULL,
                save_path TEXT NOT NULL,
                bytes_received INTEGER NOT NULL DEFAULT 0,
                status TEXT NOT NULL DEFAULT 'Completed',
                created_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS vault (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                site TEXT NOT NULL,
                username TEXT NOT NULL,
                password TEXT NOT NULL,
                notes TEXT NOT NULL DEFAULT ''
            );

            CREATE TABLE IF NOT EXISTS kv_store (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );
            "#,
        )?;
        Ok(())
    }

    // --- History ---
    pub fn record_visit(&self, url: &str, title: &str) -> Result<(), StorageError> {
        if url.starts_with("samarium://") || url.starts_with("aether://") {
            return Ok(());
        }
        self.conn.execute(
            "INSERT INTO history (url, title, visited_at) VALUES (?1, ?2, ?3)",
            params![url, title, unix_now()],
        )?;
        Ok(())
    }

    pub fn recent_history(&self, limit: usize) -> Result<Vec<HistoryEntry>, StorageError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, url, title, visited_at FROM history ORDER BY visited_at DESC, id DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit as i64], |r| {
            Ok(HistoryEntry {
                id: r.get(0)?,
                url: r.get(1)?,
                title: r.get(2)?,
                visited_at: r.get(3)?,
            })
        })?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    pub fn search_history(&self, query: &str, limit: usize) -> Result<Vec<HistoryEntry>, StorageError> {
        let pattern = format!("%{}%", query.trim());
        let mut stmt = self.conn.prepare(
            "SELECT id, url, title, visited_at FROM history
             WHERE url LIKE ?1 OR title LIKE ?1
             ORDER BY visited_at DESC, id DESC LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![pattern, limit as i64], |r| {
            Ok(HistoryEntry {
                id: r.get(0)?,
                url: r.get(1)?,
                title: r.get(2)?,
                visited_at: r.get(3)?,
            })
        })?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    pub fn clear_history(&self) -> Result<(), StorageError> {
        self.conn.execute("DELETE FROM history", [])?;
        Ok(())
    }

    // --- Bookmarks ---
    pub fn add_bookmark(&self, url: &str, title: &str, folder: &str) -> Result<(), StorageError> {
        self.conn.execute(
            "INSERT INTO bookmarks (url, title, folder, created_at) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(url) DO UPDATE SET title = excluded.title, folder = excluded.folder",
            params![url, title, folder, unix_now()],
        )?;
        Ok(())
    }

    pub fn remove_bookmark(&self, url: &str) -> Result<(), StorageError> {
        self.conn
            .execute("DELETE FROM bookmarks WHERE url = ?1", params![url])?;
        Ok(())
    }

    pub fn is_bookmarked(&self, url: &str) -> Result<bool, StorageError> {
        let count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM bookmarks WHERE url = ?1",
            params![url],
            |r| r.get(0),
        )?;
        Ok(count > 0)
    }

    pub fn list_bookmarks(&self) -> Result<Vec<Bookmark>, StorageError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, url, title, folder, created_at FROM bookmarks ORDER BY created_at DESC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(Bookmark {
                id: r.get(0)?,
                url: r.get(1)?,
                title: r.get(2)?,
                folder: r.get(3)?,
                created_at: r.get(4)?,
            })
        })?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    // --- Notes / Web Clipper ---
    pub fn add_note(&self, title: &str, body: &str, source_url: &str) -> Result<(), StorageError> {
        self.conn.execute(
            "INSERT INTO notes (title, body, source_url, created_at) VALUES (?1, ?2, ?3, ?4)",
            params![title, body, source_url, unix_now()],
        )?;
        Ok(())
    }

    pub fn list_notes(&self) -> Result<Vec<Note>, StorageError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, title, body, source_url, created_at FROM notes ORDER BY created_at DESC, id DESC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(Note {
                id: r.get(0)?,
                title: r.get(1)?,
                body: r.get(2)?,
                source_url: r.get(3)?,
                created_at: r.get(4)?,
            })
        })?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    pub fn delete_note(&self, id: i64) -> Result<(), StorageError> {
        self.conn.execute("DELETE FROM notes WHERE id = ?1", params![id])?;
        Ok(())
    }

    // --- User Scripts ---
    pub fn save_user_script(
        &self,
        name: &str,
        match_pattern: &str,
        code: &str,
        enabled: bool,
    ) -> Result<(), StorageError> {
        self.conn.execute(
            "INSERT INTO user_scripts (name, match_pattern, code, enabled) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(name) DO UPDATE SET match_pattern = excluded.match_pattern, code = excluded.code, enabled = excluded.enabled",
            params![name, match_pattern, code, enabled as i64],
        )?;
        Ok(())
    }

    pub fn list_user_scripts(&self) -> Result<Vec<UserScript>, StorageError> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, name, match_pattern, code, enabled FROM user_scripts ORDER BY id ASC")?;
        let rows = stmt.query_map([], |r| {
            Ok(UserScript {
                id: r.get(0)?,
                name: r.get(1)?,
                match_pattern: r.get(2)?,
                code: r.get(3)?,
                enabled: r.get::<_, i64>(4)? != 0,
            })
        })?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    pub fn delete_user_script(&self, id: i64) -> Result<(), StorageError> {
        self.conn
            .execute("DELETE FROM user_scripts WHERE id = ?1", params![id])?;
        Ok(())
    }

    // --- Downloads ---
    pub fn record_download(
        &self,
        url: &str,
        filename: &str,
        save_path: &str,
        bytes_received: i64,
        status: &str,
    ) -> Result<(), StorageError> {
        self.conn.execute(
            "INSERT INTO downloads (url, filename, save_path, bytes_received, status, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![url, filename, save_path, bytes_received, status, unix_now()],
        )?;
        Ok(())
    }

    pub fn list_downloads(&self) -> Result<Vec<DownloadRecord>, StorageError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, url, filename, save_path, bytes_received, status, created_at FROM downloads ORDER BY created_at DESC, id DESC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(DownloadRecord {
                id: r.get(0)?,
                url: r.get(1)?,
                filename: r.get(2)?,
                save_path: r.get(3)?,
                bytes_received: r.get(4)?,
                status: r.get(5)?,
                created_at: r.get(6)?,
            })
        })?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    pub fn clear_downloads(&self) -> Result<(), StorageError> {
        self.conn.execute("DELETE FROM downloads", [])?;
        Ok(())
    }

    // --- Bitwarden / Password Vault ---
    pub fn add_vault_entry(
        &self,
        site: &str,
        username: &str,
        password: &str,
        notes: &str,
    ) -> Result<(), StorageError> {
        self.conn.execute(
            "INSERT INTO vault (site, username, password, notes) VALUES (?1, ?2, ?3, ?4)",
            params![site, username, password, notes],
        )?;
        Ok(())
    }

    pub fn list_vault_entries(&self) -> Result<Vec<VaultEntry>, StorageError> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, site, username, password, notes FROM vault ORDER BY site ASC")?;
        let rows = stmt.query_map([], |r| {
            Ok(VaultEntry {
                id: r.get(0)?,
                site: r.get(1)?,
                username: r.get(2)?,
                password: r.get(3)?,
                notes: r.get(4)?,
            })
        })?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    pub fn delete_vault_entry(&self, id: i64) -> Result<(), StorageError> {
        self.conn
            .execute("DELETE FROM vault WHERE id = ?1", params![id])?;
        Ok(())
    }

    /// Import standard Bitwarden CSV export (`folder,favorite,type,name,notes,fields,reprompt,login_uri,login_username,login_password,...`).
    pub fn import_bitwarden_csv(&self, csv_text: &str) -> Result<usize, StorageError> {
        let mut imported = 0usize;
        for (idx, line) in csv_text.lines().enumerate() {
            let trimmed = line.trim();
            if trimmed.is_empty() || (idx == 0 && trimmed.to_ascii_lowercase().contains("login_username")) {
                continue;
            }
            let cols = split_csv_line(trimmed);
            if cols.len() >= 10 {
                let site = if !cols[7].is_empty() { &cols[7] } else { &cols[3] };
                let user = &cols[8];
                let pass = &cols[9];
                let notes = &cols[4];
                if !site.is_empty() && (!user.is_empty() || !pass.is_empty()) {
                    self.add_vault_entry(site, user, pass, notes)?;
                    imported += 1;
                }
            }
        }
        Ok(imported)
    }

    // --- Site Permissions ---
    pub fn get_site_permissions(&self, domain: &str) -> SitePermissions {
        let mut stmt = match self.conn.prepare(
            "SELECT adblock_enabled, allow_images, allow_scripts FROM site_permissions WHERE domain = ?1",
        ) {
            Ok(s) => s,
            Err(_) => return SitePermissions::default_for(domain),
        };
        let res = stmt.query_row(params![domain], |r| {
            Ok(SitePermissions {
                domain: domain.to_string(),
                adblock_enabled: r.get::<_, i64>(0)? != 0,
                allow_images: r.get::<_, i64>(1)? != 0,
                allow_scripts: r.get::<_, i64>(2)? != 0,
            })
        });
        res.unwrap_or_else(|_| SitePermissions::default_for(domain))
    }

    pub fn save_site_permissions(&self, perm: &SitePermissions) -> Result<(), StorageError> {
        self.conn.execute(
            "INSERT INTO site_permissions (domain, adblock_enabled, allow_images, allow_scripts)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(domain) DO UPDATE SET
               adblock_enabled = excluded.adblock_enabled,
               allow_images = excluded.allow_images,
               allow_scripts = excluded.allow_scripts",
            params![
                perm.domain,
                perm.adblock_enabled as i64,
                perm.allow_images as i64,
                perm.allow_scripts as i64,
            ],
        )?;
        Ok(())
    }

    // --- Session & Settings ---
    pub fn save_session(&self, session: &SavedSession) -> Result<(), StorageError> {
        let json = serde_json::to_string(session)?;
        self.conn.execute(
            "INSERT INTO kv_store (key, value) VALUES ('session', ?1)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![json],
        )?;
        Ok(())
    }

    pub fn load_session(&self) -> Result<Option<SavedSession>, StorageError> {
        let mut stmt = self
            .conn
            .prepare("SELECT value FROM kv_store WHERE key = 'session'")?;
        let mut rows = stmt.query([])?;
        if let Some(row) = rows.next()? {
            let val: String = row.get(0)?;
            let session: SavedSession = serde_json::from_str(&val)?;
            Ok(Some(session))
        } else {
            Ok(None)
        }
    }

    pub fn save_settings(&self, settings: &BrowserSettings) -> Result<(), StorageError> {
        let json = serde_json::to_string(settings)?;
        self.conn.execute(
            "INSERT INTO kv_store (key, value) VALUES ('settings', ?1)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![json],
        )?;
        Ok(())
    }

    pub fn load_settings(&self) -> Result<BrowserSettings, StorageError> {
        let mut stmt = self
            .conn
            .prepare("SELECT value FROM kv_store WHERE key = 'settings'")?;
        let mut rows = stmt.query([])?;
        if let Some(row) = rows.next()? {
            let val: String = row.get(0)?;
            Ok(serde_json::from_str(&val).unwrap_or_default())
        } else {
            Ok(BrowserSettings::default())
        }
    }
}

fn split_csv_line(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    for ch in line.chars() {
        match ch {
            '"' => in_quotes = !in_quotes,
            ',' if !in_quotes => {
                out.push(std::mem::take(&mut cur));
            }
            _ => cur.push(ch),
        }
    }
    out.push(cur);
    out
}

fn sanitize_profile(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .collect();
    if cleaned.is_empty() {
        "Default".to_string()
    } else {
        cleaned
    }
}

fn copy_dir_recursive_skip_cache(src: &std::path::Path, dst: &std::path::Path) {
    let _ = std::fs::create_dir_all(dst);
    let Ok(entries) = std::fs::read_dir(src) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        // Skip ephemeral WebView2 caches so first-launch migration is near-instant
        if matches!(
            name_str.as_ref(),
            "Cache" | "Code Cache" | "GPUCache" | "GrShaderCache" | "GraphiteDawnCache" | "ShaderCache"
        ) {
            continue;
        }
        let target_name = if name_str == "aether.db" {
            "samarium.db".to_string()
        } else if name_str == "aether.db-wal" {
            "samarium.db-wal".to_string()
        } else if name_str == "aether.db-shm" {
            "samarium.db-shm".to_string()
        } else if let Some(rest) = name_str.strip_prefix("aether_") {
            format!("samarium_{rest}")
        } else {
            name_str.to_string()
        };
        let dst_path = dst.join(target_name);
        if path.is_dir() {
            copy_dir_recursive_skip_cache(&path, &dst_path);
        } else if !dst_path.exists() {
            let _ = std::fs::copy(&path, &dst_path);
        }
    }
}

/// Automatically migrates legacy Aether Browser data (`%APPDATA%\Aether\AetherBrowser` and
/// `G:\My Drive\AetherSync\aether_sync.enc`) to Samarium on first launch without deleting originals.
pub fn migrate_legacy_aether_data() {
    static MIGRATED: std::sync::OnceLock<()> = std::sync::OnceLock::new();
    MIGRATED.get_or_init(|| {
        if let (Some(old_proj), Some(new_proj)) = (
            ProjectDirs::from("dev", "Aether", "AetherBrowser"),
            ProjectDirs::from("dev", "Samarium", "SamariumBrowser"),
        ) {
            let old_dir = old_proj.data_dir();
            let new_dir = new_proj.data_dir();
            if old_dir.exists() && !new_dir.join("samarium.db").exists() {
                copy_dir_recursive_skip_cache(old_dir, new_dir);
            }
        }
        let old_sync = std::path::Path::new("G:\\My Drive\\AetherSync\\aether_sync.enc");
        let new_sync_dir = std::path::Path::new("G:\\My Drive\\SamariumSync");
        let new_sync = new_sync_dir.join("samarium_sync.enc");
        if old_sync.exists() && !new_sync.exists() {
            let _ = std::fs::create_dir_all(new_sync_dir);
            let _ = std::fs::copy(old_sync, new_sync);
        }
    });
}

pub fn data_dir() -> Result<PathBuf, StorageError> {
    migrate_legacy_aether_data();
    if let Some(proj) = ProjectDirs::from("dev", "Samarium", "SamariumBrowser") {
        Ok(proj.data_dir().to_path_buf())
    } else {
        Ok(PathBuf::from("."))
    }
}

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn persists_notes_scripts_vault_and_encrypted_sync() {
        let store = Storage::open_in_memory().unwrap();
        store
            .add_bookmark("https://example.com", "Example", "General")
            .unwrap();
        store
            .add_note("Rust Note", "Samarium is fast", "https://example.com")
            .unwrap();
        store
            .save_user_script("Hello", "*", "console.log('hi')", true)
            .unwrap();

        let csv = "folder,favorite,type,name,notes,fields,reprompt,login_uri,login_username,login_password\n,,login,GitHub,dev,,,https://github.com,farid,secret123";
        assert_eq!(store.import_bitwarden_csv(csv).unwrap(), 1);
        assert_eq!(store.list_vault_entries().unwrap().len(), 1);

        let tmp = std::env::temp_dir().join("samarium_sync_test.enc");
        let count = sync::export_encrypted_sync(
            &store,
            &Workspace::default_list(),
            "my-strong-passphrase",
            &tmp,
        )
        .unwrap();
        assert_eq!(count, 3);

        let store2 = Storage::open_in_memory().unwrap();
        let bundle = sync::import_encrypted_sync(&store2, "my-strong-passphrase", &tmp).unwrap();
        assert_eq!(bundle.bookmarks.len(), 1);
        assert_eq!(bundle.notes.len(), 1);
        assert_eq!(bundle.user_scripts.len(), 1);
        let _ = std::fs::remove_file(tmp);
    }
}
