#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod panels;
mod theme;
mod webview_host;
mod win32_utils;

use base64::Engine as _;
use browser_ai::{
    ask_ai, check_github_update, start_control_server, AiProviderKind, BrowserSnapshot,
    ControlServerHandle, LinkSummary, McpToolReply, RemoteCommand, TabSummary, UpdateInfo,
};
use browser_plugins::{PluginHost, PluginManifest};
use browser_storage::sync::{export_encrypted_sync, import_encrypted_sync};
use browser_storage::{
    AiProvider, BrowserSettings, DohPref, NewTabMode, SavedSession, SavedTab, SearchEnginePref,
    StartupMode, Storage, TabPosition, ThemePreset, Workspace,
};
use eframe::egui;
use egui::{
    Align, Color32, ColorImage, CornerRadius, CursorIcon, FontId, Frame, Key, Layout, Margin, Pos2,
    Rect, ResizeDirection, RichText, ScrollArea, Sense, Stroke, StrokeKind, TextEdit,
    TextureHandle, TextureOptions, Vec2, ViewportCommand,
};
use engine_css::{compute_styles, parse_stylesheet, StyledTree};
use engine_html::{parse_html, Document, NodeKind};
use engine_js::{matches_url_pattern, ConsoleLevel, JsConsoleEntry, JsRuntime};
use engine_layout::{layout_document, LayoutOutput};
use engine_net::{
    resolve_input, resolve_url, strip_tracking_params, AdBlocker, DohProvider, HttpClient,
    SearchEngine,
};
use engine_render::{decode_image_to_color_image, paint_page};
use panels::{
    render_devtools_panel, render_reader_mode, render_right_drawer, AiMessage, DevToolsUiState,
    NetworkLogEntry, RightPanelAction, RightPanelState, RightPanelTab,
};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use theme::{
    apply_theme, domain_from_url, gemini_chip, icon_button, icon_button_enabled,
    install_windows_fonts, paint_clock_icon, paint_search_icon, pill_chip, site_badge, truncate,
    window_control_btn, Palette, WinControlKind,
};
use webview_host::{should_auto_webview, PersonaConfig, WebViewHost, WebViewIpcEvent};
use win32_utils::{
    clip_child_webviews_left, get_process_memory_mb, hwnd_from_frame, is_win_key_down,
    reclaim_keyboard_focus, snap_window, start_window_drag, trim_windows_working_set,
    SnapDirection,
};

const APP_LOGO_PNG: &[u8] = include_bytes!("../../../assets/samarium.png");

fn load_window_icon() -> Option<egui::IconData> {
    let img = image::load_from_memory(APP_LOGO_PNG).ok()?.to_rgba8();
    let (w, h) = img.dimensions();
    Some(egui::IconData {
        rgba: img.into_raw(),
        width: w,
        height: h,
    })
}

fn main() -> eframe::Result<()> {
    // Universal MCP stdio bridge mode for Claude Code, Codex CLI, Cursor, Claude Desktop, Windsurf, etc.
    if std::env::args().any(|a| a == "--mcp-stdio") {
        let slim = std::env::args().any(|a| a == "--slim");
        browser_ai::run_mcp_stdio_bridge(47777, slim);
        return Ok(());
    }

    env_logger::init();

    #[cfg(target_os = "windows")]
    let wgpu_options = eframe::egui_wgpu::WgpuConfiguration {
        wgpu_setup: eframe::egui_wgpu::WgpuSetup::CreateNew(
            eframe::egui_wgpu::WgpuSetupCreateNew {
                instance_descriptor: eframe::wgpu::InstanceDescriptor {
                    backends: eframe::wgpu::Backends::DX12,
                    flags: eframe::wgpu::InstanceFlags::empty(),
                    ..Default::default()
                },
                power_preference: eframe::wgpu::PowerPreference::LowPower,
                device_descriptor: Arc::new(|adapter| {
                    let base_limits = adapter.limits();
                    eframe::wgpu::DeviceDescriptor {
                        label: Some("samarium-low-ram-device"),
                        required_features: eframe::wgpu::Features::empty(),
                        required_limits: eframe::wgpu::Limits::downlevel_webgl2_defaults()
                            .using_resolution(base_limits),
                        memory_hints: eframe::wgpu::MemoryHints::MemoryUsage,
                    }
                }),
                ..Default::default()
            },
        ),
        ..Default::default()
    };

    #[cfg(not(target_os = "windows"))]
    let wgpu_options = eframe::egui_wgpu::WgpuConfiguration::default();

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Samarium")
        .with_inner_size([1360.0, 860.0])
        .with_min_inner_size([800.0, 520.0])
        .with_decorations(false)
        .with_transparent(false);
    if let Some(icon) = load_window_icon() {
        viewport = viewport.with_icon(icon);
    }

    let native_options = eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Wgpu,
        wgpu_options,
        ..Default::default()
    };

    eframe::run_native(
        "Samarium",
        native_options,
        Box::new(|cc| Ok(Box::new(SamariumApp::new(cc)))),
    )
}

enum WorkerEvent {
    PageLoaded {
        tab_id: u64,
        request_id: u64,
        final_url: String,
        title: String,
        doc: Document,
        styled: StyledTree,
        blocked: usize,
        load_ms: u64,
        console: Vec<JsConsoleEntry>,
        network: Vec<NetworkLogEntry>,
    },
    PageError {
        tab_id: u64,
        request_id: u64,
        url: String,
        error: String,
    },
    ImageLoaded {
        tab_id: u64,
        request_id: u64,
        src: String,
        image: ColorImage,
    },
    GeminiReply(Result<String, String>),
    DownloadFinished {
        url: String,
        filename: String,
        save_path: String,
        bytes: usize,
        ok: bool,
    },
    Suggestions {
        request_id: u64,
        items: Vec<String>,
    },
    FaviconLoaded {
        domain: String,
        image: ColorImage,
    },
    UpdateAvailable(UpdateInfo),
    FilterListsLoaded {
        lists: Vec<String>,
        fetched_count: usize,
    },
    Toast(String),
}

enum PageState {
    Internal,
    Hibernated,
    Loading(String),
    Ready {
        doc: Document,
        styled: StyledTree,
        cached_layout: Option<(f32, LayoutOutput)>,
        textures: HashMap<String, TextureHandle>,
        form_values: HashMap<usize, String>,
    },
    Error {
        url: String,
        message: String,
    },
}

struct Tab {
    id: u64,
    title: String,
    url: String,
    pinned: bool,
    is_private: bool,
    reader_mode: bool,
    use_webview2: bool,
    workspace_id: String,
    group: Option<String>,
    audio_playing: bool,
    muted: bool,
    blocked_count: usize,
    last_load_ms: Option<u64>,
    history: Vec<String>,
    history_index: usize,
    request_id: u64,
    scroll_offset_y: f32,
    console_logs: Vec<JsConsoleEntry>,
    network_logs: Vec<NetworkLogEntry>,
    cached_markdown: String,
    state: PageState,
}

impl Tab {
    fn new(id: u64, initial_url: String, workspace_id: String, is_private: bool) -> Self {
        let is_internal = initial_url.starts_with("samarium://");
        let title = internal_title(&initial_url).unwrap_or_else(|| initial_url.clone());
        let state = if is_internal {
            PageState::Internal
        } else {
            PageState::Loading(initial_url.clone())
        };
        Self {
            id,
            title,
            url: initial_url.clone(),
            pinned: false,
            is_private,
            reader_mode: false,
            use_webview2: false,
            workspace_id,
            group: None,
            audio_playing: false,
            muted: false,
            blocked_count: 0,
            last_load_ms: None,
            history: vec![initial_url],
            history_index: 0,
            request_id: 0,
            scroll_offset_y: 0.0,
            console_logs: Vec::new(),
            network_logs: Vec::new(),
            cached_markdown: String::new(),
            state,
        }
    }

    fn can_go_back(&self) -> bool {
        self.history_index > 0
    }

    fn can_go_forward(&self) -> bool {
        self.history_index + 1 < self.history.len()
    }

    fn is_hibernated(&self) -> bool {
        matches!(self.state, PageState::Hibernated)
    }

    fn hibernate(&mut self) {
        if !self.url.starts_with("samarium://") && !self.pinned {
            self.state = PageState::Hibernated;
        }
    }

    fn extracted_text(&self) -> String {
        match &self.state {
            PageState::Ready { doc, .. } => doc.text_content(doc.body()),
            _ => self.cached_markdown.clone(),
        }
    }

    fn extracted_markdown(&self) -> String {
        match &self.state {
            PageState::Ready { doc, .. } => doc.to_markdown(),
            _ => self.cached_markdown.clone(),
        }
    }

    fn extracted_links(&self) -> Vec<LinkSummary> {
        let mut links = Vec::new();
        if let PageState::Ready { doc, .. } = &self.state {
            for node in &doc.nodes {
                if let NodeKind::Element(el) = &node.kind {
                    if el.tag == "a" {
                        if let Some(href) = el.href() {
                            if let Some(abs) = resolve_url(&self.url, href) {
                                let text = doc.text_content(node.id).trim().to_string();
                                if !text.is_empty() {
                                    links.push(LinkSummary { text, href: abs });
                                    if links.len() >= 60 {
                                        break;
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        links
    }
}

fn internal_title(url: &str) -> Option<String> {
    match url {
        "samarium://newtab" => Some("New Tab".to_string()),
        "samarium://history" => Some("History".to_string()),
        "samarium://bookmarks" => Some("Bookmarks".to_string()),
        "samarium://downloads" => Some("Downloads".to_string()),
        "samarium://plugins" => Some("Plugins & Scripts".to_string()),
        "samarium://settings" => Some("Settings".to_string()),
        "samarium://tasks" => Some("Task Manager".to_string()),
        _ => None,
    }
}

enum CommandAction {
    SwitchTab(usize),
    NewTab,
    NewPrivateTab,
    ToggleSplitScreen,
    ToggleDevTools,
    ToggleGemini,
    ToggleNotes,
    ToggleVault,
    ToggleReaderMode,
    ToggleEngineMode,
    TakeScreenshot,
    HibernateInactive,
    ToggleAdBlock,
    ToggleTabPosition,
    CycleTheme,
    OpenUrl(String),
    SwitchWorkspace(String),
}

struct OmniboxItem {
    is_history: bool,
    display: String,
    target: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SettingsTab {
    General,
    Appearance,
    Privacy,
    Performance,
    AiMcp,
    SyncProfiles,
    ShortcutsAbout,
}

impl SettingsTab {
    fn all() -> &'static [SettingsTab] {
        &[
            SettingsTab::General,
            SettingsTab::Appearance,
            SettingsTab::Privacy,
            SettingsTab::Performance,
            SettingsTab::AiMcp,
            SettingsTab::SyncProfiles,
            SettingsTab::ShortcutsAbout,
        ]
    }

    fn label(self) -> &'static str {
        match self {
            SettingsTab::General => "General",
            SettingsTab::Appearance => "Appearance",
            SettingsTab::Privacy => "Privacy & Security",
            SettingsTab::Performance => "Performance",
            SettingsTab::AiMcp => "AI & MCP",
            SettingsTab::SyncProfiles => "Sync & Profiles",
            SettingsTab::ShortcutsAbout => "Shortcuts & About",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            SettingsTab::General => "⚙",
            SettingsTab::Appearance => "★",
            SettingsTab::Privacy => "🔒",
            SettingsTab::Performance => "⚡",
            SettingsTab::AiMcp => "●",
            SettingsTab::SyncProfiles => "👤",
            SettingsTab::ShortcutsAbout => "ℹ",
        }
    }

    fn keywords(self) -> &'static str {
        match self {
            SettingsTab::General => "general startup homepage new tab search engine brave google downloads language",
            SettingsTab::Appearance => "appearance theme dark light nord catppuccin emerald tab bar sidebar address bar extensions zoom font scroll",
            SettingsTab::Privacy => "privacy security adblock blocker tracker cookies do not track dnt https dns doh clear history downloads",
            SettingsTab::Performance => "performance engine webview2 rust memory ram hibernate gpu directx12",
            SettingsTab::AiMcp => "ai gemini api key model mcp claude code codex cursor windsurf antigravity stdio http port",
            SettingsTab::SyncProfiles => "sync google drive encrypted aes passphrase profiles vault bitwarden password",
            SettingsTab::ShortcutsAbout => "shortcuts vim keyboard about version reset defaults github",
        }
    }
}

struct SamariumApp {
    tabs: Vec<Tab>,
    active_tab: usize,
    split_tab: Option<usize>,
    split_ratio: f32,
    workspaces: Vec<Workspace>,
    active_workspace_id: String,
    new_workspace_name: String,
    adding_workspace: bool,
    new_profile_name: String,
    new_script_name: String,
    new_script_pattern: String,
    new_script_code: String,
    download_url_input: String,
    sync_passphrase: String,
    next_tab_id: u64,
    address_input: String,
    address_bar_rect: Rect,
    active_viewport_rect: Rect,
    main_hwnd: Option<isize>,
    sidebar_anim_w: f32,
    last_wv_clip_px: i32,
    webview_host: WebViewHost,
    ipc_rx: Receiver<WebViewIpcEvent>,
    closed_tabs: Vec<SavedTab>,
    dragging_tab: Option<usize>,
    show_find_bar: bool,
    find_query: String,
    find_count: usize,
    show_downloads_popover: bool,
    downloads_btn_rect: Rect,
    show_screenshot_popover: bool,
    available_update: Option<UpdateInfo>,
    custom_adblock_rule_input: String,
    favicons: HashMap<String, TextureHandle>,
    favicon_requested: HashSet<String>,
    app_logo_tex: Option<TextureHandle>,
    suggestions: Vec<String>,
    omnibox_items: Vec<OmniboxItem>,
    inline_autocomplete: Option<(String, String)>, // (ghost_suffix, full_url)
    last_suggest_query: String,
    last_typed_at: Option<Instant>,
    suggest_request_id: u64,
    show_suggestions: bool,
    selected_suggestion: Option<usize>,
    newtab_query: String,
    history_search: String,
    focus_address_bar: bool,
    sidebar_hovered: bool,
    sidebar_keep_open_until: Option<Instant>,
    tab_context_menu: Option<(usize, Pos2)>,
    hovered_link: Option<String>,
    show_site_popover: bool,
    show_extensions_popover: bool,
    show_mcp_popover: bool,
    extensions_bar_rect: Rect,
    settings_tab: SettingsTab,
    settings_search: String,
    show_command_palette: bool,
    palette_query: String,
    palette_selected: usize,
    total_blocked: usize,
    devtools: DevToolsUiState,
    right_panel: RightPanelState,
    toast: Option<(String, Instant)>,
    adblocker: AdBlocker,
    plugin_host: PluginHost,
    settings: BrowserSettings,
    storage: Option<Storage>,
    http: HttpClient,
    tx: Sender<WorkerEvent>,
    rx: Receiver<WorkerEvent>,
    mcp_snapshot: Arc<Mutex<BrowserSnapshot>>,
    mcp_rx: Receiver<RemoteCommand>,
    mcp_auth_token: Arc<Mutex<Option<String>>>,
    mcp_handle: ControlServerHandle,
    pending_rpc: HashMap<u64, SyncSender<McpToolReply>>,
    next_rpc_id: u64,
}

impl SamariumApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        install_windows_fonts(&cc.egui_ctx);

        let storage = Storage::open_default().ok();
        let mut settings = storage
            .as_ref()
            .map(|s| s.load_settings().unwrap_or_default())
            .unwrap_or_default();
        if settings.sync_folder.eq_ignore_ascii_case("G:\\My Drive\\AetherSync") {
            settings.sync_folder = "G:\\My Drive\\SamariumSync".to_string();
            if let Some(s) = &storage {
                let _ = s.save_settings(&settings);
            }
        }

        apply_theme(&cc.egui_ctx, settings.theme);

        let (ipc_tx, ipc_rx) = mpsc::channel();
        let mut adblocker = AdBlocker::new(settings.adblock_enabled);
        adblocker.set_allowlist(&settings.adblock_allowlist);
        adblocker.set_custom_rules(&settings.adblock_custom_rules);
        let cached_lists = load_cached_filter_lists();
        if !cached_lists.is_empty() {
            adblocker.set_subscription_lists(&cached_lists);
        }
        let cli_cdp_port = parse_cli_cdp_port();
        let persona = persona_from_settings(&settings, cli_cdp_port);
        let webview_host = WebViewHost::new(
            settings.adblock_enabled,
            settings.auto_reject_cookies,
            settings.adblock_allowlist.clone(),
            settings.adblock_custom_rules.clone(),
            persona,
            Some(ipc_tx),
        );

        let http = HttpClient::with_full_config(
            doh_from_pref(settings.doh_provider),
            settings.block_third_party_cookies,
            settings.block_private_network,
            Some(settings.profile_proxy.as_str()),
        );

        let (tx, rx) = mpsc::channel();
        if settings.auto_check_updates {
            let tx_upd = tx.clone();
            let ctx_upd = cc.egui_ctx.clone();
            std::thread::spawn(move || {
                if let Some(info) = check_github_update(env!("CARGO_PKG_VERSION")) {
                    let _ = tx_upd.send(WorkerEvent::UpdateAvailable(info));
                    ctx_upd.request_repaint();
                }
            });
        }
        let mcp_snapshot = Arc::new(Mutex::new(BrowserSnapshot::default()));
        let (mcp_tx, mcp_rx) = mpsc::channel();
        let mcp_auth_token = Arc::new(Mutex::new(
            if settings.mcp_auth_token.trim().is_empty() {
                None
            } else {
                Some(settings.mcp_auth_token.trim().to_string())
            },
        ));
        let wake_ctx = cc.egui_ctx.clone();
        let mcp_handle = if settings.mcp_enabled {
            start_control_server(
                settings.mcp_port,
                mcp_snapshot.clone(),
                mcp_tx,
                mcp_auth_token.clone(),
                Arc::new(move || wake_ctx.request_repaint()),
            )
        } else {
            ControlServerHandle {
                port: settings.mcp_port,
                running: false,
            }
        };

        let app_logo_tex = decode_image_to_color_image(APP_LOGO_PNG)
            .map(|img| cc.egui_ctx.load_texture("samarium-app-logo", img, TextureOptions::LINEAR));

        let mut app = Self {
            tabs: Vec::new(),
            active_tab: 0,
            split_tab: None,
            split_ratio: 0.5,
            workspaces: Workspace::default_list(),
            active_workspace_id: "personal".to_string(),
            new_workspace_name: String::new(),
            adding_workspace: false,
            new_profile_name: String::new(),
            new_script_name: String::new(),
            new_script_pattern: "*".to_string(),
            new_script_code: "console.log('Hello from custom script on', document.title);".to_string(),
            download_url_input: String::new(),
            sync_passphrase: String::new(),
            next_tab_id: 1,
            address_input: String::new(),
            address_bar_rect: Rect::NOTHING,
            active_viewport_rect: Rect::NOTHING,
            main_hwnd: None,
            sidebar_anim_w: 52.0,
            last_wv_clip_px: 0,
            webview_host,
            ipc_rx,
            closed_tabs: Vec::new(),
            dragging_tab: None,
            show_find_bar: false,
            find_query: String::new(),
            find_count: 0,
            show_downloads_popover: false,
            downloads_btn_rect: Rect::NOTHING,
            show_screenshot_popover: false,
            available_update: None,
            custom_adblock_rule_input: String::new(),
            favicons: HashMap::new(),
            favicon_requested: HashSet::new(),
            app_logo_tex,
            suggestions: Vec::new(),
            omnibox_items: Vec::new(),
            inline_autocomplete: None,
            last_suggest_query: String::new(),
            last_typed_at: None,
            suggest_request_id: 0,
            show_suggestions: false,
            selected_suggestion: None,
            newtab_query: String::new(),
            history_search: String::new(),
            focus_address_bar: false,
            sidebar_hovered: false,
            sidebar_keep_open_until: None,
            tab_context_menu: None,
            hovered_link: None,
            show_site_popover: false,
            show_extensions_popover: false,
            show_mcp_popover: false,
            extensions_bar_rect: Rect::NOTHING,
            settings_tab: SettingsTab::General,
            settings_search: String::new(),
            show_command_palette: false,
            palette_query: String::new(),
            palette_selected: 0,
            total_blocked: 0,
            devtools: DevToolsUiState::default(),
            right_panel: RightPanelState::default(),
            toast: None,
            adblocker,
            plugin_host: PluginHost::load_default(),
            settings,
            storage,
            http,
            tx,
            rx,
            mcp_snapshot,
            mcp_rx,
            mcp_auth_token,
            mcp_handle,
            pending_rpc: HashMap::new(),
            next_rpc_id: 1,
        };

        app.webview_host.sync_plugins(&app.plugin_host.plugins);
        app.restore_session_or_newtab(&cc.egui_ctx);
        app.update_mcp_snapshot();
        app
    }

    fn restore_session_or_newtab(&mut self, ctx: &egui::Context) {
        self.tabs.clear();
        self.split_tab = None;
        let restored = self
            .storage
            .as_ref()
            .and_then(|s| s.load_session().ok().flatten());

        if let Some(session) = restored {
            if !session.workspaces.is_empty() {
                self.workspaces = session.workspaces;
                self.active_workspace_id = session.active_workspace_id;
            }
            if !session.tabs.is_empty() {
                let target_active = session.active_index.min(session.tabs.len().saturating_sub(1));
                for (i, saved) in session.tabs.into_iter().enumerate() {
                    let ws = if self.workspaces.iter().any(|w| w.id == saved.workspace_id) {
                        saved.workspace_id
                    } else {
                        self.active_workspace_id.clone()
                    };
                    let restored_url = if let Some(rest) = saved.url.strip_prefix("aether://") {
                        format!("samarium://{rest}")
                    } else {
                        saved.url.clone()
                    };
                    let idx = self.open_tab_internal(restored_url.clone(), ws, false, false);
                    self.tabs[idx].pinned = saved.pinned;
                    if !saved.title.is_empty() {
                        self.tabs[idx].title = saved.title;
                    }
                    if !restored_url.starts_with("samarium://") {
                        let use_wv2 = self.settings.default_engine_webview2
                            || (self.settings.auto_webview2 && should_auto_webview(&restored_url));
                        self.tabs[idx].use_webview2 = use_wv2;
                        if i == target_active || saved.pinned {
                            if use_wv2 {
                                self.tabs[idx].state = PageState::Internal;
                            } else {
                                self.start_fetch(idx, restored_url, ctx);
                            }
                        } else {
                            self.tabs[idx].state = PageState::Hibernated;
                        }
                    }
                }
                self.active_tab = target_active;
                self.sync_address_bar();
                return;
            }
        }

        let ws = self.active_workspace_id.clone();
        self.open_tab_internal("samarium://newtab".to_string(), ws, false, true);
    }

    fn switch_profile(&mut self, profile: &str, ctx: &egui::Context) {
        self.persist_session();
        if let Ok(new_store) = Storage::open_profile(profile) {
            let mut new_settings = new_store.load_settings().unwrap_or_default();
            new_settings.active_profile = profile.to_string();
            self.storage = Some(new_store);
            self.settings = new_settings;
            let persona = persona_from_settings(&self.settings, parse_cli_cdp_port());
            self.webview_host.switch_persona(persona);
            self.persist_settings(ctx);
            self.restore_session_or_newtab(ctx);
            self.show_toast(format!("Switched to isolated profile: {profile}"));
        }
    }

    fn refresh_adblock_subscriptions(&self, ctx: &egui::Context) {
        let urls = self.settings.adblock_subscription_urls.clone();
        let http = self.http.clone();
        let tx = self.tx.clone();
        let egui_ctx = ctx.clone();
        std::thread::spawn(move || {
            let cache_dir = filter_lists_dir();
            if let Some(dir) = &cache_dir {
                let _ = std::fs::create_dir_all(dir);
            }
            let mut lists = Vec::new();
            let mut fetched = 0usize;
            for (idx, url) in urls.iter().enumerate() {
                if let Ok(doc) = http.fetch_text(url) {
                    if doc.status < 400 && !doc.body.is_empty() {
                        if let Some(dir) = &cache_dir {
                            let _ = std::fs::write(dir.join(format!("list_{idx}.txt")), &doc.body);
                        }
                        lists.push(doc.body);
                        fetched += 1;
                    }
                }
            }
            let _ = tx.send(WorkerEvent::FilterListsLoaded {
                lists,
                fetched_count: fetched,
            });
            egui_ctx.request_repaint();
        });
    }

    fn show_toast(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), Instant::now()));
    }

    fn palette(&self) -> Palette {
        Palette::from_preset(self.settings.theme)
    }

    fn search_engine(&self) -> SearchEngine {
        match self.settings.search_engine {
            SearchEnginePref::Brave => SearchEngine::Brave,
            SearchEnginePref::Google => SearchEngine::Google,
        }
    }

    fn has_gemini_key(&self) -> bool {
        !self.settings.gemini_api_key.trim().is_empty()
            || std::env::var("GEMINI_API_KEY")
                .map(|v| !v.trim().is_empty())
                .unwrap_or(false)
    }

    fn open_tab_internal(
        &mut self,
        url: String,
        workspace_id: String,
        is_private: bool,
        make_active: bool,
    ) -> usize {
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        self.tabs.push(Tab::new(id, url, workspace_id, is_private));
        let idx = self.tabs.len() - 1;
        if make_active {
            self.active_tab = idx;
            self.sync_address_bar();
        }
        idx
    }

    fn open_new_tab(&mut self, url: String, is_private: bool, ctx: &egui::Context) {
        self.open_new_tab_with_engine(url, is_private, None, ctx);
    }

    fn open_new_tab_with_engine(
        &mut self,
        url: String,
        is_private: bool,
        engine_override: Option<&str>,
        ctx: &egui::Context,
    ) {
        self.show_suggestions = false;
        self.selected_suggestion = None;
        self.inline_autocomplete = None;
        let ws = self.active_workspace_id.clone();
        let idx = self.open_tab_internal(url.clone(), ws, is_private, true);
        if !url.starts_with("samarium://") {
            let use_wv2 = match engine_override {
                Some("rust") => false,
                Some("webview2") => true,
                _ => {
                    self.settings.default_engine_webview2
                        || (self.settings.auto_webview2 && should_auto_webview(&url))
                }
            };
            if use_wv2 {
                self.tabs[idx].use_webview2 = true;
                self.tabs[idx].state = PageState::Internal;
                let tid = self.tabs[idx].id;
                self.webview_host.navigate(tid, &url);
                if !is_private {
                    if let Some(store) = &self.storage {
                        let _ = store.record_visit(&url, &self.tabs[idx].title);
                    }
                }
            } else {
                self.tabs[idx].use_webview2 = false;
                self.start_fetch(idx, url, ctx);
            }
        }
        self.persist_session();
        self.update_mcp_snapshot();
    }

    fn select_tab(&mut self, idx: usize, ctx: &egui::Context) {
        if idx >= self.tabs.len() {
            return;
        }
        self.show_suggestions = false;
        self.selected_suggestion = None;
        self.inline_autocomplete = None;
        self.active_tab = idx;
        self.active_workspace_id = self.tabs[idx].workspace_id.clone();
        if self.tabs[idx].is_hibernated() {
            let url = self.tabs[idx].url.clone();
            if self.tabs[idx].use_webview2 {
                self.tabs[idx].state = PageState::Internal;
                let tid = self.tabs[idx].id;
                self.webview_host.navigate(tid, &url);
            } else {
                self.start_fetch(idx, url, ctx);
            }
        }
        self.sync_address_bar();
        self.persist_session();
        self.update_mcp_snapshot();
    }

    fn close_tab(&mut self, idx: usize) {
        if self.split_tab == Some(idx) {
            self.split_tab = None;
        } else if let Some(st) = self.split_tab {
            if idx < st {
                self.split_tab = Some(st - 1);
            }
        }

        if self.tabs.len() <= 1 {
            let old_id = self.tabs[0].id;
            self.webview_host.close_tab(old_id);
            let id = self.next_tab_id;
            self.next_tab_id += 1;
            let ws = self.active_workspace_id.clone();
            self.tabs[0] = Tab::new(id, "samarium://newtab".to_string(), ws, false);
            self.active_tab = 0;
            self.sync_address_bar();
            self.persist_session();
            self.update_mcp_snapshot();
            return;
        }
        let removed = &self.tabs[idx];
        if !removed.is_private && !removed.url.starts_with("samarium://") {
            self.closed_tabs.push(SavedTab {
                url: removed.url.clone(),
                title: removed.title.clone(),
                pinned: removed.pinned,
                workspace_id: removed.workspace_id.clone(),
                group: removed.group.clone(),
            });
            if self.closed_tabs.len() > 25 {
                self.closed_tabs.remove(0);
            }
        }
        let removed_id = self.tabs[idx].id;
        let was_active = idx == self.active_tab;
        self.webview_host.close_tab(removed_id);
        self.tabs.remove(idx);
        if was_active {
            // Switch to the next tab (or the previous one if closing the last tab)
            self.active_tab = idx.min(self.tabs.len() - 1);
        } else if idx < self.active_tab {
            self.active_tab = self.active_tab.saturating_sub(1);
        } else if self.active_tab >= self.tabs.len() {
            self.active_tab = self.tabs.len() - 1;
        }
        self.active_workspace_id = self.tabs[self.active_tab].workspace_id.clone();
        self.sync_address_bar();
        self.persist_session();
        self.update_mcp_snapshot();
    }

    fn reopen_closed_tab(&mut self, ctx: &egui::Context) {
        if let Some(saved) = self.closed_tabs.pop() {
            self.open_new_tab(saved.url, false, ctx);
            if let Some(tab) = self.tabs.get_mut(self.active_tab) {
                tab.group = saved.group;
                tab.pinned = saved.pinned;
            }
            self.show_toast("Reopened closed tab (Ctrl+Shift+T)");
        } else {
            self.show_toast("No recently closed tabs");
        }
    }

    fn active_site_zoom(&self) -> u32 {
        let url = &self.tabs[self.active_tab].url;
        if url.starts_with("samarium://") {
            return 100;
        }
        let domain = domain_from_url(url);
        self.settings
            .site_zooms
            .get(&domain)
            .copied()
            .unwrap_or(self.settings.default_zoom_percent)
    }

    fn adjust_active_zoom(&mut self, delta: i32, reset: bool, ctx: &egui::Context) {
        let tab = &self.tabs[self.active_tab];
        if tab.url.starts_with("samarium://") {
            return;
        }
        let domain = domain_from_url(&tab.url);
        let cur = self.active_site_zoom() as i32;
        let next = if reset {
            100
        } else {
            (cur + delta).clamp(50, 200) as u32
        };
        if next == self.settings.default_zoom_percent {
            self.settings.site_zooms.remove(&domain);
        } else {
            self.settings.site_zooms.insert(domain, next);
        }
        if tab.use_webview2 {
            self.webview_host.set_zoom(tab.id, next);
        }
        self.persist_settings(ctx);
        self.show_toast(format!("Zoom: {next}%"));
    }

    fn hibernate_inactive_tabs(&mut self) {
        let active = self.active_tab;
        let active_id = self.tabs.get(active).map(|t| t.id);
        let split = self.split_tab;
        let mut count = 0;
        for (i, tab) in self.tabs.iter_mut().enumerate() {
            if i != active && Some(i) != split && !tab.is_hibernated() && !tab.url.starts_with("samarium://") && !tab.pinned {
                tab.hibernate();
                self.webview_host.close_tab(tab.id);
                count += 1;
            }
        }
        let wv_freed = self.webview_host.suspend_inactive(active_id);
        trim_windows_working_set();
        self.show_toast(format!(
            "Freed RAM ({} tabs hibernated, {} WebViews suspended)",
            count, wv_freed
        ));
    }

    fn toggle_split_screen(&mut self, ctx: &egui::Context) {
        if self.split_tab.is_some() {
            self.split_tab = None;
            return;
        }
        let candidate = self
            .tabs
            .iter()
            .enumerate()
            .find(|&(i, t)| i != self.active_tab && t.workspace_id == self.active_workspace_id)
            .map(|(i, _)| i);

        let right_idx = match candidate {
            Some(i) => {
                if self.tabs[i].is_hibernated() {
                    let url = self.tabs[i].url.clone();
                    self.start_fetch(i, url, ctx);
                }
                i
            }
            None => {
                let ws = self.active_workspace_id.clone();
                self.open_tab_internal("samarium://newtab".to_string(), ws, false, false)
            }
        };
        self.split_tab = Some(right_idx);
    }

    fn switch_workspace(&mut self, ws_id: &str, ctx: &egui::Context) {
        self.active_workspace_id = ws_id.to_string();
        if let Some(pos) = self.tabs.iter().position(|t| t.workspace_id == ws_id) {
            self.select_tab(pos, ctx);
        } else {
            self.open_new_tab("samarium://newtab".to_string(), false, ctx);
        }
    }

    fn sync_address_bar(&mut self) {
        if let Some(tab) = self.tabs.get(self.active_tab) {
            if tab.url == "samarium://newtab" {
                self.address_input.clear();
            } else {
                self.address_input = tab.url.clone();
            }
        }
    }

    fn navigate_active(&mut self, raw_input: &str, ctx: &egui::Context) {
        let target = resolve_input(raw_input, self.search_engine());
        self.navigate_tab(self.active_tab, target, true, ctx);
    }

    fn navigate_tab(&mut self, idx: usize, mut url: String, push_history: bool, ctx: &egui::Context) {
        if self.settings.strip_tracking_params
            && (url.starts_with("http://") || url.starts_with("https://"))
        {
            url = strip_tracking_params(&url);
        }
        if idx >= self.tabs.len() {
            return;
        }
        let mut is_wv2 = false;
        let mut tab_id = 0;
        let mut is_priv = false;
        {
            let tab = &mut self.tabs[idx];
            if push_history {
                tab.history.truncate(tab.history_index + 1);
                if tab.history.last().map(String::as_str) != Some(url.as_str()) {
                    tab.history.push(url.clone());
                    tab.history_index = tab.history.len() - 1;
                }
            }
            tab.url = url.clone();
            tab.scroll_offset_y = 0.0;
            if url.starts_with("samarium://") {
                tab.title = internal_title(&url).unwrap_or_else(|| url.clone());
                tab.state = PageState::Internal;
                tab.use_webview2 = false;
                tab.blocked_count = 0;
                tab.request_id += 1;
            } else {
                if self.settings.default_engine_webview2
                    || (self.settings.auto_webview2 && should_auto_webview(&url))
                {
                    tab.use_webview2 = true;
                }
                is_wv2 = tab.use_webview2;
                tab_id = tab.id;
                is_priv = tab.is_private;
                if is_wv2 {
                    tab.title = domain_from_url(&url);
                    tab.state = PageState::Internal;
                }
            }
        }

        if !url.starts_with("samarium://") {
            if is_wv2 {
                self.webview_host.navigate(tab_id, &url);
                if !is_priv {
                    if let Some(store) = &self.storage {
                        let _ = store.record_visit(&url, &domain_from_url(&url));
                    }
                }
            } else {
                self.start_fetch(idx, url, ctx);
            }
        }
        if idx == self.active_tab {
            self.sync_address_bar();
        }
        self.persist_session();
        self.update_mcp_snapshot();
    }

    fn toggle_active_engine_mode(&mut self, ctx: &egui::Context) {
        let idx = self.active_tab;
        if idx >= self.tabs.len() {
            return;
        }
        let url = self.tabs[idx].url.clone();
        if url.starts_with("samarium://") {
            self.show_toast("Open a website first to switch engine mode");
            return;
        }
        let new_wv2 = !self.tabs[idx].use_webview2;
        self.tabs[idx].use_webview2 = new_wv2;
        let tid = self.tabs[idx].id;
        if new_wv2 {
            self.tabs[idx].reader_mode = false;
            self.tabs[idx].title = domain_from_url(&url);
            self.webview_host.navigate(tid, &url);
            self.show_toast("Switched tab to ⚡ WebView2 Mode");
        } else {
            self.webview_host.close_tab(tid);
            self.start_fetch(idx, url, ctx);
            self.show_toast("Switched tab to 🦀 Custom Rust Engine");
        }
    }

    fn go_back(&mut self, ctx: &egui::Context) {
        if let Some(tab) = self.tabs.get(self.active_tab) {
            if tab.use_webview2 {
                self.webview_host.go_back(tab.id);
                return;
            }
        }
        if let Some(tab) = self.tabs.get_mut(self.active_tab) {
            if tab.can_go_back() {
                tab.history_index -= 1;
                let url = tab.history[tab.history_index].clone();
                self.navigate_tab(self.active_tab, url, false, ctx);
            }
        }
    }

    fn go_forward(&mut self, ctx: &egui::Context) {
        if let Some(tab) = self.tabs.get(self.active_tab) {
            if tab.use_webview2 {
                self.webview_host.go_forward(tab.id);
                return;
            }
        }
        if let Some(tab) = self.tabs.get_mut(self.active_tab) {
            if tab.can_go_forward() {
                tab.history_index += 1;
                let url = tab.history[tab.history_index].clone();
                self.navigate_tab(self.active_tab, url, false, ctx);
            }
        }
    }

    fn reload_active(&mut self, ctx: &egui::Context) {
        if let Some(tab) = self.tabs.get(self.active_tab) {
            if tab.use_webview2 {
                self.webview_host.reload(tab.id);
                return;
            }
            let url = tab.url.clone();
            if !url.starts_with("samarium://") {
                self.start_fetch(self.active_tab, url, ctx);
            }
        }
    }

    fn eval_js_in_active_tab(&mut self, code: &str, ctx: &egui::Context) {
        if self.tabs[self.active_tab].use_webview2 {
            let tid = self.tabs[self.active_tab].id;
            self.webview_host.eval_js(tid, code);
            self.tabs[self.active_tab].console_logs.push(JsConsoleEntry {
                level: ConsoleLevel::Log,
                message: format!("[WebView2 eval] {code}"),
            });
            return;
        }
        let tab = &mut self.tabs[self.active_tab];
        let url = tab.url.clone();
        let title = tab.title.clone();
        let body_text = tab.extracted_text();
        let out = JsRuntime::eval_with_page(&url, &title, &body_text, code);

        tab.console_logs.extend(out.console);
        if out.error.is_none() {
            tab.console_logs.push(JsConsoleEntry {
                level: ConsoleLevel::Result,
                message: out.value,
            });
        }
        if let Some(new_t) = out.new_title {
            tab.title = new_t;
        }
        if !out.injected_css.is_empty() {
            if let PageState::Ready {
                doc,
                styled,
                cached_layout,
                ..
            } = &mut tab.state
            {
                let mut sheets = Vec::new();
                for inline in doc.inline_stylesheets() {
                    sheets.push(parse_stylesheet(&inline));
                }
                for css in &out.injected_css {
                    sheets.push(parse_stylesheet(css));
                }
                *styled = compute_styles(doc, &sheets);
                *cached_layout = None;
            }
        }
        if let Some(nav) = out.navigate_to {
            self.navigate_active(&nav, ctx);
        }
    }

    fn start_download(&self, raw_url: String, ctx: &egui::Context) {
        let http = self.http.clone();
        let tx = self.tx.clone();
        let egui_ctx = ctx.clone();
        let configured_dl_dir = self.settings.download_dir.trim().to_string();

        std::thread::spawn(move || {
            let filename = url::Url::parse(&raw_url)
                .ok()
                .and_then(|u| u.path_segments()?.last().map(str::to_string))
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "download.bin".to_string());

            let dl_dir = if !configured_dl_dir.is_empty() {
                PathBuf::from(&configured_dl_dir)
            } else {
                directories::UserDirs::new()
                    .and_then(|u| u.download_dir().map(|p| p.to_path_buf()))
                    .unwrap_or_else(|| PathBuf::from("."))
            };
            let _ = std::fs::create_dir_all(&dl_dir);
            let save_path = dl_dir.join(&filename);

            match http.fetch_bytes(&raw_url) {
                Ok((bytes, _)) => {
                    let ok = std::fs::write(&save_path, &bytes).is_ok();
                    let _ = tx.send(WorkerEvent::DownloadFinished {
                        url: raw_url,
                        filename,
                        save_path: save_path.to_string_lossy().to_string(),
                        bytes: bytes.len(),
                        ok,
                    });
                }
                Err(_) => {
                    let _ = tx.send(WorkerEvent::DownloadFinished {
                        url: raw_url,
                        filename,
                        save_path: save_path.to_string_lossy().to_string(),
                        bytes: 0,
                        ok: false,
                    });
                }
            }
            egui_ctx.request_repaint();
        });
    }

    fn take_screenshot(&self, ctx: &egui::Context) {
        self.capture_window_png(true, None, ctx);
    }

    fn take_screenshot_for_mcp(
        &self,
        save_to_disk: bool,
        reply: SyncSender<McpToolReply>,
        ctx: &egui::Context,
    ) {
        self.capture_window_png(save_to_disk, Some(reply), ctx);
    }

    fn capture_window_png(
        &self,
        save_to_disk: bool,
        mcp_reply: Option<SyncSender<McpToolReply>>,
        ctx: &egui::Context,
    ) {
        let tx = self.tx.clone();
        let egui_ctx = ctx.clone();
        let pid = std::process::id();

        std::thread::spawn(move || {
            let pics = directories::UserDirs::new()
                .and_then(|u| u.picture_dir().map(|p| p.to_path_buf()))
                .unwrap_or_else(|| PathBuf::from("."))
                .join("Samarium");
            let _ = std::fs::create_dir_all(&pics);
            let ts = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let file = if save_to_disk {
                pics.join(format!("samarium_{ts}.png"))
            } else {
                std::env::temp_dir().join(format!("samarium_mcp_{pid}_{ts}.png"))
            };
            let file_str = file.to_string_lossy().to_string();

            let script = format!(
                r#"Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type @"
using System; using System.Runtime.InteropServices;
public class SamariumShot {{
    public delegate bool EnumWindowsProc(IntPtr hWnd, IntPtr lParam);
    [StructLayout(LayoutKind.Sequential)] public struct RECT {{ public int Left, Top, Right, Bottom; }}
    [DllImport("user32.dll")] public static extern bool EnumWindows(EnumWindowsProc f, IntPtr l);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint p);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr hdc, uint flags);
    public static IntPtr Find(uint pid) {{
        IntPtr best = IntPtr.Zero; int area = 0;
        EnumWindows((h, l) => {{
            uint p; GetWindowThreadProcessId(h, out p);
            if (p == pid && IsWindowVisible(h)) {{
                RECT r; if (GetWindowRect(h, out r)) {{
                    int a = (r.Right - r.Left) * (r.Bottom - r.Top);
                    if (a > area) {{ area = a; best = h; }}
                }}
            }}
            return true;
        }}, IntPtr.Zero);
        return best;
    }}
}}
"@
$h = [SamariumShot]::Find({pid})
if ($h -ne [IntPtr]::Zero) {{
    $r = New-Object SamariumShot+RECT
    [SamariumShot]::GetWindowRect($h, [ref]$r) | Out-Null
    $bmp = New-Object System.Drawing.Bitmap ([Math]::Max(1,$r.Right-$r.Left)), ([Math]::Max(1,$r.Bottom-$r.Top))
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $hdc = $g.GetHdc()
    [SamariumShot]::PrintWindow($h, $hdc, 2) | Out-Null
    $g.ReleaseHdc($hdc); $g.Dispose()
    $bmp.Save('{file_str}', [System.Drawing.Imaging.ImageFormat]::Png); $bmp.Dispose()
}}"#
            );

            let res = std::process::Command::new("powershell")
                .args(["-NoProfile", "-Command", &script])
                .output();

            let ok = res.map(|o| o.status.success()).unwrap_or(false) && file.exists();
            if let Some(reply_tx) = mcp_reply {
                if ok {
                    match std::fs::read(&file) {
                        Ok(bytes) => {
                            let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
                            let caption = if save_to_disk {
                                format!(
                                    "Captured screenshot ({} KB), saved to Pictures\\Samarium\\samarium_{ts}.png",
                                    bytes.len() / 1024
                                )
                            } else {
                                let _ = std::fs::remove_file(&file);
                                format!("Captured screenshot ({} KB)", bytes.len() / 1024)
                            };
                            let _ = reply_tx.send(McpToolReply::ImagePng {
                                base64_png: b64,
                                caption,
                            });
                        }
                        Err(e) => {
                            let _ = reply_tx.send(McpToolReply::Error(format!(
                                "Failed reading captured PNG: {e}"
                            )));
                        }
                    }
                } else {
                    let _ = reply_tx.send(McpToolReply::Error(
                        "Screenshot capture failed (window may be minimized)".to_string(),
                    ));
                }
            } else {
                let msg = if ok {
                    format!("Screenshot saved to Pictures\\Samarium\\samarium_{ts}.png")
                } else {
                    "Screenshot failed".to_string()
                };
                let _ = tx.send(WorkerEvent::Toast(msg));
            }
            egui_ctx.request_repaint();
        });
    }

    fn take_screenshot_to_clipboard(&self, ctx: &egui::Context) {
        let tx = self.tx.clone();
        let egui_ctx = ctx.clone();
        let pid = std::process::id();

        std::thread::spawn(move || {
            let script = format!(
                r#"Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type @"
using System; using System.Runtime.InteropServices;
public class SamariumClipShot {{
    public delegate bool EnumWindowsProc(IntPtr hWnd, IntPtr lParam);
    [StructLayout(LayoutKind.Sequential)] public struct RECT {{ public int Left, Top, Right, Bottom; }}
    [DllImport("user32.dll")] public static extern bool EnumWindows(EnumWindowsProc f, IntPtr l);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint p);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr hdc, uint flags);
    public static IntPtr Find(uint pid) {{
        IntPtr best = IntPtr.Zero; int area = 0;
        EnumWindows((h, l) => {{
            uint p; GetWindowThreadProcessId(h, out p);
            if (p == pid && IsWindowVisible(h)) {{
                RECT r; if (GetWindowRect(h, out r)) {{
                    int a = (r.Right - r.Left) * (r.Bottom - r.Top);
                    if (a > area) {{ area = a; best = h; }}
                }}
            }}
            return true;
        }}, IntPtr.Zero);
        return best;
    }}
}}
"@
$h = [SamariumClipShot]::Find({pid})
if ($h -ne [IntPtr]::Zero) {{
    $r = New-Object SamariumClipShot+RECT
    [SamariumClipShot]::GetWindowRect($h, [ref]$r) | Out-Null
    $bmp = New-Object System.Drawing.Bitmap ([Math]::Max(1,$r.Right-$r.Left)), ([Math]::Max(1,$r.Bottom-$r.Top))
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $hdc = $g.GetHdc()
    [SamariumClipShot]::PrintWindow($h, $hdc, 2) | Out-Null
    $g.ReleaseHdc($hdc); $g.Dispose()
    [System.Windows.Forms.Clipboard]::SetImage($bmp); $bmp.Dispose()
}}"#
            );
            let ok = std::process::Command::new("powershell")
                .args(["-NoProfile", "-STA", "-Command", &script])
                .output()
                .map(|o| o.status.success())
                .unwrap_or(false);
            let _ = tx.send(WorkerEvent::Toast(if ok {
                "Screenshot copied to clipboard".to_string()
            } else {
                "Clipboard screenshot failed".to_string()
            }));
            egui_ctx.request_repaint();
        });
    }

    fn start_fetch(&mut self, tab_idx: usize, url: String, ctx: &egui::Context) {
        let domain = domain_from_url(&url);
        let site_perm = self
            .storage
            .as_ref()
            .map(|s| s.get_site_permissions(&domain))
            .unwrap_or_else(|| browser_storage::SitePermissions::default_for(&domain));

        let mut blocker = self.adblocker.clone();
        blocker.enabled = self.settings.adblock_enabled && site_perm.adblock_enabled;
        let allow_images = site_perm.allow_images;
        let allow_scripts = site_perm.allow_scripts;

        let matching_plugins = self.plugin_host.matching_plugins(&url);
        let user_scripts = self
            .storage
            .as_ref()
            .and_then(|s| s.list_user_scripts().ok())
            .unwrap_or_default()
            .into_iter()
            .filter(|s| s.enabled && matches_url_pattern(&s.match_pattern, &url))
            .collect::<Vec<_>>();

        let tab = &mut self.tabs[tab_idx];
        tab.request_id += 1;
        let tab_id = tab.id;
        let request_id = tab.request_id;
        tab.state = PageState::Loading(url.clone());
        tab.title = "Loading…".to_string();
        tab.blocked_count = 0;

        let http = if tab.is_private {
            HttpClient::with_full_config(
                doh_from_pref(self.settings.doh_provider),
                self.settings.block_third_party_cookies,
                self.settings.block_private_network,
                Some(self.settings.profile_proxy.as_str()),
            )
        } else {
            self.http.clone()
        };
        let tx = self.tx.clone();
        let egui_ctx = ctx.clone();

        std::thread::spawn(move || {
            let started = Instant::now();
            let mut network_logs = Vec::new();
            let mut console_logs = Vec::new();

            if blocker.should_block(&url) {
                let _ = tx.send(WorkerEvent::PageError {
                    tab_id,
                    request_id,
                    url,
                    error: "Blocked by Samarium Ad & Tracker Shield.".to_string(),
                });
                egui_ctx.request_repaint();
                return;
            }

            match http.fetch_text(&url) {
                Ok(fetched) => {
                    let final_url = fetched.final_url.clone();
                    network_logs.push(NetworkLogEntry {
                        url: final_url.clone(),
                        status: fetched.status.to_string(),
                        kind: "DOC".to_string(),
                        size_bytes: fetched.body.len(),
                        blocked: false,
                    });

                    let doc = if fetched.content_type.contains("text/plain")
                        || fetched.content_type.contains("application/json")
                    {
                        let escaped = fetched
                            .body
                            .replace('&', "&amp;")
                            .replace('<', "&lt;")
                            .replace('>', "&gt;");
                        parse_html(&format!("<html><body><pre>{escaped}</pre></body></html>"))
                    } else {
                        parse_html(&fetched.body)
                    };

                    let mut title = doc.title().unwrap_or_else(|| domain_from_url(&final_url));
                    let mut blocked = 0usize;

                    // Fetch up to 4 external stylesheets concurrently with 90s in-memory cache
                    let mut css_urls = Vec::new();
                    for href in doc.external_stylesheet_hrefs().into_iter().take(4) {
                        if let Some(css_url) = resolve_url(&final_url, &href) {
                            if blocker.should_block(&css_url) {
                                blocked += 1;
                                network_logs.push(NetworkLogEntry {
                                    url: css_url,
                                    status: "BLOCKED".into(),
                                    kind: "CSS".into(),
                                    size_bytes: 0,
                                    blocked: true,
                                });
                            } else {
                                css_urls.push(css_url);
                            }
                        }
                    }

                    let fetched_css: Vec<(String, u16, String)> = std::thread::scope(|s| {
                        let handles: Vec<_> = css_urls
                            .iter()
                            .map(|u| {
                                let client = &http;
                                s.spawn(move || {
                                    client
                                        .fetch_text_cached(u)
                                        .ok()
                                        .map(|d| (u.clone(), d.status, d.body))
                                })
                            })
                            .collect();
                        handles
                            .into_iter()
                            .filter_map(|h| h.join().ok().flatten())
                            .collect()
                    });

                    let mut stylesheets = Vec::new();
                    for (css_url, status, body) in fetched_css {
                        network_logs.push(NetworkLogEntry {
                            url: css_url,
                            status: status.to_string(),
                            kind: "CSS".into(),
                            size_bytes: body.len(),
                            blocked: false,
                        });
                        stylesheets.push(parse_stylesheet(&body));
                    }
                    for inline in doc.inline_stylesheets() {
                        stylesheets.push(parse_stylesheet(&inline));
                    }

                    // Apply matching plugin CSS + JS and custom User Scripts
                    let body_text = doc.text_content(doc.body());
                    for plugin in &matching_plugins {
                        if !plugin.inject_css.trim().is_empty() {
                            stylesheets.push(parse_stylesheet(&plugin.inject_css));
                        }
                        if allow_scripts && !plugin.inject_js.trim().is_empty() {
                            let res = JsRuntime::eval_with_page(&final_url, &title, &body_text, &plugin.inject_js);
                            console_logs.extend(res.console);
                            if let Some(t) = res.new_title {
                                title = t;
                            }
                            for css in res.injected_css {
                                stylesheets.push(parse_stylesheet(&css));
                            }
                        }
                    }
                    if allow_scripts {
                        for script in &user_scripts {
                            let res = JsRuntime::eval_with_page(&final_url, &title, &body_text, &script.code);
                            console_logs.extend(res.console);
                            if let Some(t) = res.new_title {
                                title = t;
                            }
                            for css in res.injected_css {
                                stylesheets.push(parse_stylesheet(&css));
                            }
                        }
                    }

                    let styled = compute_styles(&doc, &stylesheets);
                    let img_srcs: Vec<String> = doc.image_urls().into_iter().take(12).collect();

                    let mut allowed_imgs = Vec::new();
                    for raw_src in img_srcs {
                        if let Some(abs_src) = resolve_url(&final_url, &raw_src) {
                            if blocker.should_block(&abs_src) {
                                blocked += 1;
                                network_logs.push(NetworkLogEntry {
                                    url: abs_src,
                                    status: "BLOCKED".into(),
                                    kind: "IMG".into(),
                                    size_bytes: 0,
                                    blocked: true,
                                });
                            } else if allow_images {
                                allowed_imgs.push((raw_src, abs_src));
                            }
                        }
                    }

                    let load_ms = started.elapsed().as_millis() as u64;
                    let _ = tx.send(WorkerEvent::PageLoaded {
                        tab_id,
                        request_id,
                        final_url: final_url.clone(),
                        title,
                        doc,
                        styled,
                        blocked,
                        load_ms,
                        console: console_logs,
                        network: network_logs,
                    });
                    egui_ctx.request_repaint();

                    // Fetch images concurrently in batches of 4 for fast visual pop-in
                    for chunk in allowed_imgs.chunks(4) {
                        std::thread::scope(|s| {
                            for (raw_src, abs_src) in chunk {
                                let client = &http;
                                let tx_ref = &tx;
                                let ctx_ref = &egui_ctx;
                                s.spawn(move || {
                                    if let Ok((bytes, _)) = client.fetch_bytes(abs_src) {
                                        if let Some(color_img) = decode_image_to_color_image(&bytes) {
                                            let _ = tx_ref.send(WorkerEvent::ImageLoaded {
                                                tab_id,
                                                request_id,
                                                src: raw_src.clone(),
                                                image: color_img,
                                            });
                                            ctx_ref.request_repaint();
                                        }
                                    }
                                });
                            }
                        });
                    }
                }
                Err(err) => {
                    let _ = tx.send(WorkerEvent::PageError {
                        tab_id,
                        request_id,
                        url,
                        error: err.to_string(),
                    });
                    egui_ctx.request_repaint();
                }
            }
        });
    }

    fn poll_worker_and_mcp(&mut self, ctx: &egui::Context) {
        let mut snapshot_dirty = false;

        while let Ok(event) = self.rx.try_recv() {
            match event {
                WorkerEvent::PageLoaded {
                    tab_id,
                    request_id,
                    final_url,
                    title,
                    doc,
                    styled,
                    blocked,
                    load_ms,
                    console,
                    network,
                } => {
                    if let Some(pos) = self.tabs.iter().position(|t| t.id == tab_id) {
                        let tab = &mut self.tabs[pos];
                        if tab.request_id != request_id {
                            continue;
                        }
                        let is_private = tab.is_private;
                        tab.url = final_url.clone();
                        tab.title = title.clone();
                        tab.blocked_count = blocked;
                        tab.last_load_ms = Some(load_ms);
                        tab.console_logs = console;
                        tab.network_logs = network;
                        self.total_blocked += blocked;
                        tab.state = PageState::Ready {
                            doc,
                            styled,
                            cached_layout: None,
                            textures: HashMap::new(),
                            form_values: HashMap::new(),
                        };
                        if !is_private {
                            if let Some(store) = &self.storage {
                                let _ = store.record_visit(&final_url, &title);
                            }
                        }
                        if pos == self.active_tab {
                            self.sync_address_bar();
                        }
                        self.persist_session();
                        snapshot_dirty = true;
                    }
                }
                WorkerEvent::PageError {
                    tab_id,
                    request_id,
                    url,
                    error,
                } => {
                    if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
                        if tab.request_id != request_id {
                            continue;
                        }
                        tab.title = "Load Error".to_string();
                        tab.state = PageState::Error {
                            url,
                            message: error,
                        };
                        snapshot_dirty = true;
                    }
                }
                WorkerEvent::ImageLoaded {
                    tab_id,
                    request_id,
                    src,
                    image,
                } => {
                    if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
                        if tab.request_id != request_id {
                            continue;
                        }
                        if let PageState::Ready { textures, .. } = &mut tab.state {
                            let handle = ctx.load_texture(
                                format!("img-{tab_id}-{src}"),
                                image,
                                TextureOptions::LINEAR,
                            );
                            textures.insert(src, handle);
                        }
                    }
                }
                WorkerEvent::GeminiReply(res) => {
                    self.right_panel.ai_loading = false;
                    match res {
                        Ok(reply) => self.right_panel.ai_messages.push(AiMessage {
                            role: "Gemini".into(),
                            text: reply,
                        }),
                        Err(err) => self.right_panel.ai_messages.push(AiMessage {
                            role: "Error".into(),
                            text: err,
                        }),
                    }
                }
                WorkerEvent::DownloadFinished {
                    url,
                    filename,
                    save_path,
                    bytes,
                    ok,
                } => {
                    let status = if ok { "Completed" } else { "Failed" };
                    if let Some(store) = &self.storage {
                        let _ = store.record_download(&url, &filename, &save_path, bytes as i64, status);
                    }
                    self.show_toast(if ok {
                        format!("Downloaded {filename} ({bytes} bytes)")
                    } else {
                        format!("Download failed: {filename}")
                    });
                }
                WorkerEvent::Suggestions { request_id, items } => {
                    if request_id == self.suggest_request_id {
                        self.suggestions = items;
                        self.rebuild_omnibox_state();
                    }
                }
                WorkerEvent::FaviconLoaded { domain, image } => {
                    let handle = ctx.load_texture(
                        format!("fav-{domain}"),
                        image,
                        TextureOptions::LINEAR,
                    );
                    self.favicons.insert(domain, handle);
                }
                WorkerEvent::UpdateAvailable(info) => {
                    self.available_update = Some(info);
                }
                WorkerEvent::FilterListsLoaded {
                    lists,
                    fetched_count,
                } => {
                    let count = self.adblocker.set_subscription_lists(&lists);
                    self.show_toast(format!(
                        "Refreshed {fetched_count} filter list(s) ({count} network rules loaded)"
                    ));
                }
                WorkerEvent::Toast(msg) => self.show_toast(msg),
            }
        }

        // Drain WebView2 IPC telemetry (live ad-blocked count, audio playback state, find count)
        while let Ok(ev) = self.ipc_rx.try_recv() {
            match ev {
                WebViewIpcEvent::AdBlocked { tab_id, delta } => {
                    self.total_blocked += delta;
                    if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
                        tab.blocked_count += delta;
                    }
                }
                WebViewIpcEvent::AudioState { tab_id, playing } => {
                    if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
                        tab.audio_playing = playing;
                    }
                }
                WebViewIpcEvent::FindCount { count } => {
                    self.find_count = count;
                }
                WebViewIpcEvent::OpenNewTab { tab_id, url } => {
                    let is_private = self
                        .tabs
                        .iter()
                        .find(|t| t.id == tab_id)
                        .map(|t| t.is_private)
                        .unwrap_or(false);
                    self.open_new_tab(url, is_private, ctx);
                }
                WebViewIpcEvent::RpcResult { req_id, ok, value } => {
                    if let Some(reply_tx) = self.pending_rpc.remove(&req_id) {
                        let msg = if ok {
                            McpToolReply::Text(value)
                        } else {
                            McpToolReply::Error(value)
                        };
                        let _ = reply_tx.send(msg);
                    }
                }
                WebViewIpcEvent::PageSummary {
                    tab_id,
                    title,
                    url,
                    markdown,
                } => {
                    if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
                        if !title.trim().is_empty() {
                            tab.title = title;
                        }
                        if (url.starts_with("http://") || url.starts_with("https://"))
                            && tab.url != url
                        {
                            tab.url = url;
                        }
                        tab.cached_markdown = markdown;
                        snapshot_dirty = true;
                    }
                }
            }
        }

        // Handle incoming Antigravity / Universal MCP remote commands
        let mut remote_cmds = Vec::new();
        while let Ok(cmd) = self.mcp_rx.try_recv() {
            remote_cmds.push(cmd);
        }
        for cmd in remote_cmds {
            match cmd {
                RemoteCommand::OpenTab { url, engine } => {
                    let resolved = resolve_input(&url, self.search_engine());
                    self.open_new_tab_with_engine(resolved, false, engine.as_deref(), ctx);
                }
                RemoteCommand::Navigate { url, engine } => {
                    if let Some(eng) = engine.as_deref() {
                        if let Some(tab) = self.tabs.get_mut(self.active_tab) {
                            match eng {
                                "rust" => {
                                    let tid = tab.id;
                                    tab.use_webview2 = false;
                                    self.webview_host.close_tab(tid);
                                }
                                "webview2" => {
                                    tab.use_webview2 = true;
                                }
                                _ => {}
                            }
                        }
                    }
                    self.navigate_active(&url, ctx);
                }
                RemoteCommand::CloseTab(maybe_id) => {
                    let idx = maybe_id
                        .and_then(|id| self.tabs.iter().position(|t| t.id == id))
                        .unwrap_or(self.active_tab);
                    self.close_tab(idx);
                }
                RemoteCommand::SwitchTab(id) => {
                    if let Some(pos) = self.tabs.iter().position(|t| t.id == id) {
                        self.select_tab(pos, ctx);
                    }
                }
                RemoteCommand::TakeScreenshot {
                    save_to_disk,
                    reply,
                } => {
                    self.take_screenshot_for_mcp(save_to_disk, reply, ctx);
                }
                RemoteCommand::EvalJs {
                    code,
                    timeout_ms,
                    reply,
                } => {
                    if self.tabs[self.active_tab].use_webview2 {
                        let tid = self.tabs[self.active_tab].id;
                        let req_id = self.next_rpc_id;
                        self.next_rpc_id += 1;
                        let payload = serde_json::json!({ "code": code, "timeout_ms": timeout_ms });
                        if self.webview_host.dispatch_rpc(tid, req_id, "eval_js", &payload) {
                            self.pending_rpc.insert(req_id, reply);
                        } else {
                            let _ = reply.send(McpToolReply::Error(
                                "Active WebView2 tab is not initialized yet".to_string(),
                            ));
                        }
                    } else {
                        let tab = &mut self.tabs[self.active_tab];
                        let url = tab.url.clone();
                        let title = tab.title.clone();
                        let body_text = tab.extracted_text();
                        let out = JsRuntime::eval_with_page(&url, &title, &body_text, &code);
                        tab.console_logs.extend(out.console);
                        if let Some(err) = out.error {
                            let _ = reply.send(McpToolReply::Error(err));
                        } else {
                            let _ = reply.send(McpToolReply::Text(out.value));
                        }
                    }
                }
                RemoteCommand::Snapshot { max_chars, reply } => {
                    if self.tabs[self.active_tab].use_webview2 {
                        let tid = self.tabs[self.active_tab].id;
                        let req_id = self.next_rpc_id;
                        self.next_rpc_id += 1;
                        let payload = serde_json::json!({ "max_chars": max_chars });
                        if self.webview_host.dispatch_rpc(tid, req_id, "snapshot", &payload) {
                            self.pending_rpc.insert(req_id, reply);
                        } else {
                            let tab = &self.tabs[self.active_tab];
                            let _ = reply.send(McpToolReply::Text(format!(
                                "Title: {}\nURL: {}\n\n{}",
                                tab.title,
                                tab.url,
                                tab.extracted_markdown().chars().take(max_chars).collect::<String>()
                            )));
                        }
                    } else {
                        let tab = &self.tabs[self.active_tab];
                        let snap = match &tab.state {
                            PageState::Ready { doc, .. } => format!(
                                "Title: {}\nURL: {}\n\n{}",
                                tab.title,
                                tab.url,
                                doc.interactive_snapshot(max_chars)
                            ),
                            _ => format!("Title: {}\nURL: {}\n", tab.title, tab.url),
                        };
                        let _ = reply.send(McpToolReply::Text(snap));
                    }
                }
                RemoteCommand::GetMarkdown { max_chars, reply } => {
                    if self.tabs[self.active_tab].use_webview2 {
                        let tid = self.tabs[self.active_tab].id;
                        let req_id = self.next_rpc_id;
                        self.next_rpc_id += 1;
                        let payload = serde_json::json!({ "max_chars": max_chars });
                        if self.webview_host.dispatch_rpc(tid, req_id, "markdown", &payload) {
                            self.pending_rpc.insert(req_id, reply);
                        } else {
                            let md: String = self.tabs[self.active_tab]
                                .extracted_markdown()
                                .chars()
                                .take(max_chars)
                                .collect();
                            let _ = reply.send(McpToolReply::Text(md));
                        }
                    } else {
                        let md: String = self.tabs[self.active_tab]
                            .extracted_markdown()
                            .chars()
                            .take(max_chars)
                            .collect();
                        let _ = reply.send(McpToolReply::Text(md));
                    }
                }
                RemoteCommand::ClickTarget { target, reply } => {
                    if self.tabs[self.active_tab].use_webview2 {
                        let tid = self.tabs[self.active_tab].id;
                        let req_id = self.next_rpc_id;
                        self.next_rpc_id += 1;
                        let payload = serde_json::json!({ "target": target });
                        if self.webview_host.dispatch_rpc(tid, req_id, "click", &payload) {
                            self.pending_rpc.insert(req_id, reply);
                        } else {
                            let _ = reply.send(McpToolReply::Error("WebView2 view not ready".into()));
                        }
                    } else {
                        let _ = reply.send(McpToolReply::Error(
                            "Element click requires WebView2 mode (or use samarium_navigate with link URL)".into(),
                        ));
                    }
                }
                RemoteCommand::TypeTarget {
                    target,
                    text,
                    submit,
                    clear_first,
                    reply,
                } => {
                    if self.tabs[self.active_tab].use_webview2 {
                        let tid = self.tabs[self.active_tab].id;
                        let req_id = self.next_rpc_id;
                        self.next_rpc_id += 1;
                        let payload = serde_json::json!({
                            "target": target,
                            "text": text,
                            "submit": submit,
                            "clear_first": clear_first,
                        });
                        if self.webview_host.dispatch_rpc(tid, req_id, "type", &payload) {
                            self.pending_rpc.insert(req_id, reply);
                        } else {
                            let _ = reply.send(McpToolReply::Error("WebView2 view not ready".into()));
                        }
                    } else {
                        let _ = reply.send(McpToolReply::Error(
                            "Element typing requires WebView2 mode".into(),
                        ));
                    }
                }
                RemoteCommand::FillForm {
                    fields,
                    submit,
                    reply,
                } => {
                    if self.tabs[self.active_tab].use_webview2 {
                        let tid = self.tabs[self.active_tab].id;
                        let req_id = self.next_rpc_id;
                        self.next_rpc_id += 1;
                        let payload = serde_json::json!({ "fields": fields, "submit": submit });
                        if self.webview_host.dispatch_rpc(tid, req_id, "fill_form", &payload) {
                            self.pending_rpc.insert(req_id, reply);
                        } else {
                            let _ = reply.send(McpToolReply::Error("WebView2 view not ready".into()));
                        }
                    } else {
                        let _ = reply.send(McpToolReply::Error(
                            "Form fill requires WebView2 mode".into(),
                        ));
                    }
                }
                RemoteCommand::PressKey { key, target, reply } => {
                    if self.tabs[self.active_tab].use_webview2 {
                        let tid = self.tabs[self.active_tab].id;
                        let req_id = self.next_rpc_id;
                        self.next_rpc_id += 1;
                        let payload = serde_json::json!({ "key": key, "target": target });
                        if self.webview_host.dispatch_rpc(tid, req_id, "press_key", &payload) {
                            self.pending_rpc.insert(req_id, reply);
                        } else {
                            let _ = reply.send(McpToolReply::Error("WebView2 view not ready".into()));
                        }
                    } else {
                        let _ = reply.send(McpToolReply::Error(
                            "Key press requires WebView2 mode".into(),
                        ));
                    }
                }
                RemoteCommand::SelectOption {
                    target,
                    value,
                    reply,
                } => {
                    if self.tabs[self.active_tab].use_webview2 {
                        let tid = self.tabs[self.active_tab].id;
                        let req_id = self.next_rpc_id;
                        self.next_rpc_id += 1;
                        let payload = serde_json::json!({ "target": target, "value": value });
                        if self.webview_host.dispatch_rpc(tid, req_id, "select_option", &payload) {
                            self.pending_rpc.insert(req_id, reply);
                        } else {
                            let _ = reply.send(McpToolReply::Error("WebView2 view not ready".into()));
                        }
                    } else {
                        let _ = reply.send(McpToolReply::Error(
                            "Select option requires WebView2 mode".into(),
                        ));
                    }
                }
                RemoteCommand::WaitFor {
                    selector,
                    text,
                    timeout_ms,
                    reply,
                } => {
                    if self.tabs[self.active_tab].use_webview2 {
                        let tid = self.tabs[self.active_tab].id;
                        let req_id = self.next_rpc_id;
                        self.next_rpc_id += 1;
                        let payload = serde_json::json!({
                            "selector": selector,
                            "text": text,
                            "timeout_ms": timeout_ms,
                        });
                        if self.webview_host.dispatch_rpc(tid, req_id, "wait_for", &payload) {
                            self.pending_rpc.insert(req_id, reply);
                        } else {
                            let _ = reply.send(McpToolReply::Error("WebView2 view not ready".into()));
                        }
                    } else {
                        let body = self.tabs[self.active_tab].extracted_text();
                        let matched = text.as_deref().is_none_or(|t| body.contains(t));
                        if matched {
                            let _ = reply.send(McpToolReply::Text("Condition matched".into()));
                        } else {
                            let _ = reply.send(McpToolReply::Error("Text not found on Rust-engine page".into()));
                        }
                    }
                }
                RemoteCommand::ScrollPage(dy) => {
                    if self.tabs[self.active_tab].use_webview2 {
                        let tid = self.tabs[self.active_tab].id;
                        self.webview_host.scroll_page(tid, dy);
                    } else {
                        let tab = &mut self.tabs[self.active_tab];
                        tab.scroll_offset_y = (tab.scroll_offset_y + dy as f32).max(0.0);
                    }
                }
                RemoteCommand::GetConsoleMessages { reply } => {
                    if self.tabs[self.active_tab].use_webview2 {
                        let tid = self.tabs[self.active_tab].id;
                        let req_id = self.next_rpc_id;
                        self.next_rpc_id += 1;
                        if self
                            .webview_host
                            .dispatch_rpc(tid, req_id, "console", &serde_json::json!({}))
                        {
                            self.pending_rpc.insert(req_id, reply);
                        } else {
                            let _ = reply.send(McpToolReply::Text("[]".into()));
                        }
                    } else {
                        let json = serde_json::to_string_pretty(&self.tabs[self.active_tab].console_logs)
                            .unwrap_or_else(|_| "[]".to_string());
                        let _ = reply.send(McpToolReply::Text(json));
                    }
                }
                RemoteCommand::GetNetworkRequests { reply } => {
                    if self.tabs[self.active_tab].use_webview2 {
                        let tid = self.tabs[self.active_tab].id;
                        let req_id = self.next_rpc_id;
                        self.next_rpc_id += 1;
                        if self
                            .webview_host
                            .dispatch_rpc(tid, req_id, "network", &serde_json::json!({}))
                        {
                            self.pending_rpc.insert(req_id, reply);
                        } else {
                            let _ = reply.send(McpToolReply::Text("[]".into()));
                        }
                    } else {
                        let rows: Vec<serde_json::Value> = self.tabs[self.active_tab]
                            .network_logs
                            .iter()
                            .map(|n| {
                                serde_json::json!({
                                    "url": n.url,
                                    "kind": n.kind,
                                    "status": n.status,
                                    "size_bytes": n.size_bytes,
                                    "blocked": n.blocked,
                                })
                            })
                            .collect();
                        let json = serde_json::to_string_pretty(&rows)
                            .unwrap_or_else(|_| "[]".to_string());
                        let _ = reply.send(McpToolReply::Text(json));
                    }
                }
            }
            snapshot_dirty = true;
        }

        if snapshot_dirty {
            self.update_mcp_snapshot();
        }
    }

    fn update_mcp_snapshot(&self) {
        if let Ok(mut snap) = self.mcp_snapshot.lock() {
            snap.tabs = self
                .tabs
                .iter()
                .enumerate()
                .map(|(i, t)| TabSummary {
                    id: t.id,
                    title: t.title.clone(),
                    url: t.url.clone(),
                    active: i == self.active_tab,
                    workspace: t.workspace_id.clone(),
                    pinned: t.pinned,
                })
                .collect();
            if let Some(active) = self.tabs.get(self.active_tab) {
                snap.active_url = active.url.clone();
                snap.active_title = active.title.clone();
                snap.active_text = active.extracted_markdown().chars().take(16_000).collect();
                snap.active_links = active.extracted_links();
            }
        }
    }

    fn persist_session(&self) {
        if let Some(store) = &self.storage {
            let saved_tabs: Vec<SavedTab> = self
                .tabs
                .iter()
                .filter(|t| !t.is_private)
                .map(|t| SavedTab {
                    url: t.url.clone(),
                    title: t.title.clone(),
                    pinned: t.pinned,
                    workspace_id: t.workspace_id.clone(),
                    group: t.group.clone(),
                })
                .collect();
            let session = SavedSession {
                tabs: saved_tabs,
                active_index: self.active_tab,
                workspaces: self.workspaces.clone(),
                active_workspace_id: self.active_workspace_id.clone(),
            };
            let _ = store.save_session(&session);
        }
    }

    fn persist_settings(&mut self, ctx: &egui::Context) {
        self.settings.dark_mode = self.settings.theme.is_dark();
        self.adblocker.enabled = self.settings.adblock_enabled;
        self.adblocker.set_allowlist(&self.settings.adblock_allowlist);
        self.adblocker.set_custom_rules(&self.settings.adblock_custom_rules);
        self.webview_host.sync_privacy_settings(
            self.settings.adblock_enabled,
            self.settings.auto_reject_cookies,
            &self.settings.adblock_allowlist,
            &self.settings.adblock_custom_rules,
        );
        self.http = HttpClient::with_full_config(
            doh_from_pref(self.settings.doh_provider),
            self.settings.block_third_party_cookies,
            self.settings.block_private_network,
            Some(self.settings.profile_proxy.as_str()),
        );
        if let Ok(mut tok) = self.mcp_auth_token.lock() {
            let trimmed = self.settings.mcp_auth_token.trim();
            *tok = if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            };
        }
        apply_theme(ctx, self.settings.theme);
        if let Some(store) = &self.storage {
            let _ = store.save_settings(&self.settings);
        }
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        let typing = ctx.wants_keyboard_input();

        let mut new_tab = false;
        let mut new_private = false;
        let mut close_tab = false;
        let mut focus_addr = false;
        let mut reload = false;
        let mut back = false;
        let mut forward = false;
        let mut open_hist = false;
        let mut open_bm = false;
        let mut open_dl = false;
        let mut toggle_addr = false;
        let mut toggle_palette = false;
        let mut toggle_split = false;
        let mut toggle_devtools = false;
        let mut toggle_reader = false;
        let mut screenshot = false;
        let mut reopen_closed = false;
        let mut toggle_find = false;
        let mut open_tasks = false;
        let mut zoom_delta: i32 = 0;
        let mut zoom_reset = false;
        let mut snap_dir: Option<SnapDirection> = None;
        let mut vim_scroll: f32 = 0.0;
        let win_down = is_win_key_down();

        ctx.input(|i| {
            if win_down {
                if i.key_pressed(Key::ArrowLeft) {
                    snap_dir = Some(SnapDirection::Left);
                } else if i.key_pressed(Key::ArrowRight) {
                    snap_dir = Some(SnapDirection::Right);
                } else if i.key_pressed(Key::ArrowUp) {
                    snap_dir = Some(SnapDirection::Up);
                } else if i.key_pressed(Key::ArrowDown) {
                    snap_dir = Some(SnapDirection::Down);
                }
            }
            if i.modifiers.ctrl && i.key_pressed(Key::K) {
                toggle_palette = true;
            }
            if i.key_pressed(Key::Escape) && self.show_command_palette {
                toggle_palette = true;
            }
            if i.key_pressed(Key::F12) || (i.modifiers.ctrl && i.modifiers.shift && i.key_pressed(Key::I)) {
                toggle_devtools = true;
            }
            if i.modifiers.alt && i.key_pressed(Key::R) {
                toggle_reader = true;
            }
            if i.modifiers.ctrl && i.modifiers.shift && i.key_pressed(Key::S) {
                screenshot = true;
            }
            if i.modifiers.ctrl && i.key_pressed(Key::J) {
                open_dl = true;
            }
            if i.modifiers.ctrl && i.modifiers.shift && i.key_pressed(Key::N) {
                new_private = true;
            }
            if i.modifiers.ctrl && i.key_pressed(Key::Backslash) {
                toggle_split = true;
            }
            if i.modifiers.ctrl && i.modifiers.shift && i.key_pressed(Key::T) {
                reopen_closed = true;
            } else if i.modifiers.ctrl && i.key_pressed(Key::T) {
                new_tab = true;
            }
            if i.modifiers.ctrl && i.key_pressed(Key::F) {
                toggle_find = true;
            }
            if i.modifiers.shift && i.key_pressed(Key::Escape) {
                open_tasks = true;
            }
            if i.modifiers.ctrl && (i.key_pressed(Key::Plus) || i.key_pressed(Key::Equals)) {
                zoom_delta = 10;
            }
            if i.modifiers.ctrl && i.key_pressed(Key::Minus) {
                zoom_delta = -10;
            }
            if i.modifiers.ctrl && i.key_pressed(Key::Num0) {
                zoom_reset = true;
            }
            if i.modifiers.ctrl && i.key_pressed(Key::W) {
                close_tab = true;
            }
            if i.modifiers.ctrl && i.key_pressed(Key::L) {
                focus_addr = true;
            }
            if (i.modifiers.ctrl && i.key_pressed(Key::R)) || i.key_pressed(Key::F5) {
                reload = true;
            }
            if i.modifiers.alt && i.key_pressed(Key::ArrowLeft) {
                back = true;
            }
            if i.modifiers.alt && i.key_pressed(Key::ArrowRight) {
                forward = true;
            }
            if i.modifiers.ctrl && i.key_pressed(Key::H) {
                open_hist = true;
            }
            if i.modifiers.ctrl && i.modifiers.shift && i.key_pressed(Key::B) {
                toggle_addr = true;
            } else if i.modifiers.ctrl && i.key_pressed(Key::B) {
                open_bm = true;
            }

            if self.settings.vim_navigation
                && !typing
                && !self.show_command_palette
                && !i.modifiers.ctrl
                && !i.modifiers.alt
            {
                if i.key_pressed(Key::J) {
                    vim_scroll += 120.0;
                }
                if i.key_pressed(Key::K) {
                    vim_scroll -= 120.0;
                }
                if i.modifiers.shift && i.key_pressed(Key::H) {
                    back = true;
                }
                if i.modifiers.shift && i.key_pressed(Key::L) {
                    forward = true;
                }
                if i.key_pressed(Key::Slash) {
                    focus_addr = true;
                }
            }
        });

        if let Some(dir) = snap_dir {
            if let Some(hwnd) = self.main_hwnd {
                snap_window(hwnd, dir);
            }
        }
        if toggle_palette {
            self.show_command_palette = !self.show_command_palette;
            self.palette_query.clear();
            self.palette_selected = 0;
            if self.show_command_palette {
                if let Some(hwnd) = self.main_hwnd {
                    reclaim_keyboard_focus(hwnd);
                }
            }
        }
        if toggle_devtools {
            self.devtools.open = !self.devtools.open;
        }
        if toggle_reader {
            if let Some(tab) = self.tabs.get_mut(self.active_tab) {
                tab.reader_mode = !tab.reader_mode;
            }
        }
        if screenshot {
            self.show_screenshot_popover = !self.show_screenshot_popover;
        }
        if reopen_closed {
            self.reopen_closed_tab(ctx);
        }
        if toggle_find {
            self.show_find_bar = !self.show_find_bar;
            if self.show_find_bar {
                if let Some(hwnd) = self.main_hwnd {
                    reclaim_keyboard_focus(hwnd);
                }
            }
        }
        if open_tasks {
            self.open_new_tab("samarium://tasks".to_string(), false, ctx);
        }
        if zoom_reset {
            self.adjust_active_zoom(0, true, ctx);
        } else if zoom_delta != 0 {
            self.adjust_active_zoom(zoom_delta, false, ctx);
        }
        if open_dl {
            self.open_new_tab("samarium://downloads".to_string(), false, ctx);
        }
        if new_tab {
            self.open_new_tab("samarium://newtab".to_string(), false, ctx);
        }
        if new_private {
            self.open_new_tab("samarium://newtab".to_string(), true, ctx);
        }
        if toggle_split {
            self.toggle_split_screen(ctx);
        }
        if close_tab {
            self.close_tab(self.active_tab);
        }
        if toggle_addr {
            self.settings.show_address_bar = !self.settings.show_address_bar;
            self.persist_settings(ctx);
        }
        if focus_addr {
            self.settings.show_address_bar = true;
            self.focus_address_bar = true;
            if let Some(hwnd) = self.main_hwnd {
                reclaim_keyboard_focus(hwnd);
            }
        }
        if reload {
            self.reload_active(ctx);
        }
        if back {
            self.go_back(ctx);
        }
        if forward {
            self.go_forward(ctx);
        }
        if open_hist {
            self.open_new_tab("samarium://history".to_string(), false, ctx);
        }
        if open_bm {
            self.open_new_tab("samarium://bookmarks".to_string(), false, ctx);
        }
        if vim_scroll != 0.0 {
            if let Some(tab) = self.tabs.get_mut(self.active_tab) {
                tab.scroll_offset_y = (tab.scroll_offset_y + vim_scroll).max(0.0);
            }
        }
    }

    fn handle_frameless_resize(&self, ctx: &egui::Context) {
        let is_max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        if is_max {
            return;
        }
        let rect = ctx.screen_rect();
        let Some(pos) = ctx.input(|i| i.pointer.hover_pos()) else {
            return;
        };
        let edge = 5.0;
        let left = pos.x <= rect.min.x + edge;
        let right = pos.x >= rect.max.x - edge;
        let top = pos.y <= rect.min.y + edge;
        let bottom = pos.y >= rect.max.y - edge;

        let dir = match (left, right, top, bottom) {
            (true, _, true, _) => Some(ResizeDirection::NorthWest),
            (_, true, true, _) => Some(ResizeDirection::NorthEast),
            (true, _, _, true) => Some(ResizeDirection::SouthWest),
            (_, true, _, true) => Some(ResizeDirection::SouthEast),
            (true, _, _, _) => Some(ResizeDirection::West),
            (_, true, _, _) => Some(ResizeDirection::East),
            (_, _, true, _) => Some(ResizeDirection::North),
            (_, _, _, true) => Some(ResizeDirection::South),
            _ => None,
        };

        if let Some(d) = dir {
            let icon = match d {
                ResizeDirection::North | ResizeDirection::South => CursorIcon::ResizeVertical,
                ResizeDirection::East | ResizeDirection::West => CursorIcon::ResizeHorizontal,
                ResizeDirection::NorthWest | ResizeDirection::SouthEast => CursorIcon::ResizeNwSe,
                ResizeDirection::NorthEast | ResizeDirection::SouthWest => CursorIcon::ResizeNeSw,
            };
            ctx.set_cursor_icon(icon);
            if ctx.input(|i| i.pointer.primary_pressed()) {
                ctx.send_viewport_cmd(ViewportCommand::BeginResize(d));
            }
        }
    }

    /// Recompute unified omnibox items (history matches + live suggestions) and inline URL completion.
    fn rebuild_omnibox_state(&mut self) {
        let q = self.address_input.trim();
        let q_lower = q.to_ascii_lowercase();
        self.omnibox_items.clear();
        self.inline_autocomplete = None;

        if q.len() < 2 || q.starts_with("samarium://") {
            return;
        }

        // 1. Find best inline host/URL autocomplete from Bookmarks + History (e.g. "yo" -> "youtube.com")
        let mut hist_matches: Vec<(String, String)> = Vec::new();
        if let Some(store) = &self.storage {
            if let Ok(bms) = store.list_bookmarks() {
                for b in bms {
                    let host = domain_from_url(&b.url);
                    let clean_host = host.strip_prefix("www.").unwrap_or(&host).to_ascii_lowercase();
                    if clean_host.starts_with(&q_lower) && clean_host.len() > q_lower.len() && self.inline_autocomplete.is_none() {
                        let suffix = clean_host[q_lower.len()..].to_string();
                        self.inline_autocomplete = Some((suffix, b.url.clone()));
                    }
                    if clean_host.contains(&q_lower) || b.title.to_ascii_lowercase().contains(&q_lower) {
                        hist_matches.push((b.title, b.url));
                    }
                }
            }
            if let Ok(hist) = store.search_history(q, 12) {
                for h in hist {
                    let host = domain_from_url(&h.url);
                    let clean_host = host.strip_prefix("www.").unwrap_or(&host).to_ascii_lowercase();
                    if self.inline_autocomplete.is_none()
                        && !q.contains(char::is_whitespace)
                        && clean_host.starts_with(&q_lower)
                        && clean_host.len() > q_lower.len()
                    {
                        let suffix = clean_host[q_lower.len()..].to_string();
                        let root_url = format!("https://{host}");
                        self.inline_autocomplete = Some((suffix, root_url));
                    }
                    if !hist_matches.iter().any(|(_, u)| u == &h.url) {
                        hist_matches.push((h.title, h.url));
                    }
                }
            }
        }

        // Put top 3 history/bookmark matches first
        for (title, url) in hist_matches.into_iter().take(3) {
            self.omnibox_items.push(OmniboxItem {
                is_history: true,
                display: format!("{}  —  {}", truncate(&title, 34), truncate(&url, 44)),
                target: url,
            });
        }

        // Append live search suggestions (deduplicated)
        for s in &self.suggestions {
            if !self.omnibox_items.iter().any(|it| it.target.eq_ignore_ascii_case(s)) {
                self.omnibox_items.push(OmniboxItem {
                    is_history: false,
                    display: s.clone(),
                    target: s.clone(),
                });
            }
        }

        if let Some(sel) = self.selected_suggestion {
            if sel >= self.omnibox_items.len() {
                self.selected_suggestion = None;
            }
        }
    }

    fn ensure_favicons(&mut self, ctx: &egui::Context) {
        let mut to_fetch = Vec::new();
        for tab in &self.tabs {
            if tab.url.starts_with("samarium://") {
                continue;
            }
            let domain = domain_from_url(&tab.url);
            if !domain.is_empty()
                && !self.favicons.contains_key(&domain)
                && !self.favicon_requested.contains(&domain)
            {
                self.favicon_requested.insert(domain.clone());
                to_fetch.push(domain);
            }
        }
        for domain in to_fetch {
            let http = self.http.clone();
            let tx = self.tx.clone();
            let egui_ctx = ctx.clone();
            std::thread::spawn(move || {
                let g_url = format!("https://www.google.com/s2/favicons?domain={domain}&sz=64");
                let direct_url = format!("https://{domain}/favicon.ico");
                let img = http
                    .fetch_bytes(&g_url)
                    .ok()
                    .and_then(|(b, _)| decode_image_to_color_image(&b))
                    .or_else(|| {
                        http.fetch_bytes(&direct_url)
                            .ok()
                            .and_then(|(b, _)| decode_image_to_color_image(&b))
                    });
                if let Some(image) = img {
                    let _ = tx.send(WorkerEvent::FaviconLoaded { domain, image });
                    egui_ctx.request_repaint();
                }
            });
        }
    }

    fn render_stealth_top_bar(&mut self, ctx: &egui::Context) {
        let p = self.palette();
        let active_private = self.tabs.get(self.active_tab).map(|t| t.is_private).unwrap_or(false);
        let active_url = self.tabs[self.active_tab].url.clone();
        let active_title = self.tabs[self.active_tab].title.clone();
        let active_wv2 = self.tabs[self.active_tab].use_webview2;
        let active_ms = self.tabs[self.active_tab].last_load_ms;
        let can_back = self.tabs[self.active_tab].can_go_back();
        let can_fwd = self.tabs[self.active_tab].can_go_forward();

        egui::TopBottomPanel::top("stealth_unified_bar")
            .exact_height(44.0)
            .frame(
                Frame::new().fill(p.shell_bg).inner_margin(Margin {
                    left: 10,
                    right: 8,
                    top: 6,
                    bottom: 6,
                }),
            )
            .show(ctx, |ui| {
                let bar_rect = ui.max_rect();
                let mut topbar_hover_tip: Option<String> = None;

                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;

                    // Far-left compact Samarium emblem (draggable + double-click maximize)
                    let brand_resp = ui
                        .horizontal(|ui| {
                            if let Some(tex) = &self.app_logo_tex {
                                ui.image((tex.id(), Vec2::new(18.0, 18.0)));
                            } else {
                                ui.label(
                                    RichText::new("Sm")
                                        .strong()
                                        .size(12.0)
                                        .color(if active_private { p.private_accent } else { p.text }),
                                );
                            }
                            if active_private {
                                ui.label(
                                    RichText::new("Private")
                                        .strong()
                                        .size(11.0)
                                        .color(p.private_accent),
                                );
                            }
                        })
                        .response
                        .interact(Sense::click_and_drag());
                    if brand_resp.drag_started_by(egui::PointerButton::Primary) {
                        if let Some(hwnd) = self.main_hwnd {
                            start_window_drag(hwnd);
                        } else {
                            ctx.send_viewport_cmd(ViewportCommand::StartDrag);
                        }
                    }
                    if brand_resp.double_clicked() {
                        let is_max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                        ctx.send_viewport_cmd(ViewportCommand::Maximized(!is_max));
                    }

                    ui.add_space(4.0);

                    // Symmetrical pure-vector navigation controls: Back (<), Forward (>), Reload (↻)
                    let (back_rect, back_resp) =
                        ui.allocate_exact_size(Vec2::new(26.0, 26.0), Sense::click());
                    if can_back && back_resp.hovered() {
                        ui.painter().rect_filled(back_rect, CornerRadius::same(6), p.surface_hover);
                        ctx.set_cursor_icon(CursorIcon::PointingHand);
                    }
                    if back_resp.hovered() {
                        topbar_hover_tip = Some("Back (Alt+Left)".to_string());
                    }
                    {
                        let c = back_rect.center();
                        let col = if can_back { p.text } else { p.text_muted.linear_multiply(0.45) };
                        let st = Stroke::new(1.6_f32, col);
                        ui.painter().line_segment([Pos2::new(c.x + 2.5, c.y - 4.5), Pos2::new(c.x - 2.5, c.y)], st);
                        ui.painter().line_segment([Pos2::new(c.x - 2.5, c.y), Pos2::new(c.x + 2.5, c.y + 4.5)], st);
                    }
                    if can_back && back_resp.clicked() {
                        self.go_back(ctx);
                    }

                    let (fwd_rect, fwd_resp) =
                        ui.allocate_exact_size(Vec2::new(26.0, 26.0), Sense::click());
                    if can_fwd && fwd_resp.hovered() {
                        ui.painter().rect_filled(fwd_rect, CornerRadius::same(6), p.surface_hover);
                        ctx.set_cursor_icon(CursorIcon::PointingHand);
                    }
                    if fwd_resp.hovered() {
                        topbar_hover_tip = Some("Forward (Alt+Right)".to_string());
                    }
                    {
                        let c = fwd_rect.center();
                        let col = if can_fwd { p.text } else { p.text_muted.linear_multiply(0.45) };
                        let st = Stroke::new(1.6_f32, col);
                        ui.painter().line_segment([Pos2::new(c.x - 2.5, c.y - 4.5), Pos2::new(c.x + 2.5, c.y)], st);
                        ui.painter().line_segment([Pos2::new(c.x + 2.5, c.y), Pos2::new(c.x - 2.5, c.y + 4.5)], st);
                    }
                    if can_fwd && fwd_resp.clicked() {
                        self.go_forward(ctx);
                    }

                    let (rel_rect, rel_resp) =
                        ui.allocate_exact_size(Vec2::new(26.0, 26.0), Sense::click());
                    if rel_resp.hovered() {
                        ui.painter().rect_filled(rel_rect, CornerRadius::same(6), p.surface_hover);
                        ctx.set_cursor_icon(CursorIcon::PointingHand);
                        topbar_hover_tip = Some("Reload (Ctrl+R)".to_string());
                    }
                    ui.painter().text(
                        rel_rect.center(),
                        egui::Align2::CENTER_CENTER,
                        "↻",
                        FontId::proportional(15.0),
                        if rel_resp.hovered() { p.text } else { p.text_muted },
                    );
                    if rel_resp.clicked() {
                        self.reload_active(ctx);
                    }

                    // Dynamic overlap-proof omnibox sizing based on exact right-toolbar width
                    let total_w = bar_rect.width();
                    let left_used = ui.cursor().min.x - bar_rect.min.x;
                    let enabled_ext_count = if self.settings.show_extensions_bar {
                        self.plugin_host.plugins.iter().filter(|pl| pl.enabled).take(5).count()
                    } else {
                        0
                    };
                    let right_toolbar_w = 114.0 // Windows controls + spacing
                        + 12.0 // Divider 1 + padding
                        + 29.0 * 2.0 // Settings + Downloads
                        + 82.0 // Gemini AI chip + spacing
                        + if self.settings.show_extensions_bar {
                            12.0 + 30.0 + (enabled_ext_count as f32 * 29.0)
                        } else {
                            0.0
                        }
                        + if self.available_update.is_some() { 72.0 } else { 0.0 };
                    let bookmark_w = 32.0;
                    let pill_frame_pad = 22.0;
                    let available_for_pill =
                        (total_w - left_used - bookmark_w - right_toolbar_w - pill_frame_pad - 24.0)
                            .max(200.0);
                    let pill_w = (total_w * 0.48)
                        .clamp(240.0, 820.0)
                        .min(available_for_pill);
                    let total_center_w = pill_w + pill_frame_pad + bookmark_w;
                    let ideal_start = (total_w - total_center_w) * 0.46;
                    let max_start =
                        (total_w - right_toolbar_w - total_center_w - 14.0).max(left_used + 6.0);
                    let target_start = ideal_start.min(max_start).max(left_used + 6.0);
                    let spacer = (target_start - left_used).max(6.0);

                    // Draggable empty left spacer
                    let (_, left_drag) =
                        ui.allocate_exact_size(Vec2::new(spacer, 28.0), Sense::click_and_drag());
                    if left_drag.drag_started_by(egui::PointerButton::Primary) {
                        if let Some(hwnd) = self.main_hwnd {
                            start_window_drag(hwnd);
                        } else {
                            ctx.send_viewport_cmd(ViewportCommand::StartDrag);
                        }
                    }
                    if left_drag.double_clicked() {
                        let is_max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                        ctx.send_viewport_cmd(ViewportCommand::Maximized(!is_max));
                    }

                    // Brave-style Bookmark button directly to the left of the omnibox
                    let is_bm = self
                        .storage
                        .as_ref()
                        .and_then(|s| s.is_bookmarked(&active_url).ok())
                        .unwrap_or(false);
                    let (bm_rect, bm_resp) =
                        ui.allocate_exact_size(Vec2::new(26.0, 26.0), Sense::click());
                    if bm_resp.hovered() {
                        ui.painter().rect_filled(bm_rect, CornerRadius::same(6), p.surface_hover);
                        ctx.set_cursor_icon(CursorIcon::PointingHand);
                        topbar_hover_tip = Some(if is_bm {
                            "Remove Bookmark".to_string()
                        } else {
                            "Bookmark This Page (Ctrl+D)".to_string()
                        });
                    }
                    ui.painter().text(
                        bm_rect.center(),
                        egui::Align2::CENTER_CENTER,
                        if is_bm { "★" } else { "☆" },
                        FontId::proportional(14.5),
                        if is_bm { p.accent } else if bm_resp.hovered() { p.text } else { p.text_muted },
                    );
                    if bm_resp.clicked() && !active_url.starts_with("samarium://") {
                        if let Some(store) = &self.storage {
                            if is_bm {
                                let _ = store.remove_bookmark(&active_url);
                                self.show_toast("Removed bookmark");
                            } else {
                                let _ = store.add_bookmark(&active_url, &active_title, "General");
                                self.show_toast("Bookmarked page");
                            }
                        }
                    }

                    // Brave-style sleek dark Omnibox Pill
                    let url_id = ui.id().with("address_text_edit");
                    let is_focused = ctx.memory(|m| m.has_focus(url_id));
                    let pill_stroke = if is_focused {
                        Stroke::new(1.2_f32, Color32::from_rgb(113, 113, 122))
                    } else {
                        Stroke::new(1.0_f32, p.border)
                    };

                    let engine_name = self.search_engine().name();
                    let pill_resp = Frame::new()
                        .fill(p.viewport_bg)
                        .stroke(pill_stroke)
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::symmetric(10, 3))
                        .show(ui, |ui| {
                            ui.set_width(pill_w);
                            ui.horizontal_centered(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;

                                // Internal Samarium badge (like Brave's pill badge) or Site Shield / Lock
                                let active_blocked = self.tabs[self.active_tab].blocked_count;
                                let lock_str = if active_url.starts_with("samarium://") {
                                    "Samarium".to_string()
                                } else if active_blocked > 0 {
                                    format!("🛡 {active_blocked}")
                                } else {
                                    "🔒".to_string()
                                };
                                let lock_col = if active_url.starts_with("samarium://") {
                                    p.accent
                                } else if active_blocked > 0 {
                                    p.success
                                } else {
                                    p.text_muted
                                };
                                let lock_resp = ui.add(
                                    egui::Label::new(
                                        RichText::new(lock_str).size(11.5).color(lock_col),
                                    )
                                    .sense(Sense::click()),
                                );
                                if lock_resp.hovered() {
                                    ctx.set_cursor_icon(CursorIcon::PointingHand);
                                    topbar_hover_tip = Some(format!(
                                        "Site Shield ({active_blocked} blocked) & Permissions"
                                    ));
                                }
                                if lock_resp.clicked() && !active_url.starts_with("samarium://") {
                                    self.show_site_popover = !self.show_site_popover;
                                }

                                // Dynamically reserve space on the right for whichever inline chips are visible
                                let site_zoom = self.active_site_zoom();
                                let show_zoom = site_zoom != 100 && !active_url.starts_with("samarium://");
                                let show_fill = !active_url.starts_with("samarium://") && {
                                    let dom = domain_from_url(&active_url);
                                    self.storage.as_ref().and_then(|s| {
                                        s.list_vault_entries().ok()?.into_iter().find(|e| {
                                            let es = e.site.to_ascii_lowercase();
                                            !es.is_empty() && (dom.contains(&es) || es.contains(&dom))
                                        })
                                    }).is_some()
                                };
                                let lock_reserve = if active_url.starts_with("samarium://") { 68.0 } else if active_blocked > 0 { 44.0 } else { 24.0 };
                                let right_chips_w = (if self.mcp_handle.running { 62.0 } else { 0.0 })
                                    + (if active_wv2 { 72.0 } else { 44.0 })
                                    + (if active_ms.is_some() { 48.0 } else { 0.0 })
                                    + (if show_fill { 42.0 } else { 0.0 })
                                    + (if show_zoom { 48.0 } else { 0.0 })
                                    + 12.0;
                                let input_w = (pill_w - lock_reserve - right_chips_w).max(64.0);
                                let pill_clip = ui.max_rect().expand(2.0);
                                ui.set_clip_rect(pill_clip);

                                let resp = ui.add_sized(
                                    Vec2::new(input_w, 24.0),
                                    TextEdit::singleline(&mut self.address_input)
                                        .id(url_id)
                                        .frame(false)
                                        .font(FontId::proportional(13.0))
                                        .hint_text(format!("Search {engine_name} or enter URL…")),
                                );
                                if self.focus_address_bar {
                                    if let Some(hwnd) = self.main_hwnd {
                                        reclaim_keyboard_focus(hwnd);
                                    }
                                    resp.request_focus();
                                    self.focus_address_bar = false;
                                }
                                // Reclaim Win32 focus from WebView2 + select entire URL on click/focus
                                if resp.clicked() || resp.gained_focus() {
                                    if let Some(hwnd) = self.main_hwnd {
                                        reclaim_keyboard_focus(hwnd);
                                    }
                                }
                                if resp.gained_focus() {
                                    if let Some(mut state) = egui::TextEdit::load_state(ctx, url_id) {
                                        let len = self.address_input.chars().count();
                                        let ccursor = egui::text::CCursor::new(len);
                                        state.cursor.set_char_range(Some(
                                            egui::text::CCursorRange::two(
                                                egui::text::CCursor::new(0),
                                                ccursor,
                                            ),
                                        ));
                                        state.store(ctx, url_id);
                                    }
                                }
                                if resp.changed() {
                                    self.selected_suggestion = None;
                                    let q = self.address_input.trim().to_string();
                                    if self.settings.search_suggestions_enabled
                                        && q.len() >= 2
                                        && !q.starts_with("samarium://")
                                    {
                                        self.show_suggestions = true;
                                        self.last_typed_at = Some(Instant::now());
                                    } else {
                                        self.show_suggestions = false;
                                        self.suggestions.clear();
                                    }
                                    self.rebuild_omnibox_state();
                                }

                                // Draw inline ghost autocomplete suffix (e.g. "yo" + muted "utube.com")
                                if resp.has_focus() && self.selected_suggestion.is_none() {
                                    if let Some((suffix, _)) = &self.inline_autocomplete {
                                        let typed_galley = ui.painter().layout_no_wrap(
                                            self.address_input.clone(),
                                            FontId::proportional(13.0),
                                            p.text,
                                        );
                                        let ghost_x = resp.rect.min.x + typed_galley.size().x + 1.0;
                                        if ghost_x + 20.0 < resp.rect.max.x {
                                            ui.painter().text(
                                                Pos2::new(ghost_x, resp.rect.center().y),
                                                egui::Align2::LEFT_CENTER,
                                                suffix,
                                                FontId::proportional(13.0),
                                                Color32::from_rgb(113, 113, 122),
                                            );
                                        }
                                    }
                                }

                                if resp.has_focus() {
                                    if ui.input(|i| i.key_pressed(Key::Escape)) {
                                        self.show_suggestions = false;
                                        self.selected_suggestion = None;
                                    }
                                    // Tab accepts inline URL autocomplete into the input box
                                    if ui.input(|i| i.key_pressed(Key::Tab)) {
                                        if let Some((suffix, _)) = self.inline_autocomplete.clone() {
                                            self.address_input.push_str(&suffix);
                                            self.rebuild_omnibox_state();
                                        }
                                    }
                                    if ui.input(|i| i.key_pressed(Key::ArrowDown)) && !self.omnibox_items.is_empty() {
                                        self.show_suggestions = true;
                                        self.selected_suggestion = Some(match self.selected_suggestion {
                                            Some(idx) => (idx + 1) % self.omnibox_items.len(),
                                            None => 0,
                                        });
                                    }
                                    if ui.input(|i| i.key_pressed(Key::ArrowUp)) && !self.omnibox_items.is_empty() {
                                        self.show_suggestions = true;
                                        self.selected_suggestion = Some(match self.selected_suggestion {
                                            Some(idx) => (idx + self.omnibox_items.len() - 1) % self.omnibox_items.len(),
                                            None => self.omnibox_items.len() - 1,
                                        });
                                    }
                                }

                                let enter_pressed = (resp.has_focus() || resp.lost_focus())
                                    && ui.input(|i| i.key_pressed(Key::Enter));
                                if enter_pressed {
                                    let query = if let Some(sel) = self.selected_suggestion {
                                        self.omnibox_items
                                            .get(sel)
                                            .map(|it| it.target.clone())
                                            .unwrap_or_else(|| self.address_input.clone())
                                    } else if let Some((_, full_url)) = &self.inline_autocomplete {
                                        full_url.clone()
                                    } else {
                                        self.address_input.clone()
                                    };
                                    self.show_suggestions = false;
                                    self.selected_suggestion = None;
                                    self.inline_autocomplete = None;
                                    self.navigate_active(&query, ctx);
                                }

                                // Right-aligned inline micro-chips inside omnibox (exact 3A look)
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.spacing_mut().item_spacing.x = 5.0;

                                    // Per-site zoom badge (click to reset to 100%)
                                    let site_zoom = self.active_site_zoom();
                                    if site_zoom != 100 && !active_url.starts_with("samarium://") {
                                        let zoom_resp = pill_chip(ui, &format!("{site_zoom}%"), p, false);
                                        if zoom_resp.hovered() {
                                            topbar_hover_tip = Some("Click to reset zoom to 100% (Ctrl+0)".to_string());
                                        }
                                        if zoom_resp.clicked() {
                                            self.adjust_active_zoom(0, true, ctx);
                                        }
                                    }

                                    // Bitwarden Vault 1-click Autofill chip when a saved login matches this domain
                                    if !active_url.starts_with("samarium://") {
                                        let dom = domain_from_url(&active_url);
                                        let matched_cred = self.storage.as_ref().and_then(|s| {
                                            s.list_vault_entries().ok()?.into_iter().find(|e| {
                                                let es = e.site.to_ascii_lowercase();
                                                !es.is_empty() && (dom.contains(&es) || es.contains(&dom))
                                            })
                                        });
                                        if let Some(cred) = matched_cred {
                                            let fill_resp = pill_chip(ui, "Fill", p, true);
                                            if fill_resp.hovered() {
                                                topbar_hover_tip = Some(format!("Autofill {} ({})", cred.site, cred.username));
                                            }
                                            if fill_resp.clicked() {
                                                let tid = self.tabs[self.active_tab].id;
                                                self.webview_host.autofill_credentials(
                                                    tid,
                                                    &cred.username,
                                                    &cred.password,
                                                );
                                                self.show_toast(format!("Autofilled {}", cred.username));
                                            }
                                        }
                                    }

                                    // Engine chip (WebView2 / Rust)
                                    let mode_txt = if active_wv2 { "WebView2" } else { "Rust" };
                                    let mode_resp = pill_chip(ui, mode_txt, p, false);
                                    if mode_resp.hovered() {
                                        topbar_hover_tip = Some("Switch active tab: WebView2 / Rust Engine".to_string());
                                    }
                                    if mode_resp.clicked() {
                                        self.toggle_active_engine_mode(ctx);
                                    }

                                    // Load speed / RAM badge (e.g. 14ms)
                                    if let Some(ms) = active_ms {
                                        Frame::new()
                                            .fill(Color32::from_rgb(24, 24, 28))
                                            .stroke(Stroke::new(1.0_f32, p.border))
                                            .corner_radius(CornerRadius::same(5))
                                            .inner_margin(Margin::symmetric(5, 2))
                                            .show(ui, |ui| {
                                                ui.label(
                                                    RichText::new(format!("{ms}ms"))
                                                        .font(FontId::monospace(10.5))
                                                        .color(p.text_muted),
                                                );
                                            });
                                    }

                                    // Clickable Emerald ● MCP live pill with generous hitbox -> Universal MCP Popover
                                    if self.mcp_handle.running {
                                        let (mcp_rect, mcp_resp) = ui.allocate_exact_size(
                                            Vec2::new(56.0, 22.0),
                                            Sense::click(),
                                        );
                                        let mcp_bg = if self.show_mcp_popover {
                                            p.surface_active
                                        } else if mcp_resp.hovered() {
                                            p.surface_hover
                                        } else {
                                            Color32::from_rgba_unmultiplied(16, 185, 129, 24)
                                        };
                                        let mcp_stroke = if self.show_mcp_popover || mcp_resp.hovered() {
                                            Stroke::new(1.0_f32, p.success)
                                        } else {
                                            Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(16, 185, 129, 75))
                                        };
                                        ui.painter().rect_filled(mcp_rect, CornerRadius::same(6), mcp_bg);
                                        ui.painter().rect_stroke(mcp_rect, CornerRadius::same(6), mcp_stroke, StrokeKind::Inside);
                                        ui.painter().circle_filled(
                                            Pos2::new(mcp_rect.min.x + 11.0, mcp_rect.center().y),
                                            3.2,
                                            p.success,
                                        );
                                        ui.painter().text(
                                            Pos2::new(mcp_rect.min.x + 19.0, mcp_rect.center().y),
                                            egui::Align2::LEFT_CENTER,
                                            "MCP",
                                            FontId::proportional(11.0),
                                            if self.show_mcp_popover || mcp_resp.hovered() { p.text } else { p.text_muted },
                                        );
                                        if mcp_resp.hovered() {
                                            ctx.set_cursor_icon(CursorIcon::PointingHand);
                                            topbar_hover_tip = Some(
                                                "Universal MCP active — Click for setup".to_string(),
                                            );
                                        }
                                        if mcp_resp.clicked() {
                                            self.show_mcp_popover = !self.show_mcp_popover;
                                            if self.show_mcp_popover {
                                                self.show_extensions_popover = false;
                                                self.show_site_popover = false;
                                            }
                                        }
                                    }
                                });
                            });
                        });
                    self.address_bar_rect = pill_resp.response.rect;

                    // Brave-style flat right-side icon toolbar + draggable spacer + Windows controls
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 3.0;

                        if window_control_btn(ui, WinControlKind::Close, p).clicked() {
                            self.persist_session();
                            ctx.send_viewport_cmd(ViewportCommand::Close);
                        }

                        let is_max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                        if window_control_btn(ui, WinControlKind::Maximize(is_max), p).clicked() {
                            ctx.send_viewport_cmd(ViewportCommand::Maximized(!is_max));
                        }

                        if window_control_btn(ui, WinControlKind::Minimize, p).clicked() {
                            ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
                        }

                        // Subtle divider before window controls
                        let (sep1, _) = ui.allocate_exact_size(Vec2::new(6.0, 18.0), Sense::hover());
                        ui.painter().line_segment(
                            [Pos2::new(sep1.center().x, sep1.min.y + 2.0), Pos2::new(sep1.center().x, sep1.max.y - 2.0)],
                            Stroke::new(1.0_f32, p.border),
                        );

                        // Settings flat icon
                        let cfg_active = active_url == "samarium://settings";
                        let (cfg_rect, cfg_resp) =
                            ui.allocate_exact_size(Vec2::new(26.0, 26.0), Sense::click());
                        if cfg_active {
                            ui.painter().rect_filled(cfg_rect, CornerRadius::same(6), p.surface_active);
                        } else if cfg_resp.hovered() {
                            ui.painter().rect_filled(cfg_rect, CornerRadius::same(6), p.surface_hover);
                        }
                        ui.painter().text(
                            cfg_rect.center(),
                            egui::Align2::CENTER_CENTER,
                            "⚙",
                            FontId::proportional(14.5),
                            if cfg_active || cfg_resp.hovered() { p.text } else { p.text_muted },
                        );
                        if cfg_resp.hovered() {
                            ctx.set_cursor_icon(CursorIcon::PointingHand);
                            topbar_hover_tip = Some("Settings".to_string());
                        }
                        if cfg_resp.clicked() {
                            self.open_new_tab("samarium://settings".to_string(), false, ctx);
                        }

                        // Downloads flat icon
                        let dl_active = active_url == "samarium://downloads" || self.show_downloads_popover;
                        let (dl_rect, dl_resp) =
                            ui.allocate_exact_size(Vec2::new(26.0, 26.0), Sense::click());
                        if dl_active {
                            ui.painter().rect_filled(dl_rect, CornerRadius::same(6), p.surface_active);
                        } else if dl_resp.hovered() {
                            ui.painter().rect_filled(dl_rect, CornerRadius::same(6), p.surface_hover);
                        }
                        ui.painter().text(
                            dl_rect.center(),
                            egui::Align2::CENTER_CENTER,
                            "↓",
                            FontId::proportional(14.5),
                            if dl_active || dl_resp.hovered() { p.text } else { p.text_muted },
                        );
                        if dl_resp.hovered() {
                            ctx.set_cursor_icon(CursorIcon::PointingHand);
                            topbar_hover_tip = Some("Downloads (Ctrl+J)".to_string());
                        }
                        if dl_resp.clicked() {
                            self.show_downloads_popover = !self.show_downloads_popover;
                            if self.show_downloads_popover {
                                self.show_extensions_popover = false;
                                self.show_mcp_popover = false;
                                self.show_site_popover = false;
                                self.show_screenshot_popover = false;
                            }
                        }
                        self.downloads_btn_rect = dl_rect;

                        // Gemini AI Sidebar toggle (flat vector sparkle like Brave Leo)
                        let gemini_open = self.right_panel.open
                            && self.right_panel.active_tab == RightPanelTab::Gemini;
                        let gemini_resp = gemini_chip(ui, p, gemini_open);
                        if gemini_resp.hovered() {
                            topbar_hover_tip = Some("Toggle Gemini AI, Notes & Vault Sidebar".to_string());
                        }
                        if gemini_resp.clicked() {
                            if gemini_open {
                                self.right_panel.open = false;
                            } else {
                                self.right_panel.open = true;
                                self.right_panel.active_tab = RightPanelTab::Gemini;
                            }
                        }

                        // Flat Extensions strip (no outer box — clean Brave-style right toolbar)
                        if self.settings.show_extensions_bar {
                            let (sep2, _) = ui.allocate_exact_size(Vec2::new(6.0, 18.0), Sense::hover());
                            ui.painter().line_segment(
                                [Pos2::new(sep2.center().x, sep2.min.y + 2.0), Pos2::new(sep2.center().x, sep2.max.y - 2.0)],
                                Stroke::new(1.0_f32, p.border),
                            );

                            let ext_menu_resp = extensions_bar_btn(ui, p, self.show_extensions_popover);
                            if ext_menu_resp.hovered() {
                                topbar_hover_tip = Some("Extensions & User Scripts".to_string());
                            }
                            if ext_menu_resp.clicked() {
                                self.show_extensions_popover = !self.show_extensions_popover;
                                if self.show_extensions_popover {
                                    self.show_mcp_popover = false;
                                    self.show_site_popover = false;
                                }
                            }
                            self.extensions_bar_rect = ext_menu_resp.rect;

                            let mut toggle_ext_id: Option<String> = None;
                            let ext_colors = [
                                Color32::from_rgb(99, 102, 241),
                                Color32::from_rgb(16, 185, 129),
                                Color32::from_rgb(245, 158, 11),
                                Color32::from_rgb(236, 72, 153),
                                Color32::from_rgb(14, 165, 233),
                            ];
                            let enabled_exts: Vec<_> = self
                                .plugin_host
                                .plugins
                                .iter()
                                .filter(|pl| pl.enabled)
                                .take(5)
                                .enumerate()
                                .collect();
                            for (idx, ext) in enabled_exts.into_iter().rev() {
                                let (rect, resp) =
                                    ui.allocate_exact_size(Vec2::new(24.0, 24.0), Sense::click());
                                let badge_col = ext_colors[idx % ext_colors.len()];
                                let bg = if resp.hovered() {
                                    p.surface_hover
                                } else {
                                    Color32::from_rgba_unmultiplied(
                                        badge_col.r(),
                                        badge_col.g(),
                                        badge_col.b(),
                                        38,
                                    )
                                };
                                ui.painter().rect_filled(rect, CornerRadius::same(6), bg);
                                let initial = ext
                                    .name
                                    .chars()
                                    .next()
                                    .unwrap_or('E')
                                    .to_ascii_uppercase()
                                    .to_string();
                                ui.painter().text(
                                    rect.center(),
                                    egui::Align2::CENTER_CENTER,
                                    initial,
                                    FontId::proportional(11.0),
                                    badge_col,
                                );
                                if resp.hovered() {
                                    ctx.set_cursor_icon(CursorIcon::PointingHand);
                                    topbar_hover_tip = Some(format!(
                                        "{} (v{}) · Click to disable",
                                        ext.name, ext.version
                                    ));
                                }
                                if resp.clicked() {
                                    toggle_ext_id = Some(ext.id.clone());
                                }
                            }
                            if let Some(id) = toggle_ext_id {
                                self.plugin_host.toggle_plugin(&id);
                                self.webview_host.sync_plugins(&self.plugin_host.plugins);
                                self.show_toast("Toggled extension (reload tab to apply)");
                            }
                        }

                        // Built-in Auto-Updater notification pill (#20)
                        if let Some(upd) = self.available_update.clone() {
                            let upd_resp = pill_chip(ui, &format!("↑ v{}", upd.latest_version), p, true);
                            if upd_resp.hovered() {
                                topbar_hover_tip = Some(format!(
                                    "Update Samarium v{} ready — Click to open release",
                                    upd.latest_version
                                ));
                            }
                            if upd_resp.clicked() {
                                self.open_new_tab(upd.release_url, false, ctx);
                            }
                        }

                        let rem_w = ui.available_width().max(8.0);
                        let (right_drag_rect, right_drag) =
                            ui.allocate_exact_size(Vec2::new(rem_w, 28.0), Sense::click_and_drag());
                        // Paint top-bar hover tooltip strictly inside the 44px top bar so WebView2 never clips it
                        if let Some(tip) = topbar_hover_tip {
                            if right_drag_rect.width() > 60.0 {
                                let max_chars = ((right_drag_rect.width() - 24.0) / 6.2).max(10.0) as usize;
                                let display = truncate(&tip, max_chars);
                                let font = FontId::proportional(11.0);
                                let galley = ui.painter().layout_no_wrap(display, font, p.text);
                                let pill_w = (galley.size().x + 16.0).min(right_drag_rect.width() - 8.0);
                                let pill_h = 22.0;
                                let pill_min = Pos2::new(
                                    right_drag_rect.min.x + 6.0,
                                    right_drag_rect.center().y - pill_h * 0.5,
                                );
                                let pill_rect = Rect::from_min_size(pill_min, Vec2::new(pill_w, pill_h));
                                ui.painter().rect_filled(
                                    pill_rect,
                                    CornerRadius::same(6),
                                    p.surface_active,
                                );
                                ui.painter().rect_stroke(
                                    pill_rect,
                                    CornerRadius::same(6),
                                    Stroke::new(1.0_f32, p.border),
                                    egui::StrokeKind::Inside,
                                );
                                ui.painter().galley(
                                    Pos2::new(
                                        pill_rect.min.x + 8.0,
                                        pill_rect.center().y - galley.size().y * 0.5,
                                    ),
                                    galley,
                                    p.text,
                                );
                            }
                        }
                        if right_drag.drag_started_by(egui::PointerButton::Primary) {
                            if let Some(hwnd) = self.main_hwnd {
                                start_window_drag(hwnd);
                            } else {
                                ctx.send_viewport_cmd(ViewportCommand::StartDrag);
                            }
                        }
                        if right_drag.double_clicked() {
                            ctx.send_viewport_cmd(ViewportCommand::Maximized(!is_max));
                        }
                    });
                });
            });

        // Secondary horizontal tab strip only when user explicitly chooses Top Tabs mode
        if self.settings.tab_position == TabPosition::Top {
            egui::TopBottomPanel::top("top_tab_strip_bar")
                .exact_height(34.0)
                .frame(Frame::new().fill(p.shell_bg).inner_margin(Margin::symmetric(12, 3)))
                .show(ctx, |ui| {
                    let mut select_idx = None;
                    let mut close_idx = None;
                    let mut open_new = false;
                    ScrollArea::horizontal().id_salt("top_tabs_scroll").show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            for (idx, tab) in self.tabs.iter().enumerate() {
                                if tab.workspace_id != self.active_workspace_id {
                                    continue;
                                }
                                let active = idx == self.active_tab;
                                let fill = if active { p.surface_active } else { Color32::TRANSPARENT };
                                Frame::new()
                                    .fill(fill)
                                    .stroke(if active { Stroke::new(1.0_f32, p.border) } else { Stroke::NONE })
                                    .corner_radius(CornerRadius::same(7))
                                    .inner_margin(Margin::symmetric(10, 3))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            if ui
                                                .add(
                                                    egui::Label::new(
                                                        RichText::new(truncate(&tab.title, 20))
                                                            .size(12.0)
                                                            .color(if active { p.text } else { p.text_muted }),
                                                    )
                                                    .sense(Sense::click()),
                                                )
                                                .clicked()
                                            {
                                                select_idx = Some(idx);
                                            }
                                            if icon_button(ui, "×", 11.5, p, false, "Close").clicked() {
                                                close_idx = Some(idx);
                                            }
                                        });
                                    });
                            }
                            if icon_button(ui, "+", 14.0, p, false, "New Tab (Ctrl+T)").clicked() {
                                open_new = true;
                            }
                        });
                    });
                    if let Some(i) = select_idx {
                        self.select_tab(i, ctx);
                    }
                    if let Some(i) = close_idx {
                        self.close_tab(i);
                    }
                    if open_new {
                        self.open_new_tab("samarium://newtab".to_string(), false, ctx);
                    }
                });
        }
    }

    #[allow(dead_code)]
    fn render_custom_titlebar(&mut self, ctx: &egui::Context) {
        let p = self.palette();
        let active_private = self.tabs.get(self.active_tab).map(|t| t.is_private).unwrap_or(false);

        egui::TopBottomPanel::top("custom_titlebar")
            .exact_height(42.0)
            .frame(
                Frame::new().fill(p.shell_bg).inner_margin(Margin {
                    left: 12,
                    right: 6,
                    top: 4,
                    bottom: 4,
                }),
            )
            .show(ctx, |ui| {
                let titlebar_rect = ui.max_rect();
                let drag_resp = ui.interact(
                    titlebar_rect,
                    ui.id().with("titlebar_drag"),
                    Sense::click_and_drag(),
                );
                if drag_resp.drag_started_by(egui::PointerButton::Primary) {
                    ctx.send_viewport_cmd(ViewportCommand::StartDrag);
                }
                if drag_resp.double_clicked() {
                    let is_max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                    ctx.send_viewport_cmd(ViewportCommand::Maximized(!is_max));
                }

                ui.horizontal_centered(|ui| {
                    let brand_color = if active_private { p.private_accent } else { p.accent };
                    let brand_text = if active_private {
                        "◆  Samarium  •  Private"
                    } else {
                        "◆  Samarium"
                    };
                    Frame::new()
                        .fill(Color32::from_rgba_unmultiplied(
                            brand_color.r(),
                            brand_color.g(),
                            brand_color.b(),
                            34,
                        ))
                        .corner_radius(CornerRadius::same(7))
                        .inner_margin(Margin::symmetric(8, 3))
                        .show(ui, |ui| {
                            ui.label(RichText::new(brand_text).strong().size(12.5).color(brand_color));
                        });

                    if self.settings.tab_position == TabPosition::Left {
                        ui.add_space(4.0);
                        let icon = if self.settings.sidebar_auto_collapse { "◧" } else { "☰" };
                        let tip = if self.settings.sidebar_auto_collapse {
                            "Sidebar: Compact Auto-Expand (click to lock open)"
                        } else {
                            "Sidebar: Locked Open (click for compact favicon rail)"
                        };
                        if icon_button(ui, icon, 14.0, p, !self.settings.sidebar_auto_collapse, tip).clicked() {
                            self.settings.sidebar_auto_collapse = !self.settings.sidebar_auto_collapse;
                            self.persist_settings(ctx);
                        }
                    }

                    ui.add_space(4.0);
                    if pill_chip(ui, "⌘  Ctrl+K", p, false)
                        .on_hover_text("Open Command Palette (Ctrl+K)")
                        .clicked()
                    {
                        self.show_command_palette = true;
                        self.palette_query.clear();
                        self.palette_selected = 0;
                    }

                    // Active Profile pill
                    let profile_label = self
                        .storage
                        .as_ref()
                        .map(|s| s.profile_name.clone())
                        .unwrap_or_else(|| "Default".to_string());
                    ui.add_space(4.0);
                    if pill_chip(ui, &format!("👤 {profile_label}"), p, false)
                        .on_hover_text("Manage or switch browser profiles in Settings")
                        .clicked()
                    {
                        self.open_new_tab("samarium://settings".to_string(), false, ctx);
                    }

                    // 1-click Free RAM button in titlebar
                    ui.add_space(4.0);
                    let wv_live = self.webview_host.live_count();
                    if pill_chip(ui, &format!("🧹 Free RAM ({wv_live})"), p, false)
                        .on_hover_text("Hibernate inactive tabs, suspend background WebView2 processes, and trim Windows working set")
                        .clicked()
                    {
                        self.hibernate_inactive_tabs();
                    }

                    // Antigravity MCP live indicator + active page load speed badge
                    if self.mcp_handle.running {
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(format!("● MCP :{}", self.mcp_handle.port))
                                .size(11.0)
                                .color(p.success),
                        )
                        .on_hover_text(format!(
                            "Antigravity Control Server active at http://127.0.0.1:{}/mcp",
                            self.mcp_handle.port
                        ));
                    }
                    if let Some(ms) = self.tabs.get(self.active_tab).and_then(|t| t.last_load_ms) {
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(format!("⚡ {ms}ms"))
                                .size(11.0)
                                .color(p.text_muted),
                        )
                        .on_hover_text(format!(
                            "Custom Rust engine load time (HTTP cache: {} items)",
                            self.http.cache_len()
                        ));
                    }

                    if self.settings.tab_position == TabPosition::Top {
                        ui.add_space(8.0);
                        let mut select_idx = None;
                        let mut close_idx = None;
                        let mut open_new = false;

                        ScrollArea::horizontal()
                            .id_salt("top_tabs_scroll")
                            .max_width((ui.available_width() - 140.0).max(120.0))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 4.0;
                                    for (idx, tab) in self.tabs.iter().enumerate() {
                                        if tab.workspace_id != self.active_workspace_id {
                                            continue;
                                        }
                                        let active = idx == self.active_tab;
                                        let fill = if active { p.surface_active } else { Color32::TRANSPARENT };
                                        let stroke = if active {
                                            Stroke::new(1.0_f32, p.border)
                                        } else {
                                            Stroke::NONE
                                        };
                                        Frame::new()
                                            .fill(fill)
                                            .stroke(stroke)
                                            .corner_radius(CornerRadius::same(8))
                                            .inner_margin(Margin::symmetric(10, 4))
                                            .show(ui, |ui| {
                                                ui.horizontal(|ui| {
                                                    let label = truncate(&tab.title, 18);
                                                    let resp = ui.add(
                                                        egui::Label::new(
                                                            RichText::new(label)
                                                                .size(12.0)
                                                                .color(if active { p.text } else { p.text_muted }),
                                                        )
                                                        .sense(Sense::click()),
                                                    );
                                                    if resp.clicked() {
                                                        select_idx = Some(idx);
                                                    }
                                                    if icon_button(ui, "×", 12.0, p, false, "Close tab").clicked() {
                                                        close_idx = Some(idx);
                                                    }
                                                });
                                            });
                                    }
                                    if icon_button(ui, "+", 15.0, p, false, "New Tab (Ctrl+T)").clicked() {
                                        open_new = true;
                                    }
                                });
                            });

                        if let Some(i) = select_idx {
                            self.select_tab(i, ctx);
                        }
                        if let Some(i) = close_idx {
                            self.close_tab(i);
                        }
                        if open_new {
                            self.open_new_tab("samarium://newtab".to_string(), false, ctx);
                        }
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;

                        if window_control_btn(ui, WinControlKind::Close, p).clicked() {
                            self.persist_session();
                            ctx.send_viewport_cmd(ViewportCommand::Close);
                        }

                        let is_max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                        if window_control_btn(ui, WinControlKind::Maximize(is_max), p).clicked() {
                            ctx.send_viewport_cmd(ViewportCommand::Maximized(!is_max));
                        }

                        if window_control_btn(ui, WinControlKind::Minimize, p).clicked() {
                            ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
                        }

                        // Built-in Auto-Updater notification pill (#20)
                        if let Some(upd) = self.available_update.clone() {
                            if pill_chip(ui, &format!("↑ v{}", upd.latest_version), p, true)
                                .on_hover_text(format!("Update Samarium v{} ready — Click to open release", upd.latest_version))
                                .clicked()
                            {
                                self.open_new_tab(upd.release_url, false, ctx);
                            }
                        }
                    });
                });
            });
    }

    #[allow(dead_code)]
    fn render_address_bar(&mut self, ctx: &egui::Context) {
        if !self.settings.show_address_bar {
            return;
        }
        let p = self.palette();

        egui::TopBottomPanel::top("address_bar")
            .exact_height(46.0)
            .frame(
                Frame::new().fill(p.shell_bg).inner_margin(Margin {
                    left: 12,
                    right: 12,
                    top: 2,
                    bottom: 8,
                }),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;

                    let can_back = self.tabs.get(self.active_tab).map(|t| t.can_go_back()).unwrap_or(false);
                    let can_fwd = self.tabs.get(self.active_tab).map(|t| t.can_go_forward()).unwrap_or(false);

                    if icon_button_enabled(ui, "←", 14.5, p, can_back, "Back (Alt+Left)").clicked() {
                        self.go_back(ctx);
                    }
                    if icon_button_enabled(ui, "→", 14.5, p, can_fwd, "Forward (Alt+Right)").clicked() {
                        self.go_forward(ctx);
                    }
                    if icon_button(ui, "↻", 14.5, p, false, "Reload (Ctrl+R)").clicked() {
                        self.reload_active(ctx);
                    }
                    if icon_button(ui, "⌂", 14.5, p, false, "New Tab").clicked() {
                        self.navigate_active("samarium://newtab", ctx);
                    }

                    ui.add_space(6.0);

                    let active_url = self.tabs[self.active_tab].url.clone();
                    let active_title = self.tabs[self.active_tab].title.clone();
                    let active_blocked = self.tabs[self.active_tab].blocked_count;
                    let active_reader = self.tabs[self.active_tab].reader_mode;
                    let active_wv2 = self.tabs[self.active_tab].use_webview2;
                    let engine_name = self.search_engine().name();
                    let pill_width = (ui.available_width() - 426.0).max(160.0);

                    let url_id = ui.id().with("address_text_edit");
                    let is_focused = ctx.memory(|m| m.has_focus(url_id));
                    let pill_stroke = if is_focused {
                        Stroke::new(1.5_f32, p.accent)
                    } else {
                        Stroke::new(1.0_f32, p.border)
                    };

                    let pill_resp = Frame::new()
                        .fill(p.surface)
                        .stroke(pill_stroke)
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(Margin::symmetric(8, 4))
                        .show(ui, |ui| {
                            ui.set_width(pill_width);
                            ui.horizontal_centered(|ui| {
                                let shield_label = if active_url.starts_with("samarium://") {
                                    "◆"
                                } else if active_url.starts_with("https://") {
                                    "🔒"
                                } else {
                                    "○"
                                };
                                if icon_button(
                                    ui,
                                    shield_label,
                                    12.5,
                                    p,
                                    self.show_site_popover,
                                    "Site Permissions & Privacy Shield",
                                )
                                .clicked()
                                    && !active_url.starts_with("samarium://")
                                {
                                    self.show_site_popover = !self.show_site_popover;
                                }

                                let resp = ui.add_sized(
                                    Vec2::new((pill_width - 135.0).max(80.0), 22.0),
                                    TextEdit::singleline(&mut self.address_input)
                                        .id(url_id)
                                        .frame(false)
                                        .font(FontId::proportional(13.5))
                                        .hint_text(format!("Search with {engine_name} or enter URL…")),
                                );
                                if self.focus_address_bar {
                                    resp.request_focus();
                                    self.focus_address_bar = false;
                                }
                                if resp.changed() {
                                    self.selected_suggestion = None;
                                    let q = self.address_input.trim().to_string();
                                    if self.settings.search_suggestions_enabled
                                        && q.len() >= 2
                                        && !q.starts_with("samarium://")
                                    {
                                        self.show_suggestions = true;
                                        self.last_typed_at = Some(Instant::now());
                                    } else {
                                        self.show_suggestions = false;
                                        self.suggestions.clear();
                                    }
                                    self.rebuild_omnibox_state();
                                }

                                // Draw inline ghost autocomplete suffix (e.g. "yo" + muted "utube.com")
                                if resp.has_focus() && self.selected_suggestion.is_none() {
                                    if let Some((suffix, _)) = &self.inline_autocomplete {
                                        let typed_galley = ui.painter().layout_no_wrap(
                                            self.address_input.clone(),
                                            FontId::proportional(13.0),
                                            p.text,
                                        );
                                        let ghost_x = resp.rect.min.x + typed_galley.size().x + 1.0;
                                        if ghost_x + 20.0 < resp.rect.max.x {
                                            ui.painter().text(
                                                Pos2::new(ghost_x, resp.rect.center().y),
                                                egui::Align2::LEFT_CENTER,
                                                suffix,
                                                FontId::proportional(13.0),
                                                Color32::from_rgb(113, 113, 122),
                                            );
                                        }
                                    }
                                }

                                if resp.has_focus() {
                                    if ui.input(|i| i.key_pressed(Key::Escape)) {
                                        self.show_suggestions = false;
                                        self.selected_suggestion = None;
                                    }
                                    // Tab accepts inline URL autocomplete into the input box
                                    if ui.input(|i| i.key_pressed(Key::Tab)) {
                                        if let Some((suffix, _)) = self.inline_autocomplete.clone() {
                                            self.address_input.push_str(&suffix);
                                            self.rebuild_omnibox_state();
                                        }
                                    }
                                    if ui.input(|i| i.key_pressed(Key::ArrowDown)) && !self.omnibox_items.is_empty() {
                                        self.show_suggestions = true;
                                        self.selected_suggestion = Some(match self.selected_suggestion {
                                            Some(idx) => (idx + 1) % self.omnibox_items.len(),
                                            None => 0,
                                        });
                                    }
                                    if ui.input(|i| i.key_pressed(Key::ArrowUp)) && !self.omnibox_items.is_empty() {
                                        self.show_suggestions = true;
                                        self.selected_suggestion = Some(match self.selected_suggestion {
                                            Some(idx) => (idx + self.omnibox_items.len() - 1) % self.omnibox_items.len(),
                                            None => self.omnibox_items.len() - 1,
                                        });
                                    }
                                }

                                let enter_pressed = (resp.has_focus() || resp.lost_focus())
                                    && ui.input(|i| i.key_pressed(Key::Enter));
                                if enter_pressed {
                                    let query = if let Some(sel) = self.selected_suggestion {
                                        self.omnibox_items
                                            .get(sel)
                                            .map(|it| it.target.clone())
                                            .unwrap_or_else(|| self.address_input.clone())
                                    } else if let Some((_, full_url)) = &self.inline_autocomplete {
                                        full_url.clone()
                                    } else {
                                        self.address_input.clone()
                                    };
                                    self.show_suggestions = false;
                                    self.selected_suggestion = None;
                                    self.inline_autocomplete = None;
                                    self.navigate_active(&query, ctx);
                                }

                                // Reader Mode toggle inside URL pill
                                if !active_url.starts_with("samarium://") {
                                    if icon_button(ui, "📖", 13.0, p, active_reader, "Toggle Reader Mode (Alt+R)").clicked() {
                                        self.tabs[self.active_tab].reader_mode = !active_reader;
                                    }
                                }

                                if self.settings.adblock_enabled && !active_url.starts_with("samarium://") {
                                    let shield_txt = if active_blocked > 0 {
                                        format!("🛡 {active_blocked}")
                                    } else {
                                        "🛡".to_string()
                                    };
                                    if ui
                                        .add(
                                            egui::Label::new(
                                                RichText::new(shield_txt).size(11.5).color(p.success),
                                            )
                                            .sense(Sense::click()),
                                        )
                                        .on_hover_text(format!(
                                            "Ad & Tracker Shield ({} blocked on page, {} total)",
                                            active_blocked, self.total_blocked
                                        ))
                                        .clicked()
                                    {
                                        self.show_site_popover = !self.show_site_popover;
                                    }
                                }

                                if !active_url.starts_with("samarium://") {
                                    let is_bm = self
                                        .storage
                                        .as_ref()
                                        .and_then(|s| s.is_bookmarked(&active_url).ok())
                                        .unwrap_or(false);
                                    let star = if is_bm { "★" } else { "☆" };
                                    if icon_button(ui, star, 14.0, p, is_bm, "Bookmark this page").clicked() {
                                        if let Some(store) = &self.storage {
                                            if is_bm {
                                                let _ = store.remove_bookmark(&active_url);
                                            } else {
                                                let _ = store.add_bookmark(&active_url, &active_title, "General");
                                            }
                                        }
                                    }
                                }
                            });
                        });
                    self.address_bar_rect = pill_resp.response.rect;

                    ui.add_space(4.0);

                    // Dual-Mode Engine Toggle (Rust Engine <-> WebView2)
                    let mode_label = if active_wv2 { "⚡ WebView2" } else { "🦀 Rust" };
                    if pill_chip(ui, mode_label, p, active_wv2)
                        .on_hover_text("Switch active tab between Custom Rust Engine and WebView2 (for YouTube/SPAs)")
                        .clicked()
                    {
                        self.toggle_active_engine_mode(ctx);
                    }

                    // Split-Screen
                    if icon_button(ui, "◫", 14.0, p, self.split_tab.is_some(), "Split-Screen (Ctrl+\\)").clicked() {
                        self.toggle_split_screen(ctx);
                    }
                    // Screenshot
                    if icon_button(ui, "📷", 13.5, p, false, "Screenshot Window (Ctrl+Shift+S)").clicked() {
                        self.take_screenshot(ctx);
                    }
                    // DevTools
                    if icon_button(ui, "{}", 12.5, p, self.devtools.open, "DevTools (F12)").clicked() {
                        self.devtools.open = !self.devtools.open;
                    }
                    // Gemini AI / Productivity Drawer
                    let gemini_active = self.right_panel.open && self.right_panel.active_tab == RightPanelTab::Gemini;
                    if pill_chip(ui, "✦ Gemini", p, gemini_active)
                        .on_hover_text("Toggle Gemini AI, Notes & Vault Sidebar")
                        .clicked()
                    {
                        if self.right_panel.open && self.right_panel.active_tab == RightPanelTab::Gemini {
                            self.right_panel.open = false;
                        } else {
                            self.right_panel.open = true;
                            self.right_panel.active_tab = RightPanelTab::Gemini;
                        }
                    }
                    // Private Tab
                    if icon_button(ui, "🕵", 13.5, p, false, "New Private Tab (Ctrl+Shift+N)").clicked() {
                        self.open_new_tab("samarium://newtab".to_string(), true, ctx);
                    }
                    // Theme cycler
                    if icon_button(
                        ui,
                        if self.settings.theme.is_dark() { "☀" } else { "☾" },
                        14.0,
                        p,
                        false,
                        &format!("Theme: {} (click to cycle)", self.settings.theme.name()),
                    )
                    .clicked()
                    {
                        self.cycle_theme(ctx);
                    }
                    // Settings
                    if icon_button(ui, "⚙", 14.0, p, false, "Settings").clicked() {
                        self.open_new_tab("samarium://settings".to_string(), false, ctx);
                    }
                });
            });
    }

    fn cycle_theme(&mut self, ctx: &egui::Context) {
        let all = ThemePreset::all();
        let pos = all.iter().position(|&t| t == self.settings.theme).unwrap_or(0);
        self.settings.theme = all[(pos + 1) % all.len()];
        self.persist_settings(ctx);
    }

    fn render_left_sidebar(&mut self, ctx: &egui::Context) {
        if self.settings.tab_position != TabPosition::Left {
            self.sidebar_anim_w = 0.0;
            return;
        }
        let p = self.palette();
        let screen = ctx.screen_rect();
        let overlay_h = (screen.height() - 44.0).max(200.0);

        if self.settings.sidebar_auto_collapse {
            let hover_zone_w = self.sidebar_anim_w.max(52.0);
            let pointer_in = ctx
                .input(|i| i.pointer.hover_pos())
                .map(|pt| pt.x <= hover_zone_w + 4.0 && pt.y >= 44.0)
                .unwrap_or(false);
            let keep_open = self
                .sidebar_keep_open_until
                .is_some_and(|until| Instant::now() < until);
            if !keep_open {
                self.sidebar_keep_open_until = None;
            }
            self.sidebar_hovered =
                pointer_in || keep_open || self.tab_context_menu.is_some() || self.adding_workspace;

            // Smooth 240ms eased slide + train-track animation (52px <-> 234px)
            let raw_t = ctx.animate_bool_with_time(
                egui::Id::new("samarium_sidebar_slide_anim"),
                self.sidebar_hovered,
                0.24,
            );
            let anim_t = raw_t * raw_t * (3.0 - 2.0 * raw_t);
            self.sidebar_anim_w = 52.0 + (234.0 - 52.0) * anim_t;

            // Fixed 52px docked rail reserves permanent space so the webpage NEVER reflows
            egui::SidePanel::left("left_tab_sidebar")
                .resizable(false)
                .exact_width(52.0)
                .frame(Frame::new().fill(p.shell_bg))
                .show(ctx, |_ui| {});

            // Single continuous animated drawer painted from 52px -> 234px with zero jump
            let overlay_w = self.sidebar_anim_w;
            egui::Area::new(egui::Id::new("left_sidebar_slide_overlay"))
                .fixed_pos(Pos2::new(0.0, 44.0))
                .order(egui::Order::Foreground)
                .show(ctx, |ui| {
                    let drawer_rect = Rect::from_min_size(
                        Pos2::new(0.0, 44.0),
                        Vec2::new(overlay_w, overlay_h),
                    );
                    ui.set_clip_rect(drawer_rect);
                    ui.painter().rect_filled(drawer_rect, CornerRadius::ZERO, p.shell_bg);
                    ui.painter().line_segment(
                        [
                            Pos2::new(drawer_rect.max.x - 0.5, drawer_rect.min.y),
                            Pos2::new(drawer_rect.max.x - 0.5, drawer_rect.max.y),
                        ],
                        Stroke::new(1.0_f32, p.border),
                    );
                    self.render_unified_sidebar(ui, ctx, anim_t, drawer_rect);
                });
            return;
        }

        // Locked-open docked sidebar mode
        self.sidebar_hovered = true;
        self.sidebar_anim_w = 234.0;
        egui::SidePanel::left("left_tab_sidebar")
            .resizable(false)
            .exact_width(234.0)
            .frame(Frame::new().fill(p.shell_bg))
            .show(ctx, |ui| {
                let drawer_rect = ui.max_rect();
                self.render_unified_sidebar(ui, ctx, 1.0, drawer_rect);
            });
    }

    fn render_unified_sidebar(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        anim_t: f32,
        drawer_rect: Rect,
    ) {
        let p = self.palette();
        let mut select_idx = None;
        let mut close_idx = None;
        let mut mute_idx = None;
        let mut swap_tabs: Option<(usize, usize)> = None;
        let mut hovered_tab_preview: Option<(usize, f32)> = None;
        let mut open_new_tab_clicked = false;
        let mut switch_ws: Option<String> = None;

        // Allocate the full drawer rect so child layouts stay pinned cleanly
        ui.set_min_size(drawer_rect.size());

        let tab_area_top = drawer_rect.min.y + 6.0;
        let tab_area_h = (drawer_rect.height() - 144.0).max(80.0);
        let tab_area_rect = Rect::from_min_size(
            Pos2::new(drawer_rect.min.x, tab_area_top),
            Vec2::new(drawer_rect.width(), tab_area_h),
        );

        // 1. Locked-height Tab List (collapsed 34x34 tile -> expanded 216x34 card, exact same Y!)
        let mut tab_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(tab_area_rect)
                .layout(Layout::top_down(Align::LEFT)),
        );
        tab_ui.set_clip_rect(tab_area_rect);
        tab_ui.spacing_mut().item_spacing = Vec2::new(0.0, 5.0);

        let tile_left = drawer_rect.min.x + 9.0;
        let tile_w = 34.0 + (216.0 - 34.0) * anim_t;
        let text_alpha = ((anim_t - 0.16) / 0.84).clamp(0.0, 1.0);

        ScrollArea::vertical()
            .id_salt("unified_tabs_scroll")
            .max_height(tab_area_h)
            .show(&mut tab_ui, |ui| {
                // Show pinned tabs first, then regular tabs, all using identical 34px row height
                let ordered_indices: Vec<usize> = self
                    .tabs
                    .iter()
                    .enumerate()
                    .filter(|(_, t)| t.workspace_id == self.active_workspace_id && t.pinned)
                    .map(|(i, _)| i)
                    .chain(
                        self.tabs
                            .iter()
                            .enumerate()
                            .filter(|(_, t)| t.workspace_id == self.active_workspace_id && !t.pinned)
                            .map(|(i, _)| i),
                    )
                    .collect();

                for idx in ordered_indices {
                    let tab = &self.tabs[idx];
                    let active = idx == self.active_tab;
                    let in_split = self.split_tab == Some(idx);

                    let (row_alloc, _) =
                        ui.allocate_exact_size(Vec2::new(drawer_rect.width(), 34.0), Sense::hover());
                    let tile_rect = Rect::from_min_size(
                        Pos2::new(tile_left, row_alloc.min.y),
                        Vec2::new(tile_w, 34.0),
                    );
                    let row_resp = ui.interact(
                        tile_rect,
                        ui.id().with(("tab_row", tab.id)),
                        Sense::click_and_drag(),
                    );
                    if row_resp.drag_started() {
                        self.dragging_tab = Some(idx);
                    }
                    if let Some(drag_src) = self.dragging_tab {
                        if drag_src != idx && row_resp.hovered() && ui.input(|i| i.pointer.primary_down()) {
                            swap_tabs = Some((drag_src, idx));
                        }
                    }

                    let close_rect = Rect::from_center_size(
                        Pos2::new(tile_rect.max.x - 16.0, tile_rect.center().y),
                        Vec2::new(20.0, 20.0),
                    );
                    let mute_rect = Rect::from_center_size(
                        Pos2::new(tile_rect.max.x - 38.0, tile_rect.center().y),
                        Vec2::new(20.0, 20.0),
                    );
                    let show_audio_btn = anim_t > 0.65 && (tab.audio_playing || tab.muted);
                    let mute_hovered = show_audio_btn
                        && row_resp
                            .hover_pos()
                            .map(|pt| mute_rect.contains(pt))
                            .unwrap_or(false);
                    let close_hovered = anim_t > 0.65
                        && row_resp
                            .hover_pos()
                            .map(|pt| close_rect.contains(pt))
                            .unwrap_or(false);

                    let fill = if active {
                        p.surface_active
                    } else if row_resp.hovered() {
                        p.surface_hover
                    } else {
                        p.surface
                    };

                    ui.painter().rect_filled(tile_rect, CornerRadius::same(8), fill);
                    ui.painter().rect_stroke(
                        tile_rect,
                        CornerRadius::same(8),
                        Stroke::new(1.0_f32, p.border),
                        StrokeKind::Inside,
                    );

                    // Active / split indicator bar locked to the left edge
                    if active || in_split {
                        let bar_col = if tab.is_private {
                            p.private_accent
                        } else if active {
                            Color32::WHITE
                        } else {
                            p.success
                        };
                        let bar = Rect::from_min_size(
                            Pos2::new(drawer_rect.min.x + 2.0, tile_rect.min.y + 7.0),
                            Vec2::new(2.0, tile_rect.height() - 14.0),
                        );
                        ui.painter().rect_filled(bar, CornerRadius::same(1), bar_col);
                    }

                    // Favicon locked at exact center of the 52px rail (x = +26.0, same Y always)
                    let badge_center = Pos2::new(drawer_rect.min.x + 26.0, tile_rect.center().y);
                    let domain = domain_from_url(&tab.url);
                    if !tab.url.starts_with("samarium://") {
                        if let Some(tex) = self.favicons.get(&domain) {
                            let img_rect =
                                Rect::from_center_size(badge_center, Vec2::new(18.0, 18.0));
                            ui.painter().image(
                                tex.id(),
                                img_rect,
                                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                                Color32::WHITE,
                            );
                        } else {
                            let (ch, col) =
                                site_badge(&tab.url, &tab.title, tab.is_private, p.accent);
                            ui.painter().circle_filled(badge_center, 9.5, col);
                            ui.painter().text(
                                badge_center,
                                egui::Align2::CENTER_CENTER,
                                ch,
                                FontId::proportional(10.5),
                                Color32::WHITE,
                            );
                        }
                    } else {
                        let (ch, col) =
                            site_badge(&tab.url, &tab.title, tab.is_private, p.accent);
                        ui.painter().circle_filled(badge_center, 9.5, col);
                        ui.painter().text(
                            badge_center,
                            egui::Align2::CENTER_CENTER,
                            ch,
                            FontId::proportional(10.5),
                            Color32::WHITE,
                        );
                    }

                    if tab.pinned {
                        ui.painter().circle_filled(
                            Pos2::new(badge_center.x + 9.0, badge_center.y - 9.0),
                            2.5,
                            p.accent,
                        );
                    }

                    // Tab title + optional group tag fades in cleanly to the right of the locked favicon
                    if text_alpha > 0.01 {
                        let prefix = if tab.is_hibernated() {
                            "· ".to_string()
                        } else if let Some(grp) = &tab.group {
                            format!("[{grp}] ")
                        } else {
                            String::new()
                        };
                        let max_chars = if show_audio_btn { 15 } else { 19 };
                        let title = truncate(&format!("{prefix}{}", tab.title), max_chars);
                        let base_col = if active { p.text } else { p.text_muted };
                        let col = Color32::from_rgba_unmultiplied(
                            base_col.r(),
                            base_col.g(),
                            base_col.b(),
                            (base_col.a() as f32 * text_alpha) as u8,
                        );
                        ui.painter().text(
                            Pos2::new(drawer_rect.min.x + 48.0, tile_rect.center().y),
                            egui::Align2::LEFT_CENTER,
                            title,
                            FontId::proportional(12.5),
                            col,
                        );
                    }

                    // Live Audio / 1-Click Mute badge (#4)
                    if show_audio_btn {
                        if mute_hovered {
                            ui.painter().rect_filled(mute_rect, CornerRadius::same(5), p.border);
                        }
                        let audio_glyph = if tab.muted { "🔇" } else { "🔊" };
                        ui.painter().text(
                            mute_rect.center(),
                            egui::Align2::CENTER_CENTER,
                            audio_glyph,
                            FontId::proportional(11.5),
                            if tab.muted { p.text_muted } else { p.success },
                        );
                    }

                    // Close button on expanded hover/active
                    if anim_t > 0.65 && (row_resp.hovered() || active) {
                        let close_alpha = ((anim_t - 0.65) / 0.35).clamp(0.0, 1.0);
                        if close_hovered {
                            ui.painter().rect_filled(close_rect, CornerRadius::same(5), p.border);
                        }
                        let base_col = if close_hovered { p.text } else { p.text_muted };
                        let col = Color32::from_rgba_unmultiplied(
                            base_col.r(),
                            base_col.g(),
                            base_col.b(),
                            (base_col.a() as f32 * close_alpha) as u8,
                        );
                        ui.painter().text(
                            close_rect.center(),
                            egui::Align2::CENTER_CENTER,
                            "×",
                            FontId::proportional(13.0),
                            col,
                        );
                    }

                    if row_resp.hovered() {
                        ctx.set_cursor_icon(CursorIcon::PointingHand);
                        if anim_t > 0.85 && self.dragging_tab.is_none() {
                            hovered_tab_preview = Some((idx, tile_rect.max.y));
                        }
                    }
                    if row_resp.clicked() {
                        if close_hovered {
                            close_idx = Some(idx);
                        } else if mute_hovered {
                            mute_idx = Some(idx);
                        } else {
                            select_idx = Some(idx);
                        }
                    }
                    if row_resp.middle_clicked() {
                        close_idx = Some(idx);
                    }
                    if row_resp.secondary_clicked() {
                        let pos = row_resp.interact_pointer_pos().unwrap_or(tile_rect.center());
                        self.tab_context_menu = Some((
                            idx,
                            Pos2::new(pos.x.clamp(12.0, 234.0 - 176.0), pos.y),
                        ));
                    }
                }

                // "+ New Tab" pill directly below the last tab (fades in smoothly when expanded)
                if anim_t > 0.25 {
                    let nt_alpha = ((anim_t - 0.25) / 0.75).clamp(0.0, 1.0);
                    let (nt_alloc, _) =
                        ui.allocate_exact_size(Vec2::new(drawer_rect.width(), 34.0), Sense::hover());
                    let nt_rect = Rect::from_min_size(
                        Pos2::new(tile_left, nt_alloc.min.y),
                        Vec2::new(tile_w, 34.0),
                    );
                    let nt_resp =
                        ui.interact(nt_rect, ui.id().with("sidebar_new_tab"), Sense::click());
                    let bg_base = if nt_resp.hovered() { p.surface_hover } else { p.surface };
                    let nt_bg = Color32::from_rgba_unmultiplied(
                        bg_base.r(),
                        bg_base.g(),
                        bg_base.b(),
                        (bg_base.a() as f32 * nt_alpha) as u8,
                    );
                    let nt_border = Color32::from_rgba_unmultiplied(
                        p.border.r(),
                        p.border.g(),
                        p.border.b(),
                        (p.border.a() as f32 * nt_alpha) as u8,
                    );
                    let nt_text = Color32::from_rgba_unmultiplied(
                        p.text.r(),
                        p.text.g(),
                        p.text.b(),
                        (p.text.a() as f32 * nt_alpha) as u8,
                    );
                    let nt_muted = Color32::from_rgba_unmultiplied(
                        p.text_muted.r(),
                        p.text_muted.g(),
                        p.text_muted.b(),
                        (p.text_muted.a() as f32 * nt_alpha) as u8,
                    );
                    ui.painter().rect_filled(nt_rect, CornerRadius::same(8), nt_bg);
                    ui.painter().rect_stroke(
                        nt_rect,
                        CornerRadius::same(8),
                        Stroke::new(1.0_f32, nt_border),
                        StrokeKind::Inside,
                    );
                    ui.painter().text(
                        Pos2::new(nt_rect.min.x + 12.0, nt_rect.center().y),
                        egui::Align2::LEFT_CENTER,
                        "+   New Tab",
                        FontId::proportional(12.5),
                        nt_text,
                    );
                    ui.painter().text(
                        Pos2::new(nt_rect.max.x - 10.0, nt_rect.center().y),
                        egui::Align2::RIGHT_CENTER,
                        "Ctrl+T",
                        FontId::proportional(10.5),
                        nt_muted,
                    );
                    if nt_resp.hovered() {
                        ctx.set_cursor_icon(CursorIcon::PointingHand);
                    }
                    if nt_resp.clicked() {
                        open_new_tab_clicked = true;
                    }
                }
            });

        if ui.input(|i| !i.pointer.primary_down()) {
            self.dragging_tab = None;
        }
        if let Some((a, b)) = swap_tabs {
            if a < self.tabs.len() && b < self.tabs.len() {
                self.tabs.swap(a, b);
                if self.active_tab == a {
                    self.active_tab = b;
                } else if self.active_tab == b {
                    self.active_tab = a;
                }
                self.dragging_tab = Some(b);
                self.persist_session();
            }
        }
        if let Some(i) = mute_idx {
            let toggled = self.tabs.get_mut(i).map(|tab| {
                tab.muted = !tab.muted;
                (tab.id, tab.muted)
            });
            if let Some((tid, muted)) = toggled {
                self.webview_host.set_muted(tid, muted);
                self.show_toast(if muted { "Tab muted" } else { "Tab unmuted" });
            }
        }
        // Sidebar-clamped Tab Preview Hover Card (#10)
        if let Some((h_idx, y_bottom)) = hovered_tab_preview {
            if let Some(tab) = self.tabs.get(h_idx) {
                let card_w = drawer_rect.width() - 18.0;
                let card_h = 46.0;
                let card_y = (y_bottom + 4.0).min(drawer_rect.max.y - 126.0 - card_h);
                let card_rect = Rect::from_min_size(
                    Pos2::new(drawer_rect.min.x + 9.0, card_y),
                    Vec2::new(card_w, card_h),
                );
                ui.painter().rect_filled(card_rect, CornerRadius::same(8), p.sidebar_bg);
                ui.painter().rect_stroke(
                    card_rect,
                    CornerRadius::same(8),
                    Stroke::new(1.0_f32, p.border),
                    StrokeKind::Inside,
                );
                ui.painter().text(
                    Pos2::new(card_rect.min.x + 8.0, card_rect.min.y + 14.0),
                    egui::Align2::LEFT_CENTER,
                    truncate(&tab.title, 28),
                    FontId::proportional(11.5),
                    p.text,
                );
                let meta = format!(
                    "{} • {}",
                    truncate(&domain_from_url(&tab.url), 18),
                    if tab.is_hibernated() {
                        "Sleeping"
                    } else if tab.use_webview2 {
                        "WebView2"
                    } else {
                        "Rust"
                    }
                );
                ui.painter().text(
                    Pos2::new(card_rect.min.x + 8.0, card_rect.min.y + 32.0),
                    egui::Align2::LEFT_CENTER,
                    meta,
                    FontId::proportional(10.0),
                    p.text_muted,
                );
            }
        }
        if open_new_tab_clicked {
            self.open_new_tab("samarium://newtab".to_string(), false, ctx);
        }
        if let Some(i) = select_idx {
            self.select_tab(i, ctx);
        }
        if let Some(i) = close_idx {
            // Keep the sliding left sidebar open after closing a tab so it never snaps shut
            self.sidebar_keep_open_until = Some(Instant::now() + std::time::Duration::from_millis(750));
            self.sidebar_hovered = true;
            self.close_tab(i);
            if self.tabs.get(self.active_tab).is_some_and(|t| t.is_hibernated()) {
                self.select_tab(self.active_tab, ctx);
            }
            ctx.request_repaint();
        }

        // 2. Workspaces Strip (Personal, Work, +) with clean breathing room above the bottom dock
        let dock_y = drawer_rect.max.y - 24.0;
        if anim_t > 0.35 {
            let ws_rect = Rect::from_min_max(
                Pos2::new(drawer_rect.min.x + 10.0, dock_y - 74.0),
                Pos2::new(drawer_rect.max.x - 8.0, dock_y - 34.0),
            );
            let mut ws_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(ws_rect)
                    .layout(Layout::bottom_up(Align::LEFT)),
            );
            ws_ui.set_clip_rect(drawer_rect);

            if self.adding_workspace {
                ws_ui.horizontal(|ui| {
                    let resp = ui.add(
                        TextEdit::singleline(&mut self.new_workspace_name)
                            .hint_text("Workspace…")
                            .desired_width(126.0),
                    );
                    if (resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)))
                        || pill_chip(ui, "Add", p, true).clicked()
                    {
                        let name = self.new_workspace_name.trim().to_string();
                        if !name.is_empty() {
                            let id = format!("ws_{}", self.workspaces.len() + 1);
                            let colors =
                                [[14, 165, 233], [249, 115, 22], [236, 72, 153], [168, 85, 247]];
                            let rgb = colors[self.workspaces.len() % colors.len()];
                            self.workspaces.push(Workspace {
                                id: id.clone(),
                                name,
                                color_rgb: rgb,
                            });
                            self.new_workspace_name.clear();
                            self.adding_workspace = false;
                            switch_ws = Some(id);
                        }
                    }
                });
            } else {
                ws_ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(5.0, 4.0);
                    for ws in &self.workspaces {
                        let is_active = ws.id == self.active_workspace_id;
                        let ws_color =
                            Color32::from_rgb(ws.color_rgb[0], ws.color_rgb[1], ws.color_rgb[2]);
                        let fill = if is_active {
                            Color32::from_rgba_unmultiplied(
                                ws_color.r(),
                                ws_color.g(),
                                ws_color.b(),
                                44,
                            )
                        } else {
                            p.surface
                        };
                        let stroke = if is_active {
                            Stroke::new(1.0_f32, ws_color)
                        } else {
                            Stroke::new(1.0_f32, p.border)
                        };
                        Frame::new()
                            .fill(fill)
                            .stroke(stroke)
                            .corner_radius(CornerRadius::same(7))
                            .inner_margin(Margin::symmetric(10, 4))
                            .show(ui, |ui| {
                                if ui
                                    .add(
                                        egui::Label::new(
                                            RichText::new(&ws.name)
                                                .size(11.5)
                                                .color(if is_active { p.text } else { p.text_muted }),
                                        )
                                        .sense(Sense::click()),
                                    )
                                    .clicked()
                                {
                                    switch_ws = Some(ws.id.clone());
                                }
                            });
                    }
                    if icon_button(ui, "+", 13.5, p, self.adding_workspace, "New Workspace")
                        .clicked()
                    {
                        self.adding_workspace = !self.adding_workspace;
                    }
                });
            }
        }

        // 3. Bottom Dock — L-Curve "Train Track" Animation (vertical stack -> 90° curve -> horizontal row)
        let x0 = drawer_rect.min.x + 26.0;
        let y0 = dock_y;
        let curve_r = 14.0_f32;
        let arc_len = std::f32::consts::FRAC_PI_2 * curve_r;
        let step = 42.0_f32;
        let total_travel = 2.0 * step + arc_len;

        // Subtle horizontal dock pill background fades in as the train arrives horizontally
        if anim_t > 0.30 {
            let bg_a = ((anim_t - 0.30) / 0.70).clamp(0.0, 1.0);
            let pill_rect = Rect::from_min_max(
                Pos2::new(drawer_rect.min.x + 10.0, y0 - 16.0),
                Pos2::new(drawer_rect.max.x - 8.0, y0 + 16.0),
            );
            ui.painter().rect_filled(
                pill_rect,
                CornerRadius::same(9),
                Color32::from_rgba_unmultiplied(
                    p.sidebar_bg.r(),
                    p.sidebar_bg.g(),
                    p.sidebar_bg.b(),
                    (p.sidebar_bg.a() as f32 * bg_a) as u8,
                ),
            );
            ui.painter().rect_stroke(
                pill_rect,
                CornerRadius::same(9),
                Stroke::new(
                    1.0_f32,
                    Color32::from_rgba_unmultiplied(
                        p.border.r(),
                        p.border.g(),
                        p.border.b(),
                        (p.border.a() as f32 * bg_a) as u8,
                    ),
                ),
                StrokeKind::Inside,
            );
        }

        // Helper closure to paint an interactive dock icon at any (x, y) center along the track
        // and capture a sidebar-clamped tooltip so WebView2 never clips it!
        let mut hovered_dock_tip: Option<(Pos2, &'static str)> = None;
        let mut dock_icon_at = |ui: &mut egui::Ui,
                                id_salt: &str,
                                center: Pos2,
                                glyph: &str,
                                size: f32,
                                alpha: f32,
                                tooltip: &'static str|
         -> bool {
            let rect = Rect::from_center_size(center, Vec2::new(28.0, 28.0));
            let resp = ui.interact(rect, ui.id().with(id_salt), Sense::click());
            if resp.hovered() {
                ui.painter().rect_filled(
                    rect,
                    CornerRadius::same(7),
                    Color32::from_rgba_unmultiplied(
                        p.surface_hover.r(),
                        p.surface_hover.g(),
                        p.surface_hover.b(),
                        (p.surface_hover.a() as f32 * alpha) as u8,
                    ),
                );
                ctx.set_cursor_icon(CursorIcon::PointingHand);
                if anim_t > 0.65 {
                    hovered_dock_tip = Some((center, tooltip));
                }
            }
            let base_col = if resp.hovered() { p.text } else { p.text_muted };
            let col = Color32::from_rgba_unmultiplied(
                base_col.r(),
                base_col.g(),
                base_col.b(),
                (base_col.a() as f32 * alpha) as u8,
            );
            ui.painter().text(
                center,
                egui::Align2::CENTER_CENTER,
                glyph,
                FontId::proportional(size),
                col,
            );
            resp.clicked()
        };

        // Train Car 0 (lead): 👤 Profile / Command Palette — moves around the corner first!
        let pos_profile = l_track_pos(-arc_len + anim_t * total_travel, x0, y0, curve_r);
        if dock_icon_at(
            ui,
            "dock_profile",
            pos_profile,
            "👤",
            13.5,
            1.0,
            "Command Palette (Ctrl+K)",
        ) {
            self.show_command_palette = true;
            self.palette_query.clear();
            self.palette_selected = 0;
        }

        // Train Car 1 (middle): ★ Bookmarks — follows Car 0's exact path around the corner
        let pos_bookmarks = l_track_pos(-arc_len - step + anim_t * total_travel, x0, y0, curve_r);
        if dock_icon_at(
            ui,
            "dock_bookmarks",
            pos_bookmarks,
            "★",
            13.5,
            1.0,
            "Bookmarks (Ctrl+B)",
        ) {
            self.open_new_tab("samarium://bookmarks".to_string(), false, ctx);
        }

        // Train Car 2 (tail): + New Tab — follows Car 1's exact path around the corner
        let pos_newtab =
            l_track_pos(-arc_len - 2.0 * step + anim_t * total_travel, x0, y0, curve_r);
        if dock_icon_at(
            ui,
            "dock_newtab",
            pos_newtab,
            "+",
            16.0,
            1.0,
            "New Tab (Ctrl+T)",
        ) {
            self.open_new_tab("samarium://newtab".to_string(), false, ctx);
        }

        // History quick-dock icon fades in cleanly to the right once expanded
        if anim_t > 0.45 {
            let extra_a = ((anim_t - 0.45) / 0.55).clamp(0.0, 1.0);
            let base_x = x0 + curve_r + 2.0 * step;
            if dock_icon_at(
                ui,
                "dock_history",
                Pos2::new(base_x + step, y0),
                "🕒",
                13.0,
                extra_a,
                "History (Ctrl+H)",
            ) {
                self.open_new_tab("samarium://history".to_string(), false, ctx);
            }
        }

        // Paint dock tooltip strictly clamped inside the sidebar so WebView2 never clips it
        if let Some((anchor, tip)) = hovered_dock_tip {
            let galley = ui
                .painter()
                .layout_no_wrap(tip.to_string(), FontId::proportional(11.5), p.text);
            let tip_w = galley.size().x + 16.0;
            let tip_h = galley.size().y + 10.0;
            let min_x = drawer_rect.min.x + 8.0;
            let max_x = (drawer_rect.max.x - tip_w - 8.0).max(min_x);
            let tip_x = (anchor.x - tip_w * 0.5).clamp(min_x, max_x);
            let tip_y = y0 - 20.0 - tip_h;
            let tip_rect = Rect::from_min_size(Pos2::new(tip_x, tip_y), Vec2::new(tip_w, tip_h));
            ui.painter().rect_filled(tip_rect, CornerRadius::same(7), p.surface);
            ui.painter().rect_stroke(
                tip_rect,
                CornerRadius::same(7),
                Stroke::new(1.0_f32, p.border),
                StrokeKind::Inside,
            );
            ui.painter().galley(
                Pos2::new(tip_rect.min.x + 8.0, tip_rect.min.y + 5.0),
                galley,
                p.text,
            );
        }

        if let Some(ws_id) = switch_ws {
            self.switch_workspace(&ws_id, ctx);
        }
    }

    fn render_content(&mut self, ctx: &egui::Context) {
        self.hovered_link = None;
        let mut pending_nav: Option<(usize, String, bool)> = None;
        let mut focus_pane: Option<usize> = None;
        let mut close_split = false;
        let p = self.palette();

        egui::CentralPanel::default()
            .frame(Frame::new().fill(p.shell_bg).inner_margin(Margin::ZERO))
            .show(ctx, |ui| {
                if let Some(right_idx) = self
                    .split_tab
                    .filter(|&i| i < self.tabs.len() && i != self.active_tab)
                {
                    let total_w = ui.available_width();
                    let left_w = ((total_w - 8.0) * self.split_ratio)
                        .clamp(240.0, (total_w - 248.0).max(240.0));
                    let right_w = (total_w - left_w - 8.0).max(200.0);
                    let avail_h = ui.available_height();

                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;

                        ui.allocate_ui(Vec2::new(left_w, avail_h), |ui| {
                            if let Some((url, in_new_tab)) =
                                self.render_tab_pane(ui, self.active_tab, true, false, ctx)
                            {
                                pending_nav = Some((self.active_tab, url, in_new_tab));
                            }
                        });

                        let (div_rect, div_resp) =
                            ui.allocate_exact_size(Vec2::new(8.0, avail_h), Sense::drag());
                        if div_resp.hovered() || div_resp.dragged() {
                            ctx.set_cursor_icon(CursorIcon::ResizeHorizontal);
                            ui.painter().rect_filled(
                                Rect::from_center_size(div_rect.center(), Vec2::new(3.0, 48.0)),
                                CornerRadius::same(2),
                                p.accent,
                            );
                        }
                        if div_resp.dragged() {
                            let delta = div_resp.drag_delta().x / total_w.max(1.0);
                            self.split_ratio = (self.split_ratio + delta).clamp(0.25, 0.75);
                        }

                        ui.allocate_ui(Vec2::new(right_w, avail_h), |ui| {
                            ui.vertical(|ui| {
                                Frame::new()
                                    .fill(p.surface)
                                    .stroke(Stroke::new(1.0_f32, p.border))
                                    .corner_radius(CornerRadius::same(8))
                                    .inner_margin(Margin::symmetric(10, 3))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(truncate(&self.tabs[right_idx].title, 34))
                                                    .size(12.0)
                                                    .color(p.text_muted),
                                            );
                                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                                if icon_button(ui, "×", 12.0, p, false, "Close Split Pane").clicked() {
                                                    close_split = true;
                                                }
                                                if icon_button(ui, "⇄", 12.5, p, false, "Focus / Swap Pane").clicked() {
                                                    focus_pane = Some(right_idx);
                                                }
                                            });
                                        });
                                    });
                                ui.add_space(4.0);
                                if let Some((url, in_new_tab)) =
                                    self.render_tab_pane(ui, right_idx, false, true, ctx)
                                {
                                    pending_nav = Some((right_idx, url, in_new_tab));
                                }
                            });
                        });
                    });
                } else if let Some((url, in_new_tab)) =
                    self.render_tab_pane(ui, self.active_tab, true, false, ctx)
                {
                    pending_nav = Some((self.active_tab, url, in_new_tab));
                }
            });

        if close_split {
            self.split_tab = None;
        }
        if let Some(new_active) = focus_pane {
            let old = self.active_tab;
            self.active_tab = new_active;
            self.split_tab = Some(old);
            self.sync_address_bar();
        }
        if let Some((tab_idx, url, in_new_tab)) = pending_nav {
            let target = resolve_input(&url, self.search_engine());
            if in_new_tab {
                let is_private = self
                    .tabs
                    .get(tab_idx)
                    .map(|t| t.is_private)
                    .unwrap_or(false);
                self.open_new_tab(target, is_private, ctx);
            } else {
                self.navigate_tab(tab_idx, target, true, ctx);
            }
        }

        if let Some(link) = &self.hovered_link {
            egui::Area::new(egui::Id::new("link_preview_pill"))
                .anchor(egui::Align2::LEFT_BOTTOM, Vec2::new(16.0, -16.0))
                .show(ctx, |ui| {
                    Frame::new()
                        .fill(Color32::from_rgba_unmultiplied(15, 23, 42, 235))
                        .stroke(Stroke::new(1.0_f32, p.border))
                        .corner_radius(CornerRadius::same(7))
                        .inner_margin(Margin::symmetric(10, 5))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(truncate(link, 90))
                                    .size(11.5)
                                    .color(Color32::from_rgb(226, 232, 240)),
                            );
                        });
                });
        }
    }

    fn render_tab_pane(
        &mut self,
        ui: &mut egui::Ui,
        tab_idx: usize,
        is_primary: bool,
        is_secondary: bool,
        ctx: &egui::Context,
    ) -> Option<(String, bool)> {
        let p = self.palette();
        let mut clicked_nav: Option<(String, bool)> = None;
        let in_split = self.split_tab.is_some();
        let border_col = if is_primary && in_split {
            p.accent
        } else {
            p.border
        };

        Frame::new()
            .fill(p.viewport_bg)
            .stroke(if in_split {
                Stroke::new(1.0_f32, border_col)
            } else {
                Stroke::NONE
            })
            .corner_radius(if in_split {
                CornerRadius::same(8)
            } else {
                CornerRadius::ZERO
            })
            .inner_margin(if in_split {
                Margin::same(1)
            } else {
                Margin::ZERO
            })
            .show(ui, |ui| {
                if is_primary {
                    self.active_viewport_rect = ui.max_rect();
                }
                let url = self.tabs[tab_idx].url.clone();
                if url.starts_with("samarium://") {
                    clicked_nav = self.render_internal_page(ui, &url, ctx).map(|u| (u, false));
                    return;
                }
                if self.tabs[tab_idx].use_webview2 && !self.tabs[tab_idx].reader_mode {
                    ui.centered_and_justified(|ui| {
                        ui.label(
                            RichText::new(format!("⚡ WebView2 active: {}", domain_from_url(&url)))
                                .size(13.0)
                                .color(p.text_muted),
                        );
                    });
                    return;
                }

                let raw_w = ui.available_width();
                let viewport_w = self
                    .devtools
                    .viewport
                    .max_width()
                    .map(|m| m.min(raw_w))
                    .unwrap_or(raw_w);

                let tab = &mut self.tabs[tab_idx];
                let reader_mode = tab.reader_mode;

                match &mut tab.state {
                    PageState::Hibernated => {
                        ui.centered_and_justified(|ui| {
                            ui.vertical_centered(|ui| {
                                ui.add_space(120.0);
                                ui.label(RichText::new("💤  Tab Hibernated").size(18.0).strong().color(p.text));
                                ui.label(RichText::new("Memory freed while inactive.").size(13.0).color(p.text_muted));
                                ui.add_space(12.0);
                                if pill_chip(ui, "Wake Tab", p, true).clicked() {
                                    clicked_nav = Some((tab.url.clone(), false));
                                }
                            });
                        });
                    }
                    PageState::Loading(u) => {
                        ui.centered_and_justified(|ui| {
                            ui.vertical_centered(|ui| {
                                ui.add_space(120.0);
                                ui.spinner();
                                ui.add_space(12.0);
                                ui.label(
                                    RichText::new(format!("Loading {}", domain_from_url(u)))
                                        .size(15.0)
                                        .strong()
                                        .color(p.text),
                                );
                                ui.label(RichText::new(u.as_str()).size(12.0).color(p.text_muted));
                            });
                        });
                    }
                    PageState::Error { url, message } => {
                        ScrollArea::vertical().show(ui, |ui| {
                            ui.add_space(90.0);
                            ui.vertical_centered(|ui| {
                                Frame::new()
                                    .fill(p.surface)
                                    .stroke(Stroke::new(1.0_f32, p.border))
                                    .corner_radius(CornerRadius::same(14))
                                    .inner_margin(Margin::same(28))
                                    .show(ui, |ui| {
                                        ui.set_max_width(540.0);
                                        ui.vertical_centered(|ui| {
                                            ui.label(
                                                RichText::new("Unable to reach this page")
                                                    .size(20.0)
                                                    .strong()
                                                    .color(p.text),
                                            );
                                            ui.add_space(6.0);
                                            ui.label(RichText::new(url.as_str()).size(13.0).color(p.accent));
                                            ui.add_space(14.0);
                                            ui.label(
                                                RichText::new(message.as_str())
                                                    .size(12.5)
                                                    .color(Color32::from_rgb(248, 113, 113)),
                                            );
                                            ui.add_space(18.0);
                                            if pill_chip(ui, "↻  Try Again", p, true).clicked() {
                                                clicked_nav = Some((url.clone(), false));
                                            }
                                        });
                                    });
                            });
                        });
                    }
                    PageState::Ready {
                        doc,
                        styled,
                        cached_layout,
                        textures,
                        form_values,
                    } => {
                        if reader_mode {
                            render_reader_mode(ui, p, &tab.title, &tab.url, doc);
                            return;
                        }

                        let needs_relayout = cached_layout
                            .as_ref()
                            .map(|(w, _)| (*w - viewport_w).abs() > 2.0)
                            .unwrap_or(true);
                        if needs_relayout {
                            let layout = layout_document(doc, styled, viewport_w);
                            *cached_layout = Some((viewport_w, layout));
                        }

                        if let Some((_, layout)) = cached_layout.as_ref() {
                            let salt = format!("page_scroll_{}_{}", tab.id, is_secondary);
                            let mut scroll = ScrollArea::both()
                                .id_salt(salt)
                                .auto_shrink([false, false]);
                            if tab.scroll_offset_y > 0.0 && is_primary {
                                scroll = scroll.vertical_scroll_offset(tab.scroll_offset_y);
                            }
                            let output = scroll.show(ui, |ui| {
                                let interaction =
                                    paint_page(ui, layout, textures, form_values, viewport_w);
                                if let Some(href) = interaction.hovered_link {
                                    self.hovered_link = resolve_url(&tab.url, &href).or(Some(href));
                                }
                                if let Some(href) = interaction.clicked_link {
                                    if let Some(resolved) = resolve_url(&tab.url, &href) {
                                        clicked_nav = Some((resolved, false));
                                    }
                                }
                                if let Some(href) = interaction.middle_clicked_link {
                                    if let Some(resolved) = resolve_url(&tab.url, &href) {
                                        clicked_nav = Some((resolved, true));
                                    }
                                }
                                if let Some(form_url) = interaction.form_submit {
                                    if let Some(resolved) = resolve_url(&tab.url, &form_url) {
                                        clicked_nav = Some((resolved, false));
                                    }
                                }
                            });
                            tab.scroll_offset_y = output.state.offset.y;
                        }
                    }
                    PageState::Internal => {}
                }
            });

        clicked_nav
    }

    fn render_site_popover(&mut self, ctx: &egui::Context) {
        if !self.show_site_popover {
            return;
        }
        let active_url = self.tabs[self.active_tab].url.clone();
        if active_url.starts_with("samarium://") {
            self.show_site_popover = false;
            return;
        }
        let domain = domain_from_url(&active_url);
        let p = self.palette();

        let mut open = self.show_site_popover;
        let mut reload_needed = false;

        egui::Window::new(format!("🛡  {domain}"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .fixed_pos(Pos2::new(300.0, 96.0))
            .frame(
                Frame::new()
                    .fill(p.surface)
                    .stroke(Stroke::new(1.0_f32, p.border))
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(Margin::same(16)),
            )
            .show(ctx, |ui| {
                ui.label(
                    RichText::new(format!(
                        "Blocked {} ads/trackers on this page",
                        self.tabs[self.active_tab].blocked_count
                    ))
                    .size(12.5)
                    .color(p.success),
                );
                ui.add_space(8.0);
                let mut is_paused = self
                    .settings
                    .adblock_allowlist
                    .iter()
                    .any(|d| d.eq_ignore_ascii_case(&domain));
                if ui
                    .checkbox(&mut is_paused, format!("Pause AdBlock on {domain}"))
                    .changed()
                {
                    if is_paused {
                        self.settings.adblock_allowlist.push(domain.clone());
                    } else {
                        self.settings
                            .adblock_allowlist
                            .retain(|d| !d.eq_ignore_ascii_case(&domain));
                    }
                    self.persist_settings(ctx);
                    reload_needed = true;
                }
                ui.add_space(6.0);
                if let Some(store) = &self.storage {
                    let mut perm = store.get_site_permissions(&domain);
                    let mut changed = false;
                    changed |= ui.checkbox(&mut perm.adblock_enabled, "Ad & Tracker Shield for this site").changed();
                    changed |= ui.checkbox(&mut perm.allow_images, "Allow Images").changed();
                    changed |= ui.checkbox(&mut perm.allow_scripts, "Allow Scripts & Plugins").changed();
                    if changed {
                        let _ = store.save_site_permissions(&perm);
                        reload_needed = true;
                    }
                }
            });

        self.show_site_popover = open;
        if reload_needed {
            self.reload_active(ctx);
        }
    }

    fn render_extensions_popover(&mut self, ctx: &egui::Context) {
        if !self.show_extensions_popover {
            return;
        }
        let p = self.palette();
        let screen = ctx.screen_rect();
        let anchor_x = if self.extensions_bar_rect != Rect::NOTHING {
            (self.extensions_bar_rect.max.x - 300.0).clamp(16.0, screen.width() - 316.0)
        } else {
            (screen.width() - 320.0).max(16.0)
        };
        let mut close_pop = false;
        let mut open_manager = false;
        let mut toggle_id: Option<String> = None;

        egui::Area::new(egui::Id::new("samarium_extensions_popover"))
            .fixed_pos(Pos2::new(anchor_x, 48.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                Frame::new()
                    .fill(p.surface)
                    .stroke(Stroke::new(1.0_f32, p.border))
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(Margin::same(14))
                    .show(ui, |ui| {
                        ui.set_width(292.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Extensions").strong().size(13.5).color(p.text));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui
                                    .add(
                                        egui::Label::new(
                                            RichText::new("×").size(14.0).color(p.text_muted),
                                        )
                                        .sense(Sense::click()),
                                    )
                                    .clicked()
                                {
                                    close_pop = true;
                                }
                            });
                        });
                        ui.add_space(6.0);
                        ui.separator();
                        ui.add_space(6.0);

                        if self.plugin_host.plugins.is_empty() {
                            ui.label(
                                RichText::new("No extensions installed yet.")
                                    .size(12.0)
                                    .color(p.text_muted),
                            );
                        } else {
                            for pl in &self.plugin_host.plugins {
                                Frame::new()
                                    .fill(p.sidebar_bg)
                                    .stroke(Stroke::new(1.0_f32, p.border))
                                    .corner_radius(CornerRadius::same(8))
                                    .inner_margin(Margin::symmetric(10, 7))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.vertical(|ui| {
                                                ui.label(
                                                    RichText::new(&pl.name)
                                                        .strong()
                                                        .size(12.5)
                                                        .color(p.text),
                                                );
                                                ui.label(
                                                    RichText::new(truncate(&pl.description, 36))
                                                        .size(10.5)
                                                        .color(p.text_muted),
                                                );
                                            });
                                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                                let lbl = if pl.enabled { "On" } else { "Off" };
                                                if pill_chip(ui, lbl, p, pl.enabled).clicked() {
                                                    toggle_id = Some(pl.id.clone());
                                                }
                                            });
                                        });
                                    });
                                ui.add_space(5.0);
                            }
                        }

                        ui.add_space(6.0);
                        ui.separator();
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new("BUILT-IN EXTENSION STORE (1-CLICK)")
                                .size(10.0)
                                .strong()
                                .color(p.accent),
                        );
                        ui.add_space(4.0);
                        let mut install_catalog_id: Option<String> = None;
                        for item in PluginHost::builtin_catalog() {
                            let installed = self.plugin_host.plugins.iter().any(|x| x.id == item.id);
                            if !installed {
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(&item.name).size(11.5).color(p.text));
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if pill_chip(ui, "+ Install", p, false).clicked() {
                                            install_catalog_id = Some(item.id.clone());
                                        }
                                    });
                                });
                            }
                        }
                        if let Some(cid) = install_catalog_id {
                            if self.plugin_host.install_from_catalog(&cid).is_ok() {
                                self.webview_host.sync_plugins(&self.plugin_host.plugins);
                                self.show_toast("Installed extension!");
                            }
                        }
                        ui.add_space(6.0);
                        if pill_chip(ui, "Manage Extensions & User Scripts →", p, true).clicked() {
                            open_manager = true;
                            close_pop = true;
                        }
                    });
            });

        if let Some(id) = toggle_id {
            self.plugin_host.toggle_plugin(&id);
            self.webview_host.sync_plugins(&self.plugin_host.plugins);
        }
        if open_manager {
            self.open_new_tab("samarium://plugins".to_string(), false, ctx);
        }
        if close_pop || ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.show_extensions_popover = false;
        }
    }

    fn render_mcp_popover(&mut self, ctx: &egui::Context) {
        if !self.show_mcp_popover {
            return;
        }
        let p = self.palette();
        let screen = ctx.screen_rect();
        let anchor_x = if self.address_bar_rect != Rect::NOTHING {
            (self.address_bar_rect.max.x - 370.0).clamp(16.0, screen.width() - 386.0)
        } else {
            (screen.width() - 390.0).max(16.0)
        };
        let port = self.mcp_handle.port;
        let exe_path = std::env::current_exe()
            .map(|pb| pb.to_string_lossy().to_string())
            .unwrap_or_else(|_| "samarium.exe".to_string());
        let claude_cmd = format!("claude mcp add --transport http samarium http://127.0.0.1:{port}/mcp");
        let codex_cmd = format!("codex mcp add samarium -- \"{exe_path}\" --mcp-stdio");
        let json_cfg = format!(
            "{{\n  \"mcpServers\": {{\n    \"samarium\": {{\n      \"command\": \"{}\",\n      \"args\": [\"--mcp-stdio\"]\n    }}\n  }}\n}}",
            exe_path.replace('\\', "\\\\")
        );

        let mut close_pop = false;
        let mut copied_toast: Option<String> = None;

        egui::Area::new(egui::Id::new("samarium_mcp_popover"))
            .fixed_pos(Pos2::new(anchor_x, 48.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                Frame::new()
                    .fill(p.surface)
                    .stroke(Stroke::new(1.0_f32, p.border))
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(Margin::same(14))
                    .show(ui, |ui| {
                        ui.set_width(362.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("●").size(10.0).color(p.success));
                            ui.label(
                                RichText::new("Universal MCP Server")
                                    .strong()
                                    .size(13.5)
                                    .color(p.text),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui
                                    .add(
                                        egui::Label::new(
                                            RichText::new("×").size(14.0).color(p.text_muted),
                                        )
                                        .sense(Sense::click()),
                                    )
                                    .clicked()
                                {
                                    close_pop = true;
                                }
                            });
                        });
                        ui.label(
                            RichText::new(format!(
                                "Connect Claude Code, Codex, Cursor, Windsurf, Claude Desktop & Antigravity\nHTTP: http://127.0.0.1:{port}/mcp  •  Stdio: samarium.exe --mcp-stdio"
                            ))
                            .size(11.0)
                            .color(p.text_muted),
                        );
                        ui.add_space(8.0);
                        ui.separator();
                        ui.add_space(8.0);

                        for (title, snippet) in [
                            ("Claude Code (HTTP)", claude_cmd.as_str()),
                            ("OpenAI Codex CLI (Stdio)", codex_cmd.as_str()),
                            ("Cursor / Claude Desktop / Windsurf JSON", json_cfg.as_str()),
                        ] {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(title).strong().size(11.5).color(p.text));
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if pill_chip(ui, "Copy", p, false).clicked() {
                                        ctx.copy_text(snippet.to_string());
                                        copied_toast = Some(format!("Copied {title} command"));
                                    }
                                });
                            });
                            Frame::new()
                                .fill(p.sidebar_bg)
                                .stroke(Stroke::new(1.0_f32, p.border))
                                .corner_radius(CornerRadius::same(6))
                                .inner_margin(Margin::symmetric(8, 5))
                                .show(ui, |ui| {
                                    ui.label(
                                        RichText::new(snippet)
                                            .font(FontId::monospace(10.0))
                                            .color(p.text_muted),
                                    );
                                });
                            ui.add_space(6.0);
                        }
                    });
            });

        if let Some(msg) = copied_toast {
            self.show_toast(msg);
        }
        if close_pop || ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.show_mcp_popover = false;
        }
    }

    fn render_find_bar(&mut self, ctx: &egui::Context) {
        if !self.show_find_bar {
            return;
        }
        let p = self.palette();
        let mut close_find = false;
        let mut trigger_find: Option<bool> = None;

        egui::TopBottomPanel::top("samarium_find_bar")
            .exact_height(36.0)
            .frame(
                Frame::new()
                    .fill(p.sidebar_bg)
                    .stroke(Stroke::new(1.0_f32, p.border))
                    .inner_margin(Margin::symmetric(14, 4)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.label(RichText::new("Find:").size(12.0).strong().color(p.text_muted));
                    let resp = ui.add(
                        TextEdit::singleline(&mut self.find_query)
                            .desired_width(240.0)
                            .hint_text("Search on this page…"),
                    );
                    if resp.changed() {
                        trigger_find = Some(false);
                    }
                    if resp.has_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                        let back = ui.input(|i| i.modifiers.shift);
                        trigger_find = Some(back);
                    }
                    if !self.find_query.is_empty() {
                        ui.label(
                            RichText::new(format!("{} matches", self.find_count))
                                .size(11.5)
                                .color(p.text_muted),
                        );
                    }
                    if pill_chip(ui, "↑ Prev", p, false).clicked() {
                        trigger_find = Some(true);
                    }
                    if pill_chip(ui, "↓ Next", p, false).clicked() {
                        trigger_find = Some(false);
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if icon_button(ui, "×", 13.0, p, false, "Close Find Bar (Esc)").clicked() {
                            close_find = true;
                        }
                    });
                });
            });

        if let Some(backwards) = trigger_find {
            let tid = self.tabs[self.active_tab].id;
            let q = self.find_query.clone();
            self.webview_host.find_in_page(tid, &q, backwards);
        }
        if close_find || ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.show_find_bar = false;
        }
    }

    fn render_downloads_popover(&mut self, ctx: &egui::Context) {
        if !self.show_downloads_popover {
            return;
        }
        let p = self.palette();
        let screen = ctx.screen_rect();
        let anchor_x = if self.downloads_btn_rect != Rect::NOTHING {
            (self.downloads_btn_rect.max.x - 310.0).clamp(16.0, screen.width() - 326.0)
        } else {
            (screen.width() - 330.0).max(16.0)
        };
        let mut close_pop = false;
        let mut open_all = false;

        egui::Area::new(egui::Id::new("samarium_downloads_popover"))
            .fixed_pos(Pos2::new(anchor_x, 48.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                Frame::new()
                    .fill(p.surface)
                    .stroke(Stroke::new(1.0_f32, p.border))
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(Margin::same(14))
                    .show(ui, |ui| {
                        ui.set_width(304.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Recent Downloads").strong().size(13.5).color(p.text));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui
                                    .add(egui::Label::new(RichText::new("×").size(14.0).color(p.text_muted)).sense(Sense::click()))
                                    .clicked()
                                {
                                    close_pop = true;
                                }
                            });
                        });
                        ui.add_space(6.0);
                        ui.separator();
                        ui.add_space(6.0);

                        let dls = self
                            .storage
                            .as_ref()
                            .and_then(|s| s.list_downloads().ok())
                            .unwrap_or_default();
                        if dls.is_empty() {
                            ui.label(RichText::new("No downloads yet.").size(12.0).color(p.text_muted));
                        } else {
                            for dl in dls.iter().take(5) {
                                Frame::new()
                                    .fill(p.sidebar_bg)
                                    .stroke(Stroke::new(1.0_f32, p.border))
                                    .corner_radius(CornerRadius::same(8))
                                    .inner_margin(Margin::symmetric(10, 6))
                                    .show(ui, |ui| {
                                        ui.label(RichText::new(truncate(&dl.filename, 32)).strong().size(12.0).color(p.text));
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(format!(
                                                    "{} • {} KB",
                                                    dl.status,
                                                    (dl.bytes_received / 1024).max(1)
                                                ))
                                                .size(10.5)
                                                .color(p.text_muted),
                                            );
                                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                                if pill_chip(ui, "Folder", p, false).clicked() {
                                                    let _ = std::process::Command::new("explorer")
                                                        .arg(format!("/select,{}", dl.save_path))
                                                        .spawn();
                                                }
                                                if pill_chip(ui, "Open", p, false).clicked() {
                                                    let _ = std::process::Command::new("cmd")
                                                        .args(["/C", "start", "", &dl.save_path])
                                                        .spawn();
                                                }
                                            });
                                        });
                                    });
                                ui.add_space(4.0);
                            }
                        }

                        ui.add_space(6.0);
                        if pill_chip(ui, "Open Download Manager →", p, true).clicked() {
                            open_all = true;
                            close_pop = true;
                        }
                    });
            });

        if open_all {
            self.open_new_tab("samarium://downloads".to_string(), false, ctx);
        }
        if close_pop || ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.show_downloads_popover = false;
        }
    }

    fn render_screenshot_popover(&mut self, ctx: &egui::Context) {
        if !self.show_screenshot_popover {
            return;
        }
        let p = self.palette();
        let screen = ctx.screen_rect();
        let mut close_pop = false;
        let mut save_png = false;
        let mut copy_clip = false;
        let mut open_folder = false;

        egui::Area::new(egui::Id::new("samarium_screenshot_popover"))
            .fixed_pos(Pos2::new((screen.width() * 0.5 - 140.0).max(20.0), 54.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                Frame::new()
                    .fill(p.surface)
                    .stroke(Stroke::new(1.0_f32, p.border))
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(Margin::same(14))
                    .show(ui, |ui| {
                        ui.set_width(280.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Capture Screenshot").strong().size(13.5).color(p.text));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui
                                    .add(egui::Label::new(RichText::new("×").size(14.0).color(p.text_muted)).sense(Sense::click()))
                                    .clicked()
                                {
                                    close_pop = true;
                                }
                            });
                        });
                        ui.add_space(8.0);
                        if pill_chip(ui, "Save Window PNG (Pictures\\Samarium)", p, true).clicked() {
                            save_png = true;
                            close_pop = true;
                        }
                        ui.add_space(5.0);
                        if pill_chip(ui, "Copy Window to Clipboard", p, false).clicked() {
                            copy_clip = true;
                            close_pop = true;
                        }
                        ui.add_space(5.0);
                        if pill_chip(ui, "Open Screenshots Folder", p, false).clicked() {
                            open_folder = true;
                            close_pop = true;
                        }
                    });
            });

        if close_pop || ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.show_screenshot_popover = false;
        }
        if save_png {
            self.take_screenshot(ctx);
        }
        if copy_clip {
            self.take_screenshot_to_clipboard(ctx);
        }
        if open_folder {
            let pics = directories::UserDirs::new()
                .and_then(|u| u.picture_dir().map(|p| p.to_path_buf()))
                .unwrap_or_else(|| PathBuf::from("."))
                .join("Samarium");
            let _ = std::fs::create_dir_all(&pics);
            let _ = std::process::Command::new("explorer").arg(pics).spawn();
        }
    }

    fn render_command_palette(&mut self, ctx: &egui::Context) {
        if !self.show_command_palette {
            return;
        }
        let p = self.palette();
        let q = self.palette_query.trim().to_ascii_lowercase();

        let mut items: Vec<(String, String, CommandAction)> = vec![
            ("New Tab".into(), "Ctrl+T".into(), CommandAction::NewTab),
            ("New Private Tab".into(), "Ctrl+Shift+N".into(), CommandAction::NewPrivateTab),
            ("Toggle Split-Screen".into(), "Ctrl+\\".into(), CommandAction::ToggleSplitScreen),
            ("Toggle DevTools (DOM / Console / Network)".into(), "F12".into(), CommandAction::ToggleDevTools),
            ("Open Gemini AI Sidebar".into(), "AI".into(), CommandAction::ToggleGemini),
            ("Open Side Notes & Web Clipper".into(), "Notes".into(), CommandAction::ToggleNotes),
            ("Open Bitwarden / Password Vault".into(), "Vault".into(), CommandAction::ToggleVault),
            ("Toggle Reader Mode".into(), "Alt+R".into(), CommandAction::ToggleReaderMode),
            ("Toggle Engine Mode (Rust / WebView2)".into(), "Dual-Mode".into(), CommandAction::ToggleEngineMode),
            ("Take Window Screenshot".into(), "Ctrl+Shift+S".into(), CommandAction::TakeScreenshot),
            ("Hibernate Inactive Tabs".into(), "Free RAM".into(), CommandAction::HibernateInactive),
            ("Toggle Ad & Tracker Blocker".into(), if self.settings.adblock_enabled { "On" } else { "Off" }.into(), CommandAction::ToggleAdBlock),
            ("Switch Tab Bar (Left / Top)".into(), "Layout".into(), CommandAction::ToggleTabPosition),
            ("Cycle Theme".into(), self.settings.theme.name().into(), CommandAction::CycleTheme),
            ("Open Downloads".into(), "Ctrl+J".into(), CommandAction::OpenUrl("samarium://downloads".into())),
            ("Open Plugins & User Scripts".into(), "Extensions".into(), CommandAction::OpenUrl("samarium://plugins".into())),
            ("Open History".into(), "Ctrl+H".into(), CommandAction::OpenUrl("samarium://history".into())),
            ("Open Bookmarks".into(), "Ctrl+B".into(), CommandAction::OpenUrl("samarium://bookmarks".into())),
            ("Open Settings".into(), "Preferences".into(), CommandAction::OpenUrl("samarium://settings".into())),
        ];

        for ws in &self.workspaces {
            items.push((
                format!("Workspace: {}", ws.name),
                "Switch".into(),
                CommandAction::SwitchWorkspace(ws.id.clone()),
            ));
        }
        for (i, tab) in self.tabs.iter().enumerate() {
            items.push((
                format!("Tab: {}", tab.title),
                domain_from_url(&tab.url),
                CommandAction::SwitchTab(i),
            ));
        }

        let filtered: Vec<(String, String, CommandAction)> = items
            .into_iter()
            .filter(|(label, meta, _)| {
                q.is_empty()
                    || label.to_ascii_lowercase().contains(&q)
                    || meta.to_ascii_lowercase().contains(&q)
            })
            .take(10)
            .collect();

        if self.palette_selected >= filtered.len() {
            self.palette_selected = 0;
        }

        let mut execute_idx: Option<usize> = None;
        ctx.input(|i| {
            if i.key_pressed(Key::ArrowDown) && !filtered.is_empty() {
                self.palette_selected = (self.palette_selected + 1) % filtered.len();
            }
            if i.key_pressed(Key::ArrowUp) && !filtered.is_empty() {
                self.palette_selected =
                    (self.palette_selected + filtered.len() - 1) % filtered.len();
            }
            if i.key_pressed(Key::Enter) && !filtered.is_empty() {
                execute_idx = Some(self.palette_selected);
            }
        });

        egui::Area::new(egui::Id::new("command_palette_modal"))
            .anchor(egui::Align2::CENTER_TOP, Vec2::new(0.0, 90.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                Frame::new()
                    .fill(p.surface)
                    .stroke(Stroke::new(1.5_f32, p.accent))
                    .corner_radius(CornerRadius::same(14))
                    .inner_margin(Margin::same(14))
                    .show(ui, |ui| {
                        ui.set_width(560.0);
                        let resp = ui.add_sized(
                            Vec2::new(532.0, 30.0),
                            TextEdit::singleline(&mut self.palette_query)
                                .frame(false)
                                .font(FontId::proportional(15.0))
                                .hint_text("Type a command, workspace, or tab name…"),
                        );
                        resp.request_focus();
                        ui.separator();
                        ui.add_space(4.0);

                        for (idx, (label, meta, _)) in filtered.iter().enumerate() {
                            let selected = idx == self.palette_selected;
                            let (rect, row_resp) =
                                ui.allocate_exact_size(Vec2::new(532.0, 32.0), Sense::click());
                            if selected || row_resp.hovered() {
                                ui.painter().rect_filled(
                                    rect,
                                    CornerRadius::same(8),
                                    if selected { p.accent_soft } else { p.surface_hover },
                                );
                            }
                            ui.painter().text(
                                Pos2::new(rect.min.x + 10.0, rect.center().y),
                                egui::Align2::LEFT_CENTER,
                                label,
                                FontId::proportional(13.0),
                                p.text,
                            );
                            ui.painter().text(
                                Pos2::new(rect.max.x - 10.0, rect.center().y),
                                egui::Align2::RIGHT_CENTER,
                                meta,
                                FontId::proportional(11.5),
                                p.text_muted,
                            );
                            if row_resp.clicked() {
                                execute_idx = Some(idx);
                            }
                        }
                    });
            });

        if let Some(idx) = execute_idx {
            if let Some((_, _, action)) = filtered.into_iter().nth(idx) {
                self.show_command_palette = false;
                match action {
                    CommandAction::SwitchTab(i) => self.select_tab(i, ctx),
                    CommandAction::NewTab => self.open_new_tab("samarium://newtab".into(), false, ctx),
                    CommandAction::NewPrivateTab => self.open_new_tab("samarium://newtab".into(), true, ctx),
                    CommandAction::ToggleSplitScreen => self.toggle_split_screen(ctx),
                    CommandAction::ToggleDevTools => self.devtools.open = !self.devtools.open,
                    CommandAction::ToggleGemini => {
                        self.right_panel.open = true;
                        self.right_panel.active_tab = RightPanelTab::Gemini;
                    }
                    CommandAction::ToggleNotes => {
                        self.right_panel.open = true;
                        self.right_panel.active_tab = RightPanelTab::Notes;
                    }
                    CommandAction::ToggleVault => {
                        self.right_panel.open = true;
                        self.right_panel.active_tab = RightPanelTab::Vault;
                    }
                    CommandAction::ToggleReaderMode => {
                        if let Some(tab) = self.tabs.get_mut(self.active_tab) {
                            tab.reader_mode = !tab.reader_mode;
                        }
                    }
                    CommandAction::ToggleEngineMode => self.toggle_active_engine_mode(ctx),
                    CommandAction::TakeScreenshot => self.take_screenshot(ctx),
                    CommandAction::HibernateInactive => self.hibernate_inactive_tabs(),
                    CommandAction::ToggleAdBlock => {
                        self.settings.adblock_enabled = !self.settings.adblock_enabled;
                        self.persist_settings(ctx);
                    }
                    CommandAction::ToggleTabPosition => {
                        self.settings.tab_position = match self.settings.tab_position {
                            TabPosition::Left => TabPosition::Top,
                            TabPosition::Top => TabPosition::Left,
                        };
                        self.persist_settings(ctx);
                    }
                    CommandAction::CycleTheme => self.cycle_theme(ctx),
                    CommandAction::OpenUrl(u) => self.open_new_tab(u, false, ctx),
                    CommandAction::SwitchWorkspace(ws) => self.switch_workspace(&ws, ctx),
                }
            }
        }
    }

    fn render_suggestions_dropdown(&mut self, ctx: &egui::Context) {
        // Trigger debounced live search suggestions fetch (180ms after typing)
        if let Some(typed_at) = self.last_typed_at {
            if typed_at.elapsed().as_millis() >= 180 {
                self.last_typed_at = None;
                let q = self.address_input.trim().to_string();
                if q.len() >= 2 && q != self.last_suggest_query && !q.starts_with("samarium://") {
                    self.last_suggest_query = q.clone();
                    self.suggest_request_id += 1;
                    let req_id = self.suggest_request_id;
                    let http = self.http.clone();
                    let engine = self.search_engine();
                    let tx = self.tx.clone();
                    let egui_ctx = ctx.clone();
                    std::thread::spawn(move || {
                        let items = http.fetch_search_suggestions(&q, engine);
                        let _ = tx.send(WorkerEvent::Suggestions {
                            request_id: req_id,
                            items,
                        });
                        egui_ctx.request_repaint();
                    });
                }
            } else {
                ctx.request_repaint();
            }
        }

        if ctx.input(|i| i.key_pressed(Key::Escape)) || self.show_command_palette {
            self.show_suggestions = false;
            self.selected_suggestion = None;
            return;
        }

        if !self.show_suggestions || self.address_bar_rect == Rect::NOTHING {
            return;
        }

        let q = self.address_input.trim();
        if q.len() < 2 || q.starts_with("samarium://") || self.omnibox_items.is_empty() {
            return;
        }

        let p = self.palette();
        let drop_pos = Pos2::new(self.address_bar_rect.min.x, self.address_bar_rect.max.y + 4.0);
        let drop_w = self.address_bar_rect.width().max(320.0);
        let mut clicked_target: Option<String> = None;

        egui::Area::new(egui::Id::new("omnibox_suggestions_dropdown"))
            .fixed_pos(drop_pos)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                Frame::new()
                    .fill(p.surface)
                    .stroke(Stroke::new(1.0_f32, p.border))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(Margin::same(6))
                    .show(ui, |ui| {
                        ui.set_width(drop_w - 12.0);
                        for (idx, item) in self.omnibox_items.iter().enumerate() {
                            let is_sel = self.selected_suggestion == Some(idx);
                            let (rect, resp) = ui.allocate_exact_size(
                                Vec2::new(drop_w - 14.0, 30.0),
                                Sense::click(),
                            );
                            if is_sel || resp.hovered() {
                                ui.painter().rect_filled(
                                    rect,
                                    CornerRadius::same(7),
                                    if is_sel { p.accent_soft } else { p.surface_hover },
                                );
                                ctx.set_cursor_icon(CursorIcon::PointingHand);
                            }
                            let icon_center = Pos2::new(rect.min.x + 15.0, rect.center().y);
                            if item.is_history {
                                paint_clock_icon(ui.painter(), icon_center, p.text_muted);
                            } else {
                                paint_search_icon(ui.painter(), icon_center, p.text_muted);
                            }
                            ui.painter().text(
                                Pos2::new(rect.min.x + 30.0, rect.center().y),
                                egui::Align2::LEFT_CENTER,
                                &item.display,
                                FontId::proportional(13.0),
                                p.text,
                            );
                            if resp.clicked() {
                                clicked_target = Some(item.target.clone());
                            }
                        }
                    });
            });

        if let Some(target) = clicked_target {
            self.show_suggestions = false;
            self.selected_suggestion = None;
            self.inline_autocomplete = None;
            self.navigate_active(&target, ctx);
        }
    }

    fn render_tab_context_menu(&mut self, ctx: &egui::Context) {
        let Some((idx, pos)) = self.tab_context_menu else {
            return;
        };
        if idx >= self.tabs.len() {
            self.tab_context_menu = None;
            return;
        }
        let p = self.palette();
        let is_pinned = self.tabs[idx].pinned;
        let mut close_menu = false;
        let mut action: Option<&str> = None;

        let menu_w: f32 = 164.0;
        let screen = ctx.screen_rect();
        let clamped_pos = Pos2::new(
            pos.x.clamp(8.0, (238.0_f32 - menu_w - 8.0).max(8.0)),
            pos.y.clamp(48.0, (screen.max.y - 165.0).max(48.0)),
        );

        let area_resp = egui::Area::new(egui::Id::new("tab_context_menu_area"))
            .fixed_pos(clamped_pos)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                Frame::new()
                    .fill(p.surface)
                    .stroke(Stroke::new(1.0_f32, p.border))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(Margin::same(6))
                    .show(ui, |ui| {
                        ui.set_width(menu_w);
                        let is_muted = self.tabs[idx].muted;
                        let has_group = self.tabs[idx].group.is_some();
                        let items = [
                            (if is_pinned { "Unpin Tab" } else { "Pin Tab" }, "pin"),
                            ("Duplicate Tab", "duplicate"),
                            (if is_muted { "Unmute Tab" } else { "Mute Tab" }, "mute"),
                            ("Picture-in-Picture", "pip"),
                            (if has_group { "Remove Group" } else { "Group: Research" }, "group"),
                            ("Split-Screen", "split"),
                            ("Hibernate Tab", "hibernate"),
                            ("Close Tab", "close"),
                        ];
                        for (label, id) in items {
                            if id == "close" {
                                ui.separator();
                            }
                            let (rect, resp) =
                                ui.allocate_exact_size(Vec2::new(menu_w - 4.0, 28.0), Sense::click());
                            if resp.hovered() {
                                ui.painter().rect_filled(rect, CornerRadius::same(6), p.surface_hover);
                                ctx.set_cursor_icon(CursorIcon::PointingHand);
                            }
                            let col = if id == "close" {
                                Color32::from_rgb(248, 113, 113)
                            } else {
                                p.text
                            };
                            ui.painter().text(
                                Pos2::new(rect.min.x + 10.0, rect.center().y),
                                egui::Align2::LEFT_CENTER,
                                label,
                                FontId::proportional(12.5),
                                col,
                            );
                            if resp.clicked() {
                                action = Some(id);
                                close_menu = true;
                            }
                        }
                    });
            });

        // Close on Escape or clicking outside menu
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            close_menu = true;
        }
        if ctx.input(|i| i.pointer.any_pressed()) {
            if let Some(pt) = ctx.input(|i| i.pointer.interact_pos()) {
                if !area_resp.response.rect.contains(pt) {
                    close_menu = true;
                }
            }
        }

        if let Some(act) = action {
            match act {
                "pin" => {
                    self.tabs[idx].pinned = !self.tabs[idx].pinned;
                    self.persist_session();
                }
                "duplicate" => {
                    let url = self.tabs[idx].url.clone();
                    let priv_mode = self.tabs[idx].is_private;
                    self.open_new_tab(url, priv_mode, ctx);
                }
                "mute" => {
                    let muted = !self.tabs[idx].muted;
                    self.tabs[idx].muted = muted;
                    self.webview_host.set_muted(self.tabs[idx].id, muted);
                    self.show_toast(if muted { "Tab muted" } else { "Tab unmuted" });
                }
                "pip" => {
                    self.webview_host.toggle_pip(self.tabs[idx].id);
                    self.show_toast("Toggled Picture-in-Picture");
                }
                "group" => {
                    if self.tabs[idx].group.is_some() {
                        self.tabs[idx].group = None;
                    } else {
                        self.tabs[idx].group = Some("Research".to_string());
                    }
                    self.persist_session();
                }
                "split" => {
                    if idx != self.active_tab {
                        if self.tabs[idx].is_hibernated() {
                            let url = self.tabs[idx].url.clone();
                            if self.tabs[idx].use_webview2 {
                                self.tabs[idx].state = PageState::Internal;
                                let tid = self.tabs[idx].id;
                                self.webview_host.navigate(tid, &url);
                            } else {
                                self.start_fetch(idx, url, ctx);
                            }
                        }
                        self.split_tab = Some(idx);
                    }
                }
                "hibernate" => {
                    if idx != self.active_tab {
                        self.tabs[idx].hibernate();
                        self.webview_host.close_tab(self.tabs[idx].id);
                    }
                }
                "close" => self.close_tab(idx),
                _ => {}
            }
        }

        if close_menu {
            self.tab_context_menu = None;
        }
    }

    fn render_toast(&mut self, ctx: &egui::Context) {
        let show = self
            .toast
            .as_ref()
            .map(|(_, t)| t.elapsed().as_secs_f32() < 3.5)
            .unwrap_or(false);
        if !show {
            self.toast = None;
            return;
        }
        if let Some((msg, _)) = &self.toast {
            let p = self.palette();
            egui::Area::new(egui::Id::new("samarium_toast"))
                .anchor(egui::Align2::RIGHT_BOTTOM, Vec2::new(-18.0, -18.0))
                .order(egui::Order::Foreground)
                .show(ctx, |ui| {
                    Frame::new()
                        .fill(p.surface)
                        .stroke(Stroke::new(1.2_f32, p.accent))
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(Margin::symmetric(14, 8))
                        .show(ui, |ui| {
                            ui.label(RichText::new(msg).size(12.5).color(p.text));
                        });
                });
        }
    }

    fn render_internal_page(
        &mut self,
        ui: &mut egui::Ui,
        page: &str,
        ctx: &egui::Context,
    ) -> Option<String> {
        let mut nav: Option<String> = None;
        let p = self.palette();

        match page {
            "samarium://newtab" => {
                if self.settings.new_tab_mode == NewTabMode::Blank {
                    return None;
                }
                ScrollArea::vertical().show(ui, |ui| {
                    ui.add_space(90.0);
                    ui.vertical_centered(|ui| {
                        ui.label(RichText::new("◆  SAMARIUM").size(36.0).strong().color(p.text));
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(format!(
                                "Pure Rust Engine  •  Boa JS  •  {} Shield Rules  •  {} Blocked",
                                self.adblocker.rule_count(),
                                self.total_blocked
                            ))
                            .size(12.5)
                            .color(p.text_muted),
                        );
                        ui.add_space(26.0);

                        let search_w = (ui.available_width() * 0.56).clamp(320.0, 620.0);
                        let engine_name = self.search_engine().name();
                        let search_id = ui.id().with("newtab_search");
                        let focused = ctx.memory(|m| m.has_focus(search_id));

                        Frame::new()
                            .fill(p.surface)
                            .stroke(Stroke::new(
                                if focused { 1.5_f32 } else { 1.0_f32 },
                                if focused { p.accent } else { p.border },
                            ))
                            .corner_radius(CornerRadius::same(14))
                            .inner_margin(Margin::symmetric(16, 10))
                            .show(ui, |ui| {
                                ui.set_width(search_w);
                                ui.horizontal_centered(|ui| {
                                    ui.label(RichText::new("⌕").size(16.0).color(p.text_muted));
                                    ui.add_space(6.0);
                                    let resp = ui.add_sized(
                                        Vec2::new((search_w - 90.0).max(160.0), 26.0),
                                        TextEdit::singleline(&mut self.newtab_query)
                                            .id(search_id)
                                            .frame(false)
                                            .font(FontId::proportional(15.0))
                                            .hint_text(format!("Search {engine_name} or type a URL…")),
                                    );
                                    if resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                                        let q = std::mem::take(&mut self.newtab_query);
                                        if !q.trim().is_empty() {
                                            nav = Some(q);
                                        }
                                    }
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        ui.label(RichText::new(engine_name).size(11.5).color(p.accent));
                                    });
                                });
                            });

                        ui.add_space(30.0);

                        let cards = [
                            ("Y", "YouTube", "youtube.com", "https://www.youtube.com", Color32::from_rgb(239, 68, 68)),
                            ("G", "Google", "google.com", "https://www.google.com", Color32::from_rgb(66, 133, 244)),
                            ("W", "Wikipedia", "en.wikipedia.org", "https://en.wikipedia.org/wiki/Rust_(programming_language)", Color32::from_rgb(14, 165, 233)),
                            ("H", "Hacker News", "news.ycombinator.com", "https://news.ycombinator.com", Color32::from_rgb(249, 115, 22)),
                        ];
                        let card_w = 148.0;
                        let total_w = card_w * 4.0 + 12.0 * 3.0;
                        ui.horizontal(|ui| {
                            ui.add_space(((ui.available_width() - total_w) * 0.5).max(8.0));
                            ui.spacing_mut().item_spacing.x = 12.0;
                            for (letter, title, domain, target, color) in cards {
                                let (rect, resp) =
                                    ui.allocate_exact_size(Vec2::new(card_w, 84.0), Sense::click());
                                let fill = if resp.hovered() { p.surface_hover } else { p.surface };
                                ui.painter().rect_filled(rect, CornerRadius::same(12), fill);
                                ui.painter().rect_stroke(
                                    rect,
                                    CornerRadius::same(12),
                                    Stroke::new(1.0_f32, if resp.hovered() { p.accent } else { p.border }),
                                    StrokeKind::Inside,
                                );
                                let icon_center = Pos2::new(rect.min.x + 26.0, rect.min.y + 28.0);
                                ui.painter().circle_filled(icon_center, 14.0, color);
                                ui.painter().text(
                                    icon_center,
                                    egui::Align2::CENTER_CENTER,
                                    letter,
                                    FontId::proportional(13.0),
                                    Color32::WHITE,
                                );
                                ui.painter().text(
                                    Pos2::new(rect.min.x + 14.0, rect.min.y + 52.0),
                                    egui::Align2::LEFT_CENTER,
                                    title,
                                    FontId::proportional(13.0),
                                    p.text,
                                );
                                ui.painter().text(
                                    Pos2::new(rect.min.x + 14.0, rect.min.y + 69.0),
                                    egui::Align2::LEFT_CENTER,
                                    domain,
                                    FontId::proportional(11.0),
                                    p.text_muted,
                                );
                                if resp.hovered() {
                                    ctx.set_cursor_icon(CursorIcon::PointingHand);
                                }
                                if resp.clicked() {
                                    nav = Some(target.to_string());
                                }
                            }
                        });

                        if self.settings.new_tab_mode == NewTabMode::Dashboard {
                            ui.add_space(30.0);
                            if let Some(store) = &self.storage {
                                if let Ok(bookmarks) = store.list_bookmarks() {
                                    if !bookmarks.is_empty() {
                                        ui.label(RichText::new("BOOKMARKS").size(11.0).strong().color(p.text_muted));
                                        ui.add_space(8.0);
                                        for bm in bookmarks.iter().take(8) {
                                            if ui.link(&bm.title).clicked() {
                                                nav = Some(bm.url.clone());
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    });
                });
            }
            "samarium://downloads" => {
                ScrollArea::vertical().show(ui, |ui| {
                    Frame::new().inner_margin(Margin::same(32)).show(ui, |ui| {
                        ui.label(RichText::new("Download Manager").size(22.0).strong().color(p.text));
                        ui.add_space(10.0);
                        ui.horizontal(|ui| {
                            ui.add(
                                TextEdit::singleline(&mut self.download_url_input)
                                    .hint_text("Enter direct file URL to download…")
                                    .desired_width(420.0),
                            );
                            if pill_chip(ui, "⬇ Download", p, true).clicked()
                                && !self.download_url_input.trim().is_empty()
                            {
                                let url = std::mem::take(&mut self.download_url_input);
                                self.start_download(url, ctx);
                                self.show_toast("Download started…");
                            }
                            if pill_chip(ui, "Clear List", p, false).clicked() {
                                if let Some(store) = &self.storage {
                                    let _ = store.clear_downloads();
                                }
                            }
                        });
                        ui.add_space(12.0);
                        ui.separator();
                        ui.add_space(8.0);
                        if let Some(store) = &self.storage {
                            let list = store.list_downloads().unwrap_or_default();
                            if list.is_empty() {
                                ui.label(RichText::new("No downloads yet.").color(p.text_muted));
                            }
                            for dl in list {
                                Frame::new()
                                    .fill(p.surface)
                                    .stroke(Stroke::new(1.0_f32, p.border))
                                    .corner_radius(CornerRadius::same(10))
                                    .inner_margin(Margin::same(12))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.label(RichText::new(&dl.filename).strong());
                                            ui.label(RichText::new(format!("{} KB", dl.bytes_received / 1024)).color(p.text_muted));
                                            ui.label(RichText::new(&dl.status).color(p.success));
                                        });
                                        ui.label(RichText::new(&dl.save_path).size(11.5).color(p.text_muted));
                                    });
                                ui.add_space(6.0);
                            }
                        }
                    });
                });
            }
            "samarium://plugins" => {
                ScrollArea::vertical().show(ui, |ui| {
                    Frame::new().inner_margin(Margin::same(32)).show(ui, |ui| {
                        ui.label(RichText::new("Plugins & Custom User Scripts").size(22.0).strong().color(p.text));
                        ui.label(
                            RichText::new(format!("Plugins folder: {}", self.plugin_host.plugins_dir.display()))
                                .size(11.5)
                                .color(p.text_muted),
                        );
                        ui.add_space(14.0);

                        // Installed Plugins
                        ui.label(RichText::new("INSTALLED PLUGINS").size(11.0).strong().color(p.accent));
                        ui.add_space(6.0);
                        let mut toggle_id = None;
                        for plugin in &self.plugin_host.plugins {
                            Frame::new()
                                .fill(p.surface)
                                .stroke(Stroke::new(1.0_f32, p.border))
                                .corner_radius(CornerRadius::same(10))
                                .inner_margin(Margin::same(14))
                                .show(ui, |ui| {
                                    ui.set_max_width(640.0);
                                    ui.horizontal(|ui| {
                                        ui.label(RichText::new(&plugin.name).strong().size(14.0));
                                        ui.label(RichText::new(format!("v{}", plugin.version)).size(11.5).color(p.text_muted));
                                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                            if pill_chip(
                                                ui,
                                                if plugin.enabled { "Enabled" } else { "Disabled" },
                                                p,
                                                plugin.enabled,
                                            )
                                            .clicked()
                                            {
                                                toggle_id = Some(plugin.id.clone());
                                            }
                                        });
                                    });
                                    ui.label(RichText::new(&plugin.description).size(12.5).color(p.text_muted));
                                });
                            ui.add_space(6.0);
                        }
                        if let Some(id) = toggle_id {
                            self.plugin_host.toggle_plugin(&id);
                            self.webview_host.sync_plugins(&self.plugin_host.plugins);
                        }

                        ui.add_space(18.0);
                        ui.separator();
                        ui.add_space(14.0);

                        // Custom User Scripts
                        ui.label(RichText::new("CUSTOM USER SCRIPTS (BOA JS)").size(11.0).strong().color(p.accent));
                        ui.add_space(8.0);
                        Frame::new()
                            .fill(p.surface)
                            .stroke(Stroke::new(1.0_f32, p.border))
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(Margin::same(14))
                            .show(ui, |ui| {
                                ui.set_max_width(640.0);
                                ui.horizontal(|ui| {
                                    ui.add(TextEdit::singleline(&mut self.new_script_name).hint_text("Script name").desired_width(180.0));
                                    ui.add(TextEdit::singleline(&mut self.new_script_pattern).hint_text("Match URL (e.g. * or *.wikipedia.org)").desired_width(240.0));
                                });
                                ui.add_space(6.0);
                                ui.add_sized(
                                    Vec2::new(612.0, 72.0),
                                    TextEdit::multiline(&mut self.new_script_code).font(FontId::monospace(12.0)),
                                );
                                ui.add_space(6.0);
                                if pill_chip(ui, "Save User Script", p, true).clicked()
                                    && !self.new_script_name.trim().is_empty()
                                {
                                    if let Some(store) = &self.storage {
                                        let _ = store.save_user_script(
                                            &self.new_script_name,
                                            &self.new_script_pattern,
                                            &self.new_script_code,
                                            true,
                                        );
                                        self.new_script_name.clear();
                                        self.show_toast("User script saved");
                                    }
                                }
                            });

                        ui.add_space(10.0);
                        if let Some(store) = &self.storage {
                            for script in store.list_user_scripts().unwrap_or_default() {
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(&script.name).strong());
                                    ui.label(RichText::new(format!("[{}]", script.match_pattern)).color(p.accent));
                                    if pill_chip(ui, "Delete", p, false).clicked() {
                                        let _ = store.delete_user_script(script.id);
                                    }
                                });
                            }
                        }
                    });
                });
            }
            "samarium://history" => {
                ScrollArea::vertical().show(ui, |ui| {
                    Frame::new().inner_margin(Margin::same(32)).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Browsing History").size(22.0).strong().color(p.text));
                            ui.add_space(16.0);
                            ui.add(
                                TextEdit::singleline(&mut self.history_search)
                                    .hint_text("Search history…")
                                    .desired_width(260.0),
                            );
                            if pill_chip(ui, "Clear History", p, false).clicked() {
                                if let Some(store) = &self.storage {
                                    let _ = store.clear_history();
                                }
                            }
                        });
                        ui.add_space(12.0);
                        ui.separator();
                        ui.add_space(8.0);
                        if let Some(store) = &self.storage {
                            let entries = if self.history_search.trim().is_empty() {
                                store.recent_history(100).unwrap_or_default()
                            } else {
                                store.search_history(&self.history_search, 100).unwrap_or_default()
                            };
                            if entries.is_empty() {
                                ui.label(RichText::new("No history entries yet.").color(p.text_muted));
                            }
                            for entry in entries {
                                ui.horizontal(|ui| {
                                    if ui.link(RichText::new(&entry.title).size(13.5)).clicked() {
                                        nav = Some(entry.url.clone());
                                    }
                                    ui.label(RichText::new(&entry.url).color(p.text_muted).size(12.0));
                                });
                                ui.add_space(4.0);
                            }
                        }
                    });
                });
            }
            "samarium://bookmarks" => {
                ScrollArea::vertical().show(ui, |ui| {
                    Frame::new().inner_margin(Margin::same(32)).show(ui, |ui| {
                        ui.label(RichText::new("Bookmarks").size(22.0).strong().color(p.text));
                        ui.add_space(12.0);
                        ui.separator();
                        ui.add_space(8.0);
                        let mut remove_url = None;
                        if let Some(store) = &self.storage {
                            let list = store.list_bookmarks().unwrap_or_default();
                            if list.is_empty() {
                                ui.label(
                                    RichText::new("No bookmarks saved yet. Click ☆ in the address bar to bookmark a page.")
                                        .color(p.text_muted),
                                );
                            }
                            for bm in list {
                                ui.horizontal(|ui| {
                                    if ui.link(RichText::new(&bm.title).size(13.5)).clicked() {
                                        nav = Some(bm.url.clone());
                                    }
                                    ui.label(RichText::new(&bm.url).color(p.text_muted).size(12.0));
                                    if pill_chip(ui, "Remove", p, false).clicked() {
                                        remove_url = Some(bm.url.clone());
                                    }
                                });
                                ui.add_space(4.0);
                            }
                        }
                        if let Some(u) = remove_url {
                            if let Some(store) = &self.storage {
                                let _ = store.remove_bookmark(&u);
                            }
                        }
                    });
                });
            }
            "samarium://tasks" => {
                ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    Frame::new().inner_margin(Margin::same(32)).show(ui, |ui| {
                        ui.set_max_width(820.0);
                        let ram_mb = get_process_memory_mb();
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Samarium Task Manager").size(22.0).strong().color(p.text));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if pill_chip(ui, "Free RAM Now", p, true).clicked() {
                                    self.hibernate_inactive_tabs();
                                }
                            });
                        });
                        ui.label(
                            RichText::new(format!(
                                "Samarium Shell RAM: {:.1} MB  •  Open Tabs: {}  •  Live WebView2 Instances: {} (max 2)  •  Total Ads Blocked: {}",
                                ram_mb,
                                self.tabs.len(),
                                self.webview_host.live_count(),
                                self.total_blocked
                            ))
                            .size(12.5)
                            .color(p.text_muted),
                        );
                        ui.add_space(14.0);
                        ui.separator();
                        ui.add_space(12.0);

                        let mut hib_idx: Option<usize> = None;
                        let mut kill_idx: Option<usize> = None;
                        for (i, tab) in self.tabs.iter().enumerate() {
                            let is_live_wv = self.webview_host.has_live_view(tab.id);
                            let status = if tab.is_hibernated() {
                                "Hibernated (0 MB)"
                            } else if is_live_wv {
                                "WebView2 Active"
                            } else if tab.use_webview2 {
                                "WebView2 Suspended"
                            } else {
                                "Pure-Rust Engine"
                            };
                            Frame::new()
                                .fill(p.surface)
                                .stroke(Stroke::new(1.0_f32, p.border))
                                .corner_radius(CornerRadius::same(10))
                                .inner_margin(Margin::symmetric(14, 10))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.vertical(|ui| {
                                            ui.label(RichText::new(truncate(&tab.title, 44)).strong().size(13.0).color(p.text));
                                            ui.label(
                                                RichText::new(format!(
                                                    "{}  •  {}  •  {} blocked{}",
                                                    truncate(&domain_from_url(&tab.url), 26),
                                                    status,
                                                    tab.blocked_count,
                                                    if tab.audio_playing { "  •  🔊 Audio" } else { "" }
                                                ))
                                                .size(11.5)
                                                .color(p.text_muted),
                                            );
                                        });
                                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                            if pill_chip(ui, "Close", p, false).clicked() {
                                                kill_idx = Some(i);
                                            }
                                            if !tab.is_hibernated() && i != self.active_tab {
                                                if pill_chip(ui, "Hibernate", p, false).clicked() {
                                                    hib_idx = Some(i);
                                                }
                                            }
                                        });
                                    });
                                });
                            ui.add_space(6.0);
                        }
                        if let Some(i) = hib_idx {
                            let tid = self.tabs[i].id;
                            self.tabs[i].hibernate();
                            self.webview_host.close_tab(tid);
                            trim_windows_working_set();
                            self.show_toast("Tab hibernated");
                        }
                        if let Some(i) = kill_idx {
                            self.close_tab(i);
                        }
                    });
                });
            }
            "samarium://settings" => {
                self.render_settings_page(ui, ctx, &mut nav);
            }
            _ => {}
        }

        nav
    }

    fn render_settings_page(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        nav: &mut Option<String>,
    ) {
        let p = self.palette();
        let mut changed = false;
        let mut switch_to_profile: Option<String> = None;
        let mut free_ram_now = false;
        let mut clear_history_now = false;
        let mut clear_downloads_now = false;
        let mut reset_defaults_now = false;
        let mut open_vault_now = false;
        let mut refresh_filter_lists_now = false;
        let mut apply_persona_now = false;
        let mut copied_toast: Option<String> = None;

        // Auto-select first matching tab when user types in settings search
        let search_q = self.settings_search.trim().to_ascii_lowercase();
        if !search_q.is_empty() && !self.settings_tab.keywords().contains(&search_q) {
            if let Some(&first_match) = SettingsTab::all()
                .iter()
                .find(|t| t.keywords().contains(&search_q))
            {
                self.settings_tab = first_match;
            }
        }

        let avail = ui.available_rect_before_wrap();
        let nav_w = 224.0_f32.min((avail.width() * 0.28).max(176.0));
        let nav_rect = Rect::from_min_size(avail.min, Vec2::new(nav_w, avail.height()));
        let content_rect = Rect::from_min_max(
            Pos2::new(avail.min.x + nav_w + 1.0, avail.min.y),
            avail.max,
        );

        // Left Settings Category Navigation Rail
        ui.painter().rect_filled(nav_rect, CornerRadius::ZERO, p.sidebar_bg);
        ui.painter().line_segment(
            [
                Pos2::new(nav_rect.max.x, nav_rect.min.y),
                Pos2::new(nav_rect.max.x, nav_rect.max.y),
            ],
            Stroke::new(1.0_f32, p.border),
        );

        let mut nav_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(nav_rect.shrink2(Vec2::new(14.0, 20.0)))
                .layout(Layout::top_down(Align::LEFT)),
        );
        nav_ui.horizontal(|ui| {
            if let Some(tex) = &self.app_logo_tex {
                ui.image((tex.id(), Vec2::new(22.0, 22.0)));
            }
            ui.label(RichText::new("Settings").size(18.0).strong().color(p.text));
        });
        nav_ui.add_space(12.0);

        // Search Settings box
        Frame::new()
            .fill(p.surface)
            .stroke(Stroke::new(1.0_f32, p.border))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::symmetric(8, 5))
            .show(&mut nav_ui, |ui| {
                ui.add(
                    TextEdit::singleline(&mut self.settings_search)
                        .frame(false)
                        .desired_width(ui.available_width())
                        .font(FontId::proportional(12.5))
                        .hint_text("Search settings…"),
                );
            });
        nav_ui.add_space(14.0);

        for &tab in SettingsTab::all() {
            let matches_filter = search_q.is_empty() || tab.keywords().contains(&search_q);
            let is_active = self.settings_tab == tab;
            let row_w = nav_ui.available_width();
            let (row_rect, resp) =
                nav_ui.allocate_exact_size(Vec2::new(row_w, 34.0), Sense::click());
            let fill = if is_active {
                p.surface_active
            } else if resp.hovered() {
                p.surface_hover
            } else {
                Color32::TRANSPARENT
            };
            nav_ui.painter().rect_filled(row_rect, CornerRadius::same(8), fill);
            if is_active {
                let bar = Rect::from_min_size(
                    Pos2::new(row_rect.min.x + 2.0, row_rect.min.y + 7.0),
                    Vec2::new(2.5, row_rect.height() - 14.0),
                );
                nav_ui.painter().rect_filled(bar, CornerRadius::same(2), p.accent);
            }
            let text_col = if is_active {
                p.text
            } else if matches_filter {
                p.text_muted
            } else {
                Color32::from_rgba_unmultiplied(p.text_muted.r(), p.text_muted.g(), p.text_muted.b(), 95)
            };
            let icon_col = if tab == SettingsTab::AiMcp && self.mcp_handle.running {
                p.success
            } else {
                text_col
            };
            nav_ui.painter().text(
                Pos2::new(row_rect.min.x + 18.0, row_rect.center().y),
                egui::Align2::CENTER_CENTER,
                tab.icon(),
                FontId::proportional(13.0),
                icon_col,
            );
            nav_ui.painter().text(
                Pos2::new(row_rect.min.x + 34.0, row_rect.center().y),
                egui::Align2::LEFT_CENTER,
                tab.label(),
                FontId::proportional(13.0),
                text_col,
            );
            if resp.hovered() {
                ctx.set_cursor_icon(CursorIcon::PointingHand);
            }
            if resp.clicked() {
                self.settings_tab = tab;
            }
            nav_ui.add_space(3.0);
        }

        // Right Settings Content Panel
        let mut content_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(content_rect)
                .layout(Layout::top_down(Align::LEFT)),
        );
        ScrollArea::vertical()
            .id_salt("settings_content_scroll")
            .show(&mut content_ui, |ui| {
                Frame::new().inner_margin(Margin::symmetric(34, 24)).show(ui, |ui| {
                    ui.set_max_width(720.0);

                    let section_card = |ui: &mut egui::Ui,
                                        title: &str,
                                        subtitle: &str,
                                        body: &mut dyn FnMut(&mut egui::Ui)| {
                        Frame::new()
                            .fill(p.surface)
                            .stroke(Stroke::new(1.0_f32, p.border))
                            .corner_radius(CornerRadius::same(12))
                            .inner_margin(Margin::same(20))
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.label(
                                    RichText::new(title)
                                        .size(11.0)
                                        .strong()
                                        .color(p.accent),
                                );
                                if !subtitle.is_empty() {
                                    ui.label(
                                        RichText::new(subtitle)
                                            .size(12.0)
                                            .color(p.text_muted),
                                    );
                                }
                                ui.add_space(12.0);
                                body(ui);
                            });
                        ui.add_space(14.0);
                    };

                    match self.settings_tab {
                        SettingsTab::General => {
                            ui.label(RichText::new("General").size(22.0).strong().color(p.text));
                            ui.label(RichText::new("Startup behavior, default search engine, downloads, and language.").size(12.5).color(p.text_muted));
                            ui.add_space(16.0);

                            section_card(ui, "ON STARTUP & NEW TAB", "Choose what opens when Samarium launches or when you press Ctrl+T.", &mut |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(RichText::new("On Startup:").strong());
                                    changed |= ui.selectable_value(&mut self.settings.startup_mode, StartupMode::RestoreSession, "Continue where you left off").changed();
                                    changed |= ui.selectable_value(&mut self.settings.startup_mode, StartupMode::NewTab, "Open New Tab page").changed();
                                    changed |= ui.selectable_value(&mut self.settings.startup_mode, StartupMode::CustomHomepage, "Open Homepage").changed();
                                });
                                if self.settings.startup_mode == StartupMode::CustomHomepage {
                                    ui.add_space(8.0);
                                    ui.horizontal(|ui| {
                                        ui.label(RichText::new("Homepage URL:").strong());
                                        changed |= ui.add(
                                            TextEdit::singleline(&mut self.settings.homepage_url)
                                                .desired_width(340.0)
                                                .hint_text("https://www.google.com"),
                                        ).changed();
                                    });
                                }
                                ui.add_space(10.0);
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(RichText::new("New Tab Page:").strong());
                                    changed |= ui.selectable_value(&mut self.settings.new_tab_mode, NewTabMode::InstantSearch, "Instant Search").changed();
                                    changed |= ui.selectable_value(&mut self.settings.new_tab_mode, NewTabMode::Dashboard, "Dashboard").changed();
                                    changed |= ui.selectable_value(&mut self.settings.new_tab_mode, NewTabMode::Blank, "Blank").changed();
                                });
                            });

                            section_card(ui, "SEARCH ENGINE & OMNIBOX", "Configure your default search provider and live autocomplete suggestions.", &mut |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(RichText::new("Default Search Engine:").strong());
                                    changed |= ui.selectable_value(&mut self.settings.search_engine, SearchEnginePref::Brave, "Brave Search").changed();
                                    changed |= ui.selectable_value(&mut self.settings.search_engine, SearchEnginePref::Google, "Google").changed();
                                });
                                ui.add_space(8.0);
                                changed |= ui.checkbox(&mut self.settings.search_suggestions_enabled, "Show live search suggestions & inline URL autocomplete in the address bar").changed();
                            });

                            section_card(ui, "DOWNLOADS & LANGUAGE", "Where downloaded files are saved and preferred page language.", &mut |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new("Download Folder:").strong());
                                    changed |= ui.add(
                                        TextEdit::singleline(&mut self.settings.download_dir)
                                            .desired_width(360.0),
                                    ).changed();
                                });
                                ui.add_space(8.0);
                                changed |= ui.checkbox(&mut self.settings.ask_where_to_save, "Ask where to save each file before downloading").changed();
                                ui.add_space(10.0);
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(RichText::new("Preferred Language:").strong());
                                    for (code, name) in [
                                        ("en-US", "English (US)"),
                                        ("az-AZ", "Azərbaycan"),
                                        ("tr-TR", "Türkçe"),
                                        ("de-DE", "Deutsch"),
                                    ] {
                                        let sel = self.settings.preferred_language == code;
                                        if pill_chip(ui, name, p, sel).clicked() && !sel {
                                            self.settings.preferred_language = code.to_string();
                                            changed = true;
                                        }
                                    }
                                });
                            });
                        }

                        SettingsTab::Appearance => {
                            ui.label(RichText::new("Appearance").size(22.0).strong().color(p.text));
                            ui.label(RichText::new("Customize Samarium's Precision Carbon theme, sidebar behavior, toolbar, and typography.").size(12.5).color(p.text_muted));
                            ui.add_space(16.0);

                            section_card(ui, "THEME PRESET", "Instant visual themes applied across all panels and internal pages.", &mut |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    for &preset in ThemePreset::all() {
                                        changed |= ui.selectable_value(&mut self.settings.theme, preset, preset.name()).changed();
                                    }
                                });
                            });

                            section_card(ui, "TABS, SIDEBAR & TOOLBAR", "Control tab layout, sliding rail animations, and top-bar elements.", &mut |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(RichText::new("Tab Bar Position:").strong());
                                    changed |= ui.selectable_value(&mut self.settings.tab_position, TabPosition::Left, "Left Sidebar").changed();
                                    changed |= ui.selectable_value(&mut self.settings.tab_position, TabPosition::Top, "Top Bar").changed();
                                });
                                ui.add_space(8.0);
                                changed |= ui.checkbox(&mut self.settings.sidebar_auto_collapse, "Compact 52px favicon sidebar (auto-expands on hover without resizing websites)").changed();
                                ui.add_space(6.0);
                                changed |= ui.checkbox(&mut self.settings.show_address_bar, "Always show unified Address Bar (Ctrl+Shift+B)").changed();
                                ui.add_space(6.0);
                                changed |= ui.checkbox(&mut self.settings.show_extensions_bar, "Show Extensions Bar to the right of the search bar").changed();
                            });

                            section_card(ui, "ZOOM & TYPOGRAPHY", "Default page zoom level, base font size, and scrolling feel.", &mut |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new("Default Page Zoom:").strong());
                                    changed |= ui.add(egui::Slider::new(&mut self.settings.default_zoom_percent, 75..=150).suffix("%")).changed();
                                });
                                ui.add_space(6.0);
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new("Base Font Size:").strong());
                                    changed |= ui.add(egui::Slider::new(&mut self.settings.default_font_size, 12..=20).suffix("px")).changed();
                                });
                                ui.add_space(6.0);
                                changed |= ui.checkbox(&mut self.settings.smooth_scrolling, "Enable smooth scrolling").changed();
                            });
                        }

                        SettingsTab::Privacy => {
                            ui.label(RichText::new("Privacy & Security").size(22.0).strong().color(p.text));
                            ui.label(RichText::new("3-layer ad & tracker blocking, encrypted DNS, cookie controls, and browsing data.").size(12.5).color(p.text_muted));
                            ui.add_space(16.0);

                            section_card(ui, "3-LAYER AD & TRACKER SHIELD", "Protects both WebView2 and Custom Rust Engine tabs (navigation, requests, cosmetic CSS & YouTube auto-skip).", &mut |ui| {
                                changed |= ui.checkbox(
                                    &mut self.settings.adblock_enabled,
                                    format!(
                                        "Enable Built-in Ad & Tracker Blocker ({} filter rules • {} blocked this session)",
                                        self.adblocker.rule_count(),
                                        self.total_blocked
                                    ),
                                ).changed();
                                ui.add_space(6.0);
                                changed |= ui.checkbox(&mut self.settings.block_third_party_cookies, "Block third-party tracking cookies by default").changed();
                                ui.add_space(6.0);
                                changed |= ui.checkbox(&mut self.settings.send_do_not_track, "Send 'Do Not Track' (DNT) header with browsing traffic").changed();
                                ui.add_space(6.0);
                                changed |= ui.checkbox(&mut self.settings.https_only_mode, "HTTPS-Only Mode (always upgrade connections to HTTPS when available)").changed();
                                ui.add_space(6.0);
                                changed |= ui.checkbox(&mut self.settings.auto_reject_cookies, "Auto-reject annoying GDPR cookie consent banners").changed();
                                ui.add_space(6.0);
                                changed |= ui.checkbox(&mut self.settings.strip_tracking_params, "Strip tracking URL parameters (utm_*, fbclid, gclid, si, ref)").changed();
                                ui.add_space(6.0);
                                changed |= ui.checkbox(&mut self.settings.block_private_network, "Private Network / SSRF Shield (block custom Rust engine from reaching localhost/LAN/metadata IPs)").changed();
                                ui.add_space(6.0);
                                changed |= ui.checkbox(&mut self.settings.anti_fingerprinting_enabled, "Stealth Anti-Fingerprinting Shield (seeded canvas/audio/hardware protection + navigator.webdriver=false)").changed();
                                ui.add_space(6.0);
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new("Fingerprint Seed (0 = auto per profile):").size(12.0).color(p.text_muted));
                                    let mut seed_str = self.settings.fingerprint_seed.to_string();
                                    if ui.add(TextEdit::singleline(&mut seed_str).desired_width(110.0)).changed() {
                                        if let Ok(parsed) = seed_str.trim().parse::<u32>() {
                                            self.settings.fingerprint_seed = parsed;
                                            changed = true;
                                        }
                                    }
                                    if pill_chip(ui, "Apply Shield Now", p, false).clicked() {
                                        apply_persona_now = true;
                                    }
                                });
                                ui.add_space(10.0);
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(
                                        RichText::new(format!(
                                            "Filter List Subscriptions (EasyList + EasyPrivacy): {} extra rules loaded",
                                            self.adblocker.subscription_rule_count()
                                        ))
                                        .size(12.0)
                                        .color(p.text_muted),
                                    );
                                    if pill_chip(ui, "Refresh Filter Lists Now", p, false).clicked() {
                                        refresh_filter_lists_now = true;
                                    }
                                });
                                ui.add_space(10.0);
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new("Add Custom Block Domain:").size(12.0).color(p.text_muted));
                                    ui.add(
                                        TextEdit::singleline(&mut self.custom_adblock_rule_input)
                                            .desired_width(200.0)
                                            .hint_text("ads.example.com"),
                                    );
                                    if pill_chip(ui, "+ Block", p, false).clicked() && !self.custom_adblock_rule_input.trim().is_empty() {
                                        let rule = std::mem::take(&mut self.custom_adblock_rule_input).trim().to_ascii_lowercase();
                                        if !self.settings.adblock_custom_rules.contains(&rule) {
                                            self.settings.adblock_custom_rules.push(rule);
                                            changed = true;
                                        }
                                    }
                                });
                            });

                            section_card(ui, "ENCRYPTED DNS (DNS-OVER-HTTPS)", "Prevent ISP snooping on domain lookups.", &mut |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(RichText::new("DoH Provider:").strong());
                                    changed |= ui.selectable_value(&mut self.settings.doh_provider, DohPref::Off, "System Default").changed();
                                    changed |= ui.selectable_value(&mut self.settings.doh_provider, DohPref::Cloudflare, "Cloudflare (1.1.1.1)").changed();
                                    changed |= ui.selectable_value(&mut self.settings.doh_provider, DohPref::Quad9, "Quad9 (9.9.9.9)").changed();
                                    changed |= ui.selectable_value(&mut self.settings.doh_provider, DohPref::Google, "Google (8.8.8.8)").changed();
                                });
                            });

                            section_card(ui, "CLEAR BROWSING DATA", "Permanently remove local history or download records from this profile.", &mut |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    if pill_chip(ui, "Clear Browsing History", p, false).clicked() {
                                        clear_history_now = true;
                                    }
                                    if pill_chip(ui, "Clear Download History", p, false).clicked() {
                                        clear_downloads_now = true;
                                    }
                                });
                            });
                        }

                        SettingsTab::Performance => {
                            ui.label(RichText::new("Performance & Engine").size(22.0).strong().color(p.text));
                            ui.label(RichText::new("Dual-mode rendering engine, aggressive RAM savings, and DirectX 12 hardware settings.").size(12.5).color(p.text_muted));
                            ui.add_space(16.0);

                            section_card(ui, "RENDERING ENGINE (DUAL-MODE)", "Switch between full-compatibility WebView2 and Samarium's ultra-light pure-Rust engine.", &mut |ui| {
                                changed |= ui.checkbox(&mut self.settings.default_engine_webview2, "Use WebView2 as the default rendering engine (switch any tab to Rust anytime)").changed();
                                ui.add_space(6.0);
                                changed |= ui.checkbox(&mut self.settings.auto_webview2, "Auto-activate WebView2 for YouTube, Gmail, Discord, GitHub, Figma & heavy web apps").changed();
                            });

                            section_card(ui, "MEMORY SAVER & RAM CONTROL", "Automatically hibernate inactive tabs and reclaim Windows working-set RAM.", &mut |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new("Auto-Hibernate Inactive Tabs After:").strong());
                                    changed |= ui.add(egui::Slider::new(&mut self.settings.auto_hibernate_minutes, 5..=60).suffix(" min")).changed();
                                });
                                ui.add_space(10.0);
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(format!(
                                            "Open tabs: {}  •  Live WebView2 instances: {} (max 2, 30s auto-evict)",
                                            self.tabs.len(),
                                            self.webview_host.live_count()
                                        ))
                                        .size(12.0)
                                        .color(p.text_muted),
                                    );
                                });
                                ui.add_space(8.0);
                                if pill_chip(ui, "Free RAM Now (Hibernate Tabs & Trim Memory)", p, true).clicked() {
                                    free_ram_now = true;
                                }
                            });

                            section_card(ui, "GRAPHICS & HARDWARE", "DirectX 12 low-power GPU configuration.", &mut |ui| {
                                ui.label(RichText::new("GPU Backend: DirectX 12 (LowPower • MemoryUsage • Validation Off)").size(12.5).color(p.text));
                                ui.label(RichText::new("Networking: Native Windows Schannel TLS • IPv4 Bound • 90s HTTP Cache").size(12.0).color(p.text_muted));
                            });
                        }

                        SettingsTab::AiMcp => {
                            ui.label(RichText::new("AI & Universal MCP").size(22.0).strong().color(p.text));
                            ui.label(RichText::new("Configure built-in Gemini AI and connect Claude Code, Codex CLI, Cursor, Windsurf, or Antigravity.").size(12.5).color(p.text_muted));
                            ui.add_space(16.0);

                            section_card(ui, "BUILT-IN MULTI-AI ASSISTANT", "Choose Gemini, Claude, ChatGPT, Kimi, or any Custom OpenAI-compatible model (Ollama, OpenRouter, DeepSeek).", &mut |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(RichText::new("Active AI Provider:").strong());
                                    for &prov in AiProvider::all() {
                                        let sel = self.settings.ai_provider == prov;
                                        if pill_chip(ui, prov.name(), p, sel).clicked() && !sel {
                                            self.settings.ai_provider = prov;
                                            changed = true;
                                        }
                                    }
                                });
                                ui.add_space(10.0);
                                let prov = self.settings.ai_provider;
                                if prov == AiProvider::Gemini {
                                    ui.horizontal(|ui| {
                                        ui.label(RichText::new("Gemini API Key:").strong());
                                        changed |= ui.add(
                                            TextEdit::singleline(&mut self.settings.gemini_api_key)
                                                .password(true)
                                                .desired_width(340.0)
                                                .hint_text("Paste key from Google AI Studio (or set GEMINI_API_KEY)"),
                                        ).changed();
                                    });
                                    ui.add_space(8.0);
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(RichText::new("Model:").strong());
                                        for m in ["gemini-2.5-flash", "gemini-2.5-pro", "gemini-2.0-flash"] {
                                            let sel = self.settings.gemini_model == m;
                                            if pill_chip(ui, m, p, sel).clicked() && !sel {
                                                self.settings.gemini_model = m.to_string();
                                                changed = true;
                                            }
                                        }
                                    });
                                } else {
                                    ui.horizontal(|ui| {
                                        ui.label(RichText::new(format!("{} API Key:", prov.name())).strong());
                                        changed |= ui.add(
                                            TextEdit::singleline(&mut self.settings.ai_api_key)
                                                .password(true)
                                                .desired_width(340.0)
                                                .hint_text(format!("Paste key or set {}", prov.env_var_name())),
                                        ).changed();
                                    });
                                    ui.add_space(8.0);
                                    ui.horizontal(|ui| {
                                        ui.label(RichText::new("Model ID:").strong());
                                        changed |= ui.add(
                                            TextEdit::singleline(&mut self.settings.ai_model)
                                                .desired_width(260.0)
                                                .hint_text(prov.default_model()),
                                        ).changed();
                                    });
                                    if prov == AiProvider::CustomOpenAi {
                                        ui.add_space(8.0);
                                        ui.horizontal(|ui| {
                                            ui.label(RichText::new("Endpoint URL:").strong());
                                            changed |= ui.add(
                                                TextEdit::singleline(&mut self.settings.ai_base_url)
                                                    .desired_width(360.0)
                                                    .hint_text(prov.default_base_url()),
                                            ).changed();
                                        });
                                    }
                                }
                            });

                            section_card(ui, "UNIVERSAL MCP SERVER (HTTP + STDIO)", "Allow any MCP-compatible AI agent to inspect tabs, read pages, and control Samarium.", &mut |ui| {
                                ui.horizontal(|ui| {
                                    changed |= ui.checkbox(&mut self.settings.mcp_enabled, "Enable Local MCP Control Server").changed();
                                    ui.add_space(12.0);
                                    ui.label(
                                        RichText::new(format!(
                                            "● {} on 127.0.0.1:{} (Origin CSRF Guard Active)",
                                            if self.mcp_handle.running { "Running" } else { "Stopped" },
                                            self.mcp_handle.port
                                        ))
                                        .size(12.0)
                                        .color(if self.mcp_handle.running { p.success } else { p.text_muted }),
                                    );
                                });
                                ui.add_space(8.0);
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new("Optional Bearer Token:").strong());
                                    changed |= ui.add(
                                        TextEdit::singleline(&mut self.settings.mcp_auth_token)
                                            .password(true)
                                            .desired_width(300.0)
                                            .hint_text("Leave empty for local keyless access, or set SAMARIUM_MCP_TOKEN"),
                                    ).changed();
                                });
                                ui.add_space(8.0);
                                let port = self.mcp_handle.port;
                                let exe_path = std::env::current_exe()
                                    .map(|pb| pb.to_string_lossy().to_string())
                                    .unwrap_or_else(|_| "samarium.exe".to_string());
                                let claude_cmd = format!("claude mcp add --transport http samarium http://127.0.0.1:{port}/mcp");
                                let codex_cmd = format!("codex mcp add samarium -- \"{exe_path}\" --mcp-stdio");
                                let slim_cmd = format!("codex mcp add samarium -- \"{exe_path}\" --mcp-stdio --slim");
                                let json_cfg = format!(
                                    "{{\n  \"mcpServers\": {{\n    \"samarium\": {{\n      \"command\": \"{}\",\n      \"args\": [\"--mcp-stdio\"]\n    }}\n  }}\n}}",
                                    exe_path.replace('\\', "\\\\")
                                );
                                for (label, cmd) in [
                                    ("Copy Claude Code (HTTP)", claude_cmd),
                                    ("Copy Codex CLI (Stdio — 20 Tools)", codex_cmd),
                                    ("Copy Slim MCP (Stdio — 9 Core Tools)", slim_cmd),
                                    ("Copy Cursor / Claude Desktop JSON", json_cfg),
                                ] {
                                    if pill_chip(ui, label, p, false).clicked() {
                                        ctx.copy_text(cmd);
                                        copied_toast = Some(format!("Copied: {label}"));
                                    }
                                    ui.add_space(4.0);
                                }
                            });

                            section_card(ui, "PLAYWRIGHT / PUPPETEER CDP BRIDGE (OPT-IN)", "Expose WebView2's native Chrome DevTools Protocol port for Playwright & Puppeteer (0 = off).", &mut |ui| {
                                let eff_cdp = parse_cli_cdp_port().max(self.settings.cdp_remote_debugging_port);
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new("CDP Remote Debugging Port:").strong());
                                    let mut cdp_str = self.settings.cdp_remote_debugging_port.to_string();
                                    if ui.add(TextEdit::singleline(&mut cdp_str).desired_width(90.0).hint_text("9222")).changed() {
                                        if let Ok(port_val) = cdp_str.trim().parse::<u16>() {
                                            self.settings.cdp_remote_debugging_port = port_val;
                                            changed = true;
                                        }
                                    }
                                    if pill_chip(ui, "Apply CDP Port", p, false).clicked() {
                                        apply_persona_now = true;
                                    }
                                    if eff_cdp > 0 {
                                        let ws_ep = format!("http://127.0.0.1:{eff_cdp}");
                                        if pill_chip(ui, &format!("Copy {ws_ep}"), p, false).clicked() {
                                            ctx.copy_text(ws_ep);
                                            copied_toast = Some("Copied CDP endpoint URL".into());
                                        }
                                    }
                                });
                                ui.label(RichText::new("Tip: Launch with `samarium.exe --cdp-port 9222` to enable CDP for a single session.").size(11.5).color(p.text_muted));
                            });
                        }

                        SettingsTab::SyncProfiles => {
                            ui.label(RichText::new("Sync & Profiles").size(22.0).strong().color(p.text));
                            ui.label(RichText::new("Switch isolated browser profiles, sync encrypted data via Google Drive, and manage your password vault.").size(12.5).color(p.text_muted));
                            ui.add_space(16.0);

                            section_card(ui, "BROWSER PROFILES & ISOLATED PERSONAS", "Each profile uses its own isolated SQLite database AND separate WebView2 cookie/localStorage directory.", &mut |ui| {
                                let persona_preview = persona_from_settings(&self.settings, parse_cli_cdp_port());
                                ui.horizontal_wrapped(|ui| {
                                    let current = self
                                        .storage
                                        .as_ref()
                                        .map(|s| s.profile_name.clone())
                                        .unwrap_or_else(|| "Default".into());
                                    for prof in Storage::list_profiles() {
                                        let is_cur = prof.eq_ignore_ascii_case(&current);
                                        if pill_chip(ui, &prof, p, is_cur).clicked() && !is_cur {
                                            switch_to_profile = Some(prof);
                                        }
                                    }
                                    ui.add(TextEdit::singleline(&mut self.new_profile_name).hint_text("New profile…").desired_width(130.0));
                                    if pill_chip(ui, "+ Create", p, false).clicked() && !self.new_profile_name.trim().is_empty() {
                                        let name = std::mem::take(&mut self.new_profile_name);
                                        switch_to_profile = Some(name);
                                    }
                                });
                                ui.add_space(8.0);
                                ui.label(
                                    RichText::new(format!(
                                        "Isolated WebView2 storage dir: {}  •  Effective Fingerprint Seed: {}",
                                        persona_preview.sanitized_profile_dir(),
                                        persona_preview.effective_seed()
                                    ))
                                    .size(11.5)
                                    .color(p.text_muted),
                                );
                                ui.add_space(6.0);
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new("Profile Proxy URL:").strong());
                                    changed |= ui.add(
                                        TextEdit::singleline(&mut self.settings.profile_proxy)
                                            .desired_width(280.0)
                                            .hint_text("http://127.0.0.1:8080 or socks5://127.0.0.1:1080"),
                                    ).changed();
                                });
                                ui.add_space(6.0);
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new("Timezone Override:").strong());
                                    changed |= ui.add(
                                        TextEdit::singleline(&mut self.settings.profile_timezone)
                                            .desired_width(200.0)
                                            .hint_text("e.g. America/New_York or UTC"),
                                    ).changed();
                                    if pill_chip(ui, "Apply Persona & Reload WebView2", p, true).clicked() {
                                        apply_persona_now = true;
                                    }
                                });
                            });

                            section_card(ui, "GOOGLE DRIVE AES-256-GCM ENCRYPTED SYNC", "Zero-knowledge encrypted export/import of bookmarks, notes, and workspaces.", &mut |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new("Sync Folder:").strong());
                                    changed |= ui.add(TextEdit::singleline(&mut self.settings.sync_folder).desired_width(360.0)).changed();
                                });
                                ui.add_space(8.0);
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(RichText::new("Passphrase:").strong());
                                    ui.add(
                                        TextEdit::singleline(&mut self.sync_passphrase)
                                            .password(true)
                                            .desired_width(220.0)
                                            .hint_text("AES-256-GCM passphrase"),
                                    );
                                    if pill_chip(ui, "Export Sync", p, true).clicked() {
                                        if self.sync_passphrase.trim().is_empty() {
                                            self.show_toast("Enter a sync passphrase first");
                                        } else if let Some(store) = &self.storage {
                                            let path = PathBuf::from(&self.settings.sync_folder).join("samarium_sync.enc");
                                            match export_encrypted_sync(store, &self.workspaces, &self.sync_passphrase, &path) {
                                                Ok(n) => self.show_toast(format!("Encrypted {n} items to {}", path.display())),
                                                Err(e) => self.show_toast(format!("Sync export failed: {e}")),
                                            }
                                        }
                                    }
                                    if pill_chip(ui, "Import Sync", p, false).clicked() {
                                        if self.sync_passphrase.trim().is_empty() {
                                            self.show_toast("Enter a sync passphrase first");
                                        } else if let Some(store) = &self.storage {
                                            let path = PathBuf::from(&self.settings.sync_folder).join("samarium_sync.enc");
                                            match import_encrypted_sync(store, &self.sync_passphrase, &path) {
                                                Ok(bundle) => {
                                                    self.workspaces = bundle.workspaces;
                                                    self.show_toast(format!(
                                                        "Synced {} bookmarks & {} notes",
                                                        bundle.bookmarks.len(),
                                                        bundle.notes.len()
                                                    ));
                                                }
                                                Err(e) => self.show_toast(format!("Sync import failed: {e}")),
                                            }
                                        }
                                    }
                                });
                            });

                            section_card(ui, "BITWARDEN PASSWORD VAULT", "Import Bitwarden CSV exports and view saved logins locally.", &mut |ui| {
                                if pill_chip(ui, "Open Password Vault Sidebar →", p, false).clicked() {
                                    open_vault_now = true;
                                }
                            });
                        }

                        SettingsTab::ShortcutsAbout => {
                            ui.label(RichText::new("Shortcuts & About").size(22.0).strong().color(p.text));
                            ui.label(RichText::new("Keyboard navigation, shortcut reference, version details, and reset controls.").size(12.5).color(p.text_muted));
                            ui.add_space(16.0);

                            section_card(ui, "KEYBOARD SHORTCUTS", "Built for fast, keyboard-first browsing.", &mut |ui| {
                                changed |= ui.checkbox(
                                    &mut self.settings.vim_navigation,
                                    "Enable Vim-style keyboard navigation (j/k scroll, Shift+H/L back/fwd, / focus URL)",
                                ).changed();
                                ui.add_space(10.0);
                                for (keys, desc) in [
                                    ("Ctrl + L", "Focus address bar & select URL"),
                                    ("Ctrl + K", "Open Command Palette"),
                                    ("Ctrl + T / Ctrl + W", "Open new tab / Close active tab"),
                                    ("Ctrl + Shift + T", "Reopen last closed tab"),
                                    ("Ctrl + F", "Find in page with match counter"),
                                    ("Ctrl + / - / 0", "Zoom in / Zoom out / Reset zoom (per-site)"),
                                    ("Shift + Esc", "Open Samarium Task Manager (RAM & Tabs)"),
                                    ("Ctrl + Shift + N", "Open Private (Incognito) tab"),
                                    ("Ctrl + \\", "Toggle Split-Screen side-by-side view"),
                                    ("F12 / Ctrl + Shift + I", "Toggle DevTools (DOM, Console, Network, JSON)"),
                                    ("Alt + R", "Toggle Reader Mode"),
                                    ("Ctrl + Shift + S", "Capture Window Screenshot to Pictures\\Samarium\\"),
                                    ("Ctrl + H / B / J", "Open History / Bookmarks / Downloads"),
                                ] {
                                    ui.horizontal(|ui| {
                                        Frame::new()
                                            .fill(p.sidebar_bg)
                                            .stroke(Stroke::new(1.0_f32, p.border))
                                            .corner_radius(CornerRadius::same(5))
                                            .inner_margin(Margin::symmetric(7, 2))
                                            .show(ui, |ui| {
                                                ui.label(RichText::new(keys).font(FontId::monospace(11.0)).color(p.text));
                                            });
                                        ui.add_space(8.0);
                                        ui.label(RichText::new(desc).size(12.5).color(p.text_muted));
                                    });
                                    ui.add_space(4.0);
                                }
                            });

                            section_card(ui, "ABOUT SAMARIUM BROWSER", "Pure-Rust desktop browser for Windows.", &mut |ui| {
                                ui.horizontal(|ui| {
                                    if let Some(tex) = &self.app_logo_tex {
                                        ui.image((tex.id(), Vec2::new(40.0, 40.0)));
                                        ui.add_space(8.0);
                                    }
                                    ui.vertical(|ui| {
                                        ui.label(
                                            RichText::new(format!("Samarium Browser v{}", env!("CARGO_PKG_VERSION")))
                                                .strong()
                                                .size(15.0)
                                                .color(p.text),
                                        );
                                        ui.label(
                                            RichText::new("10-Crate Rust Workspace • DirectX 12 • WebView2 Dual-Mode • Universal MCP")
                                                .size(12.0)
                                                .color(p.text_muted),
                                        );
                                    });
                                });
                                ui.add_space(10.0);
                                changed |= ui.checkbox(&mut self.settings.auto_check_updates, "Automatically check GitHub Releases for updates on startup").changed();
                                ui.add_space(10.0);
                                ui.horizontal_wrapped(|ui| {
                                    if pill_chip(ui, "Check GitHub Releases", p, true).clicked() {
                                        *nav = Some("https://github.com/FaridBairamli/samarium-browser/releases".to_string());
                                    }
                                    if pill_chip(ui, "Open Task Manager (Shift+Esc)", p, false).clicked() {
                                        *nav = Some("samarium://tasks".to_string());
                                    }
                                    if pill_chip(ui, "Reset All Settings to Defaults", p, false).clicked() {
                                        reset_defaults_now = true;
                                    }
                                });
                            });
                        }
                    }
                });
            });

        if let Some(msg) = copied_toast {
            self.show_toast(msg);
        }
        if free_ram_now {
            self.hibernate_inactive_tabs();
            let keep_id = self.tabs.get(self.active_tab).map(|t| t.id);
            let evicted = self.webview_host.suspend_inactive(keep_id);
            trim_windows_working_set();
            self.show_toast(format!("Freed RAM (hibernated tabs & evicted {evicted} background views)"));
        }
        if clear_history_now {
            if let Some(store) = &self.storage {
                let _ = store.clear_history();
            }
            self.show_toast("Cleared browsing history");
        }
        if refresh_filter_lists_now {
            self.show_toast("Downloading EasyList & EasyPrivacy filter lists…");
            self.refresh_adblock_subscriptions(ctx);
        }
        if apply_persona_now {
            let persona = persona_from_settings(&self.settings, parse_cli_cdp_port());
            self.webview_host.switch_persona(persona);
            self.persist_settings(ctx);
            self.show_toast("Applied Persona / Shield / CDP settings to WebView2");
        }
        if clear_downloads_now {
            if let Some(store) = &self.storage {
                let _ = store.clear_downloads();
            }
            self.show_toast("Cleared download history");
        }
        if open_vault_now {
            self.right_panel.open = true;
            self.right_panel.active_tab = RightPanelTab::Vault;
        }
        if reset_defaults_now {
            let keep_key = self.settings.gemini_api_key.clone();
            let keep_profile = self.settings.active_profile.clone();
            self.settings = BrowserSettings::default();
            self.settings.gemini_api_key = keep_key;
            self.settings.active_profile = keep_profile;
            changed = true;
            self.show_toast("Reset settings to defaults");
        }
        if changed {
            self.persist_settings(ctx);
        }
        if let Some(prof) = switch_to_profile {
            self.switch_profile(&prof, ctx);
        }
    }
}

impl eframe::App for SamariumApp {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        if self.main_hwnd.is_none() {
            self.main_hwnd = hwnd_from_frame(frame);
        }
        // Reclaim Win32 keyboard focus from child WebView2 whenever user clicks in Samarium's chrome
        if ctx.input(|i| i.pointer.primary_pressed()) {
            if let Some(pos) = ctx.input(|i| i.pointer.interact_pos()) {
                if pos.y <= 46.0 || !self.active_viewport_rect.contains(pos) {
                    if let Some(hwnd) = self.main_hwnd {
                        reclaim_keyboard_focus(hwnd);
                    }
                }
            }
        }
        self.poll_worker_and_mcp(ctx);
        self.ensure_favicons(ctx);
        self.handle_shortcuts(ctx);
        self.handle_frameless_resize(ctx);
        self.render_stealth_top_bar(ctx);
        self.render_left_sidebar(ctx);
        self.render_find_bar(ctx);

        // Right Productivity Drawer (Multi-AI, Notes, Bitwarden Vault)
        let p = self.palette();
        let active_prov = self.settings.ai_provider;
        let has_key = match active_prov {
            AiProvider::Gemini => self.has_gemini_key(),
            AiProvider::CustomOpenAi => true,
            _ => !self.settings.ai_api_key.trim().is_empty()
                || std::env::var(active_prov.env_var_name()).is_ok(),
        };
        if let Some(action) = render_right_drawer(
            ctx,
            p,
            &mut self.right_panel,
            self.storage.as_ref(),
            active_prov,
            has_key,
        ) {
            match action {
                RightPanelAction::SwitchAiProvider(prov) => {
                    self.settings.ai_provider = prov;
                    self.persist_settings(ctx);
                    self.show_toast(format!("Switched AI to {}", prov.name()));
                }
                RightPanelAction::AskAi { prompt, all_tabs } => {
                    self.right_panel.ai_messages.push(AiMessage {
                        role: "You".into(),
                        text: prompt.clone(),
                    });
                    self.right_panel.ai_loading = true;
                    let prov_kind = match self.settings.ai_provider {
                        AiProvider::Gemini => AiProviderKind::Gemini,
                        AiProvider::Claude => AiProviderKind::Claude,
                        AiProvider::OpenAi => AiProviderKind::OpenAi,
                        AiProvider::Kimi => AiProviderKind::Kimi,
                        AiProvider::CustomOpenAi => AiProviderKind::CustomOpenAi,
                    };
                    let key = if self.settings.ai_provider == AiProvider::Gemini {
                        self.settings.gemini_api_key.clone()
                    } else {
                        self.settings.ai_api_key.clone()
                    };
                    let model = if self.settings.ai_provider == AiProvider::Gemini {
                        self.settings.gemini_model.clone()
                    } else {
                        self.settings.ai_model.clone()
                    };
                    let base_url = self.settings.ai_base_url.clone();
                    let context_block = if all_tabs {
                        let mut buf = String::from("Open Workspace Tabs:\n");
                        for (i, t) in self
                            .tabs
                            .iter()
                            .filter(|t| t.workspace_id == self.active_workspace_id)
                            .enumerate()
                        {
                            let snippet: String = t.extracted_markdown().chars().take(1800).collect();
                            buf.push_str(&format!(
                                "\n--- Tab {}: {} ({}) ---\n{}\n",
                                i + 1,
                                t.title,
                                t.url,
                                snippet
                            ));
                        }
                        buf
                    } else {
                        let tab = &self.tabs[self.active_tab];
                        format!(
                            "Active Page Title: {}\nActive Page URL: {}\n\n{}",
                            tab.title,
                            tab.url,
                            tab.extracted_markdown()
                        )
                    };
                    let tx = self.tx.clone();
                    let egui_ctx = ctx.clone();

                    std::thread::spawn(move || {
                        let res = ask_ai(
                            prov_kind,
                            &key,
                            &model,
                            &base_url,
                            &context_block,
                            &prompt,
                        )
                        .map_err(|e| e.to_string());
                        let _ = tx.send(WorkerEvent::GeminiReply(res));
                        egui_ctx.request_repaint();
                    });
                }
                RightPanelAction::ClipActivePage => {
                    let tab = &self.tabs[self.active_tab];
                    let snippet: String = tab.extracted_markdown().chars().take(2000).collect();
                    if let Some(store) = &self.storage {
                        let _ = store.add_note(&tab.title, &snippet, &tab.url);
                        self.show_toast(format!("Clipped Markdown: \"{}\"", truncate(&tab.title, 26)));
                    }
                }
                RightPanelAction::Toast(msg) => self.show_toast(msg),
            }
        }

        // Bottom DevTools Drawer
        let active_doc = match &self.tabs[self.active_tab].state {
            PageState::Ready { doc, .. } => Some(doc),
            _ => None,
        };
        let console_logs = self.tabs[self.active_tab].console_logs.clone();
        let network_logs = self.tabs[self.active_tab].network_logs.clone();
        if let Some(code) = render_devtools_panel(
            ctx,
            p,
            &mut self.devtools,
            active_doc,
            &console_logs,
            &network_logs,
        ) {
            self.eval_js_in_active_tab(&code, ctx);
        }

        self.render_content(ctx);
        self.render_suggestions_dropdown(ctx);
        self.render_tab_context_menu(ctx);
        self.render_site_popover(ctx);
        self.render_extensions_popover(ctx);
        self.render_mcp_popover(ctx);
        self.render_downloads_popover(ctx);
        self.render_screenshot_popover(ctx);
        self.render_command_palette(ctx);
        self.render_toast(ctx);

        // Sync native WebView2 child surface with active viewport (hiding whenever an overlay is open)
        let overlay_open = self.show_command_palette
            || self.show_site_popover
            || self.show_extensions_popover
            || self.show_mcp_popover
            || self.show_downloads_popover
            || self.show_screenshot_popover
            || self.show_suggestions
            || self.tab_context_menu.is_some();
        let active_zoom = self.active_site_zoom();
        let active_tab = &self.tabs[self.active_tab];
        if active_tab.use_webview2
            && !active_tab.reader_mode
            && !active_tab.url.starts_with("samarium://")
            && !overlay_open
            && self.active_viewport_rect.width() > 40.0
            && self.active_viewport_rect.height() > 40.0
        {
            if let Err(err) = self.webview_host.show_for_tab(
                active_tab.id,
                &active_tab.url,
                self.active_viewport_rect,
                active_zoom,
                frame,
            ) {
                let msg = err;
                self.tabs[self.active_tab].use_webview2 = false;
                self.show_toast(msg);
            } else if let Some(hwnd) = self.main_hwnd {
                // Clip WebView2's left edge smoothly under the sliding sidebar with ZERO webpage resize/reflow!
                let extra_logical = if self.settings.sidebar_auto_collapse {
                    (self.sidebar_anim_w - 52.0).max(0.0)
                } else {
                    0.0
                };
                let clip_px = (extra_logical * ctx.pixels_per_point()).round() as i32;
                if clip_px != self.last_wv_clip_px {
                    clip_child_webviews_left(hwnd, clip_px);
                    self.last_wv_clip_px = clip_px;
                }
            }
        } else {
            self.webview_host.hide_all();
            if self.last_wv_clip_px != 0 {
                if let Some(hwnd) = self.main_hwnd {
                    clip_child_webviews_left(hwnd, 0);
                }
                self.last_wv_clip_px = 0;
            }
        }
    }

    fn on_exit(&mut self) {
        self.persist_session();
    }
}

/// Pure-vector Extensions icon (4-quadrant puzzle/module grid, zero missing-glyph boxes).
fn extensions_bar_btn(ui: &mut egui::Ui, p: Palette, active: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(22.0, 22.0), Sense::click());
    if active {
        ui.painter().rect_filled(rect, CornerRadius::same(6), p.surface_active);
    } else if resp.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(6), p.surface_hover);
    }
    let col = if active || resp.hovered() {
        p.text
    } else {
        p.text_muted
    };
    let c = rect.center();
    let s = 4.2_f32;
    let gap = 1.4_f32;
    // 3 solid squares + 1 slightly offset accent square (classic extensions/modules silhouette)
    let r1 = Rect::from_min_size(Pos2::new(c.x - gap - s, c.y - gap - s), Vec2::splat(s));
    let r2 = Rect::from_min_size(Pos2::new(c.x + gap, c.y - gap - s - 0.8), Vec2::splat(s));
    let r3 = Rect::from_min_size(Pos2::new(c.x - gap - s, c.y + gap), Vec2::splat(s));
    let r4 = Rect::from_min_size(Pos2::new(c.x + gap, c.y + gap), Vec2::splat(s));
    for r in [r1, r3, r4] {
        ui.painter().rect_filled(r, CornerRadius::same(1), col);
    }
    ui.painter().rect_stroke(r2, CornerRadius::same(1), Stroke::new(1.2_f32, col), StrokeKind::Inside);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    resp
}

/// Computes a position along an L-shaped rounded-corner track ("train rail")
/// turning smoothly from a vertical column at `x0` into a horizontal row at `y0`.
fn l_track_pos(s: f32, x0: f32, y0: f32, r: f32) -> Pos2 {
    let arc_len = std::f32::consts::FRAC_PI_2 * r;
    if s < -arc_len {
        Pos2::new(x0, (y0 - r) + (s + arc_len))
    } else if s <= 0.0 {
        let u = (s + arc_len) / arc_len;
        let angle = u * std::f32::consts::FRAC_PI_2;
        Pos2::new((x0 + r) - r * angle.cos(), (y0 - r) + r * angle.sin())
    } else {
        Pos2::new((x0 + r) + s, y0)
    }
}

fn doh_from_pref(pref: DohPref) -> DohProvider {
    match pref {
        DohPref::Off => DohProvider::Off,
        DohPref::Cloudflare => DohProvider::Cloudflare,
        DohPref::Quad9 => DohProvider::Quad9,
        DohPref::Google => DohProvider::Google,
    }
}

fn parse_cli_cdp_port() -> u16 {
    let args: Vec<String> = std::env::args().collect();
    for (i, a) in args.iter().enumerate() {
        if let Some(val) = a.strip_prefix("--cdp-port=") {
            if let Ok(p) = val.parse::<u16>() {
                return p;
            }
        }
        if a == "--cdp-port" {
            if let Some(next) = args.get(i + 1) {
                if let Ok(p) = next.parse::<u16>() {
                    return p;
                }
            }
        }
    }
    0
}

fn persona_from_settings(settings: &BrowserSettings, cli_cdp_port: u16) -> PersonaConfig {
    PersonaConfig {
        profile_name: settings.active_profile.clone(),
        proxy: settings.profile_proxy.clone(),
        timezone: settings.profile_timezone.clone(),
        anti_fingerprinting: settings.anti_fingerprinting_enabled,
        fingerprint_seed: settings.fingerprint_seed,
        cdp_port: if cli_cdp_port > 0 {
            cli_cdp_port
        } else {
            settings.cdp_remote_debugging_port
        },
    }
}

fn filter_lists_dir() -> Option<PathBuf> {
    directories::ProjectDirs::from("dev", "Samarium", "SamariumBrowser")
        .map(|p| p.data_dir().join("filter_lists"))
}

fn load_cached_filter_lists() -> Vec<String> {
    let Some(dir) = filter_lists_dir() else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut lists = Vec::new();
    for entry in entries.flatten() {
        let p = entry.path();
        if p.extension().is_some_and(|e| e == "txt") {
            if let Ok(content) = std::fs::read_to_string(&p) {
                if !content.is_empty() {
                    lists.push(content);
                }
            }
        }
    }
    lists
}

// Keep PluginManifest imported cleanly for future plugin creation UI
#[allow(dead_code)]
fn _manifest_ref(_: &PluginManifest) {}
