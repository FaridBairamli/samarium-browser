#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod media_ai_tools;
mod nav_tools;
mod panels;
mod privacy_tools;
mod servo_backend;
mod storage_tools;
mod tab_ops;
mod theme;
mod webview_host;
mod win32_desktop;
mod win32_utils;

use base64::Engine as _;
use browser_ai::{
    ask_ai, check_github_update, start_control_server, AiProviderKind, BrowserSnapshot,
    ControlServerHandle, LinkSummary, McpToolReply, RemoteCommand, TabSummary, UpdateInfo,
};
use browser_plugins::{PluginHost, PluginManifest};
use browser_storage::import::{
    detect_installed_browsers, import_chromium_bookmarks_json, import_chromium_history_db,
    import_netscape_bookmarks_html,
};
use browser_storage::sync::{export_encrypted_sync, import_encrypted_sync};
use browser_storage::{
    AiPromptTemplate, AiProvider, AutofillIdentity, AutoplayPolicy, BrowserSettings,
    CustomSearchEngine, DohPref, HostOverrideRule, MediaQueueItem, NewTabMode, SavedSession,
    SavedTab, SearchEnginePref, SidebarWebPanel, SiteBoost, StartupMode, Storage, TabPosition,
    ThemePreset, Workspace, WorkspaceRouteRule,
};
use eframe::egui;
use egui::{
    Align, Color32, ColorImage, CornerRadius, CursorIcon, FontId, Frame, Key, Layout, Margin, Pos2,
    Rect, ResizeDirection, RichText, ScrollArea, Sense, Stroke, StrokeKind, TextEdit,
    TextureHandle, TextureOptions, Vec2, ViewportCommand,
};
use engine_css::{compute_styles_with_media, parse_stylesheet, MediaContext, StyledTree};
use engine_html::{parse_html, Document, NodeKind};
use engine_js::{matches_url_pattern, ConsoleLevel, JsConsoleEntry, JsRuntime};
use engine_layout::{layout_document, LayoutOutput};
use engine_net::{
    resolve_input, resolve_url, strip_tracking_params, AdBlocker, DnsLookupResult, DohProvider,
    HttpClient, ProxyTestResult, SearchEngine, TlsCertInfo,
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
    window_control_btn, window_control_btn_ex, Palette, WinControlKind,
};
use webview_host::{should_auto_webview, PersonaConfig, WebViewHost, WebViewIpcEvent, WebViewSlot};
use win32_utils::{
    clip_child_webviews_left, clip_child_webviews_right, get_clipboard_text, get_process_memory_mb,
    hwnd_from_frame, is_win_key_down, reclaim_keyboard_focus, set_clipboard_text, snap_window,
    start_window_drag, trim_windows_working_set, SnapDirection,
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
    let raw_args: Vec<String> = std::env::args().collect();

    // #98 Headless CLI Reader Mode (`samarium.exe --fetch <URL> [--dump markdown|text|ax|html]`)
    if let Some(code) = servo_backend::maybe_run_headless_cli(&raw_args) {
        std::process::exit(code);
    }

    // Universal MCP stdio bridge mode for Claude Code, Codex CLI, Cursor, Claude Desktop, Windsurf, etc.
    if raw_args.iter().any(|a| a == "--mcp-stdio") {
        let slim = raw_args.iter().any(|a| a == "--slim");
        let no_screenshots = raw_args.iter().any(|a| a == "--no-screenshots" || a == "--text-only");
        browser_ai::run_mcp_stdio_bridge(47777, slim, no_screenshots);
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
        redirect_chain: Vec<(u16, String)>,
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
    DownloadProgress {
        id: u64,
        received: u64,
        total: u64,
    },
    DownloadFinished {
        id: u64,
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
    DnsResult(DnsLookupResult),
    ProxyTestDone(ProxyTestResult),
    TlsCertDone(TlsCertInfo),
    BreachCheckDone(Result<u64, String>),
    FeedsLoaded(Vec<media_ai_tools::FeedArticle>),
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
    disposable: bool,
    reader_mode: bool,
    use_webview2: bool,
    workspace_id: String,
    group: Option<String>,
    container: Option<String>,
    audio_playing: bool,
    muted: bool,
    blocked_count: usize,
    last_load_ms: Option<u64>,
    history: Vec<String>,
    history_index: usize,
    request_id: u64,
    scroll_offset_y: f32,
    pending_scroll_restore: Option<f32>,
    console_logs: Vec<JsConsoleEntry>,
    network_logs: Vec<NetworkLogEntry>,
    redirect_chain: Vec<(u16, String)>,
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
            disposable: false,
            reader_mode: false,
            use_webview2: false,
            workspace_id,
            group: None,
            container: None,
            audio_playing: false,
            muted: false,
            blocked_count: 0,
            last_load_ms: None,
            history: vec![initial_url],
            history_index: 0,
            request_id: 0,
            scroll_offset_y: 0.0,
            pending_scroll_restore: None,
            console_logs: Vec::new(),
            network_logs: Vec::new(),
            redirect_chain: Vec::new(),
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
        "samarium://settings/search" => Some("Search Engine Manager".to_string()),
        "samarium://privacy" => Some("Privacy & Fingerprint Audit".to_string()),
        "samarium://themes" => Some("Boosts & Themes Marketplace".to_string()),
        "samarium://feeds" => Some("RSS / Atom Feed Reader".to_string()),
        "samarium://tasks" => Some("Task Manager".to_string()),
        _ => None,
    }
}

enum CommandAction {
    SwitchTab(usize),
    NewTab,
    NewPrivateTab,
    ToggleSplitScreen,
    SplitGrid(usize),
    CloseSplitPanes,
    ToggleWebPanel,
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
    CloseOtherTabs,
    CloseDuplicateTabs,
    AutoGroupTabs,
    DetachActiveTab,
    OpenSessionsModal,
    NewContainerTab(String),
    ShowQrCode,
    ExportPdf,
    FullPageScreenshot,
    CopyCleanUrl,
    ToggleBreadcrumbs,
    ToggleFullscreen,
    ShareActivePage,
    HideToTray,
    OpenQuickSearch,
    NewDisposableTab,
    ToggleTorProxy,
    InspectTlsCert,
    TriggerPanic,
    StartElementZapper,
    ToggleAutoDarkMode,
    OpenMediaHub,
    AddToMediaQueue,
    ArchiveMhtml,
    ArchiveMarkdown,
    OpenUrl(String),
    SwitchWorkspace(String),
}

#[derive(Debug, Clone)]
struct PageContextMenuState {
    tab_id: u64,
    pos: Pos2,
    href: Option<String>,
    selection: String,
    img_src: Option<String>,
}

#[derive(Debug, Clone)]
struct PipHudState {
    tab_id: u64,
    paused: bool,
    muted: bool,
    rate: f32,
    current_time: f32,
    duration: f32,
    title: String,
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
            SettingsTab::Privacy => "●",
            SettingsTab::Performance => "»",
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
    split_tabs: Vec<usize>,
    split_ratio: f32,
    split_v_ratio: f32,
    active_web_panel: Option<String>,
    web_panel_width: f32,
    adding_web_panel: bool,
    new_panel_title: String,
    new_panel_url: String,
    frame_webview_slots: Vec<(u64, String, Rect, u32, Option<String>)>,
    last_wv_clip_right_px: i32,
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
    force_reclip_until: Option<Instant>,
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
    mru_tab_ids: Vec<u64>,
    show_mru_switcher: bool,
    mru_selected: usize,
    selected_tabs: HashSet<u64>,
    selection_anchor_tab: Option<u64>,
    last_sidebar_wheel_switch: Option<Instant>,
    collapsed_groups: HashSet<String>,
    new_auto_pin_input: String,
    new_hib_exclude_input: String,
    new_route_domain_input: String,
    new_route_ws_id: String,
    new_workspace_icon: String,
    is_detached_window: bool,
    show_sessions_modal: bool,
    new_session_name: String,
    pip_state: Option<PipHudState>,
    mouse_gesture: nav_tools::MouseGestureTracker,
    show_qr_modal: bool,
    page_context_menu: Option<PageContextMenuState>,
    omnibox_context_menu: Option<Pos2>,
    show_crash_recovery: bool,
    show_breadcrumbs_bar: bool,
    dns_modal_result: Option<DnsLookupResult>,
    clipboard_banner_url: Option<String>,
    last_seen_clipboard: String,
    last_clipboard_poll: Instant,
    show_redirect_popover: bool,
    new_engine_name: String,
    new_engine_kw: String,
    new_engine_url: String,
    import_file_path: String,
    win32_initialized: bool,
    is_fullscreen: bool,
    show_quick_search_bar: bool,
    quick_search_query: String,
    last_quick_search_trigger: Option<Instant>,
    last_window_dpi: u32,
    last_applied_ui_zoom: f32,
    detected_screen_ppi: f32,
    last_theme_poll: Instant,
    history_group_mode: storage_tools::HistoryGroupMode,
    history_paused_until: Option<Instant>,
    history_paused_until_restart: bool,
    delete_domain_input: String,
    active_downloads: Vec<storage_tools::ActiveDownloadState>,
    next_download_id: u64,
    sha256_expected: String,
    sha256_results: HashMap<i64, String>,
    ram_history_mb: Vec<f32>,
    last_perf_sample: Instant,
    media_device_active: Option<(u64, String)>,
    cookie_jar_entries: Vec<(String, String)>,
    tls_cert_modal: Option<TlsCertInfo>,
    proxy_test_result: Option<ProxyTestResult>,
    breach_password_input: String,
    breach_result_msg: Option<String>,
    generated_password: String,
    new_burn_domain_input: String,
    new_host_domain_input: String,
    new_host_ip_input: String,
    vault_unlocked: bool,
    last_user_activity: Instant,
    new_boost_name: String,
    new_boost_domain: String,
    new_boost_css: String,
    new_id_label: String,
    new_id_name: String,
    new_id_email: String,
    new_id_phone: String,
    new_id_addr: String,
    rss_articles: Vec<media_ai_tools::FeedArticle>,
    new_feed_url_input: String,
    show_media_hub: bool,
    agent_last_action: Option<(String, Instant)>,
    pending_mcp_approval: Option<(String, RemoteCommand)>,
    servo_backend: servo_backend::ServoBackend,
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
    mcp_no_screenshots: Arc<std::sync::atomic::AtomicBool>,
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
        // #198 Auto-Purge History Older Than N Days on startup
        if settings.history_retention_days > 0 {
            if let Some(s) = &storage {
                let _ = s.purge_history_older_than_days(settings.history_retention_days);
            }
        }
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

        let mut http = HttpClient::with_full_config(
            doh_from_pref(settings.doh_provider),
            settings.block_third_party_cookies,
            settings.block_private_network,
            Some(if settings.tor_proxy_enabled {
                "socks5h://127.0.0.1:9050"
            } else {
                settings.profile_proxy.as_str()
            }),
        );
        http.set_network_controls(
            settings.bandwidth_limit_kbps,
            settings.disk_cache_enabled,
            &settings.referrer_policy,
            settings.spoof_sec_ch_ua,
        );
        privacy_tools::apply_cpu_limiter(settings.cpu_limit_percent);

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
        let mcp_no_screenshots = Arc::new(std::sync::atomic::AtomicBool::new(
            settings.mcp_no_screenshots,
        ));
        let wake_ctx = cc.egui_ctx.clone();
        let mcp_handle = if settings.mcp_enabled {
            start_control_server(
                settings.mcp_port,
                mcp_snapshot.clone(),
                mcp_tx,
                mcp_auth_token.clone(),
                mcp_no_screenshots.clone(),
                Arc::new(move || wake_ctx.request_repaint()),
            )
        } else {
            ControlServerHandle {
                port: settings.mcp_port,
                running: false,
            }
        };

        let (cli_detached, cli_url, cli_container) = parse_cli_launch_args();
        let unclean_prev_exit = !cli_detached && nav_tools::check_and_arm_crash_sentinel();
        webview_host.set_download_dir(&settings.download_dir);
        let init_clip = get_clipboard_text().unwrap_or_default();
        let app_logo_tex = decode_image_to_color_image(APP_LOGO_PNG)
            .map(|img| cc.egui_ctx.load_texture("samarium-app-logo", img, TextureOptions::LINEAR));

        let mut app = Self {
            tabs: Vec::new(),
            active_tab: 0,
            split_tabs: Vec::new(),
            split_ratio: 0.5,
            split_v_ratio: 0.5,
            active_web_panel: None,
            web_panel_width: 360.0,
            adding_web_panel: false,
            new_panel_title: String::new(),
            new_panel_url: String::new(),
            frame_webview_slots: Vec::new(),
            last_wv_clip_right_px: 0,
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
            force_reclip_until: None,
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
            mru_tab_ids: Vec::new(),
            show_mru_switcher: false,
            mru_selected: 0,
            selected_tabs: HashSet::new(),
            selection_anchor_tab: None,
            last_sidebar_wheel_switch: None,
            collapsed_groups: HashSet::new(),
            new_auto_pin_input: String::new(),
            new_hib_exclude_input: String::new(),
            new_route_domain_input: String::new(),
            new_route_ws_id: "work".to_string(),
            new_workspace_icon: "●".to_string(),
            is_detached_window: cli_detached,
            show_sessions_modal: false,
            new_session_name: String::new(),
            pip_state: None,
            mouse_gesture: nav_tools::MouseGestureTracker::default(),
            show_qr_modal: false,
            page_context_menu: None,
            omnibox_context_menu: None,
            show_crash_recovery: unclean_prev_exit,
            show_breadcrumbs_bar: false,
            dns_modal_result: None,
            clipboard_banner_url: None,
            last_seen_clipboard: init_clip,
            last_clipboard_poll: Instant::now(),
            show_redirect_popover: false,
            new_engine_name: String::new(),
            new_engine_kw: String::new(),
            new_engine_url: String::new(),
            import_file_path: String::new(),
            win32_initialized: false,
            is_fullscreen: false,
            show_quick_search_bar: false,
            quick_search_query: String::new(),
            last_quick_search_trigger: None,
            last_window_dpi: 96,
            last_applied_ui_zoom: 1.0,
            detected_screen_ppi: 96.0,
            last_theme_poll: Instant::now(),
            history_group_mode: storage_tools::HistoryGroupMode::Timeline,
            history_paused_until: None,
            history_paused_until_restart: false,
            delete_domain_input: String::new(),
            active_downloads: Vec::new(),
            next_download_id: 1,
            sha256_expected: String::new(),
            sha256_results: HashMap::new(),
            ram_history_mb: Vec::new(),
            last_perf_sample: Instant::now(),
            media_device_active: None,
            cookie_jar_entries: Vec::new(),
            tls_cert_modal: None,
            proxy_test_result: None,
            breach_password_input: String::new(),
            breach_result_msg: None,
            generated_password: privacy_tools::generate_strong_password(18, true),
            new_burn_domain_input: String::new(),
            new_host_domain_input: String::new(),
            new_host_ip_input: String::new(),
            vault_unlocked: !settings.windows_hello_lock_enabled,
            last_user_activity: Instant::now(),
            new_boost_name: String::new(),
            new_boost_domain: String::new(),
            new_boost_css: "body { font-family: 'Segoe UI', sans-serif !important; }".to_string(),
            new_id_label: String::new(),
            new_id_name: String::new(),
            new_id_email: String::new(),
            new_id_phone: String::new(),
            new_id_addr: String::new(),
            rss_articles: Vec::new(),
            new_feed_url_input: String::new(),
            show_media_hub: false,
            agent_last_action: None,
            pending_mcp_approval: None,
            servo_backend: servo_backend::ServoBackend::new(),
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
            mcp_no_screenshots,
            mcp_handle,
            pending_rpc: HashMap::new(),
            next_rpc_id: 1,
        };

        app.webview_host.sync_plugins(&app.plugin_host.plugins);
        if let Some(launch_url) = cli_url {
            let ws = app.active_workspace_id.clone();
            let resolved = resolve_input(&launch_url, app.search_engine());
            let idx = app.open_tab_internal(resolved.clone(), ws, false, true);
            app.tabs[idx].container = cli_container;
            if !resolved.starts_with("samarium://") {
                let use_wv2 = app.settings.default_engine_webview2
                    || (app.settings.auto_webview2 && should_auto_webview(&resolved));
                app.tabs[idx].use_webview2 = use_wv2;
                if use_wv2 {
                    app.tabs[idx].state = PageState::Internal;
                } else {
                    app.start_fetch(idx, resolved, &cc.egui_ctx);
                }
            }
            app.sync_address_bar();
        } else {
            app.restore_session_or_newtab(&cc.egui_ctx);
        }
        app.update_mcp_snapshot();
        app
    }

    fn restore_session_or_newtab(&mut self, ctx: &egui::Context) {
        self.tabs.clear();
        self.split_tabs.clear();
        let restored = self
            .storage
            .as_ref()
            .and_then(|s| s.load_session().ok().flatten());

        if let Some(session) = restored {
            if !session.workspaces.is_empty() {
                self.workspaces = session.workspaces;
                // Auto-migrate legacy missing-glyph workspace icons to Segoe-safe glyphs
                for ws in &mut self.workspaces {
                    match ws.icon.as_str() {
                        "◆" | "" => ws.icon = "●".to_string(),
                        "⚡" => ws.icon = "★".to_string(),
                        "🔒" => ws.icon = "•".to_string(),
                        _ => {}
                    }
                }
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
                    self.tabs[idx].group = saved.group;
                    self.tabs[idx].container = saved.container;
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
        if let Some(ws) = self
            .workspaces
            .iter()
            .find(|w| w.id == self.active_workspace_id)
        {
            let preset = ws.theme_override.unwrap_or(self.settings.theme);
            let mut pal = Palette::from_preset(preset);
            if ws.id != "personal" || ws.theme_override.is_some() {
                pal = pal.with_workspace_accent(ws.color_rgb);
            }
            return pal;
        }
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
            self.record_mru(id);
            self.sync_address_bar();
        }
        idx
    }

    fn record_mru(&mut self, tab_id: u64) {
        let live: HashSet<u64> = self.tabs.iter().map(|t| t.id).collect();
        tab_ops::touch_mru(&mut self.mru_tab_ids, tab_id, &live);
    }

    fn tab_metas(&self) -> Vec<tab_ops::TabMeta> {
        self.tabs
            .iter()
            .map(|t| tab_ops::TabMeta {
                id: t.id,
                url: t.url.clone(),
                pinned: t.pinned,
                workspace_id: t.workspace_id.clone(),
            })
            .collect()
    }

    fn workspace_ordered_tab_indices(&self) -> Vec<usize> {
        self.tabs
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
            .collect()
    }

    fn apply_smart_tab_rules(&mut self, idx: usize, follow_workspace: bool) {
        let Some(url) = self.tabs.get(idx).map(|t| t.url.clone()) else {
            return;
        };
        if url.starts_with("samarium://") {
            return;
        }

        // #104 Domain Auto-Pin Rules
        if !self.tabs[idx].pinned && tab_ops::matches_domain_rule(&url, &self.settings.auto_pin_domains) {
            self.tabs[idx].pinned = true;
            self.show_toast(format!("Auto-pinned {}", domain_from_url(&url)));
        }

        // #108 Workspace Auto-Routing Rules
        let valid_ws_ids: Vec<String> = self.workspaces.iter().map(|w| w.id.clone()).collect();
        if let Some(target_ws) = tab_ops::resolve_workspace_route(
            &url,
            &self.settings.workspace_routing_rules,
            &valid_ws_ids,
        ) {
            if self.tabs[idx].workspace_id != target_ws {
                self.tabs[idx].workspace_id = target_ws.clone();
                if follow_workspace && idx == self.active_tab {
                    self.active_workspace_id = target_ws.clone();
                }
                let ws_name = self
                    .workspaces
                    .iter()
                    .find(|w| w.id == target_ws)
                    .map(|w| w.name.clone())
                    .unwrap_or(target_ws);
                self.show_toast(format!("Routed {} -> {ws_name}", domain_from_url(&url)));
            }
        }

        // #8 Auto Tab Grouping ("Tab Islands")
        if self.settings.auto_tab_grouping && !self.tabs[idx].pinned {
            let ws = self.tabs[idx].workspace_id.clone();
            let metas = self.tab_metas();
            let assignments = tab_ops::auto_group_tabs_by_domain(&metas, &ws);
            for (tid, grp) in assignments {
                if let Some(t) = self.tabs.iter_mut().find(|t| t.id == tid) {
                    if t.group.is_none() {
                        t.group = Some(grp);
                    }
                }
            }
        }
    }

    fn auto_group_active_workspace(&mut self) {
        let ws = self.active_workspace_id.clone();
        let metas = self.tab_metas();
        let assignments = tab_ops::auto_group_tabs_by_domain(&metas, &ws);
        let mut grouped = 0usize;
        for (tid, grp) in assignments {
            if let Some(t) = self.tabs.iter_mut().find(|t| t.id == tid) {
                t.group = Some(grp);
                grouped += 1;
            }
        }
        self.persist_session();
        if grouped > 0 {
            self.show_toast(format!("Grouped {grouped} tab(s) into Tab Islands"));
        } else {
            self.show_toast("No duplicate-domain tabs to group in this workspace");
        }
    }

    fn open_background_tab(&mut self, url: String, is_private: bool, ctx: &egui::Context) {
        let ws = self.active_workspace_id.clone();
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        let mut tab = Tab::new(id, url.clone(), ws, is_private);
        let insert_at = (self.active_tab + 1).min(self.tabs.len());
        let use_wv2 = !url.starts_with("samarium://")
            && (self.settings.default_engine_webview2
                || (self.settings.auto_webview2 && should_auto_webview(&url)));
        if use_wv2 {
            tab.use_webview2 = true;
            tab.state = PageState::Internal;
        }
        self.tabs.insert(insert_at, tab);
        for st in &mut self.split_tabs {
            if insert_at <= *st {
                *st += 1;
            }
        }
        if !url.starts_with("samarium://") && !use_wv2 {
            self.start_fetch(insert_at, url.clone(), ctx);
        } else if !url.starts_with("samarium://") && !is_private {
            if let Some(store) = &self.storage {
                let _ = store.record_visit(&url, &self.tabs[insert_at].title);
            }
        }
        self.apply_smart_tab_rules(insert_at, false);
        self.persist_session();
        self.update_mcp_snapshot();
        self.show_toast(format!("Opened in background: {}", domain_from_url(&url)));
    }

    fn open_link_in_split(&mut self, url: String, is_private: bool, ctx: &egui::Context) {
        let ws = self.active_workspace_id.clone();
        let idx = self.open_tab_internal(url.clone(), ws, is_private, false);
        if !url.starts_with("samarium://") {
            let use_wv2 = self.settings.default_engine_webview2
                || (self.settings.auto_webview2 && should_auto_webview(&url));
            self.tabs[idx].use_webview2 = use_wv2;
            if use_wv2 {
                self.tabs[idx].state = PageState::Internal;
                let tid = self.tabs[idx].id;
                self.webview_host.navigate(tid, &url);
            } else {
                self.start_fetch(idx, url.clone(), ctx);
            }
        }
        self.add_tab_to_split(idx, ctx);
        self.persist_session();
        self.update_mcp_snapshot();
        self.show_toast(format!("Opened in Split-Screen: {}", domain_from_url(&url)));
    }

    fn add_tab_to_split(&mut self, idx: usize, ctx: &egui::Context) {
        if idx >= self.tabs.len() || idx == self.active_tab {
            return;
        }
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
        if !self.split_tabs.contains(&idx) {
            if self.split_tabs.len() >= 3 {
                self.split_tabs.pop();
            }
            self.split_tabs.push(idx);
        }
    }

    fn set_split_pane_count(&mut self, total_panes: usize, ctx: &egui::Context) {
        let wanted_extra = total_panes.saturating_sub(1).min(3);
        if wanted_extra == 0 {
            self.split_tabs.clear();
            return;
        }
        self.split_tabs.retain(|&i| i < self.tabs.len() && i != self.active_tab);
        self.split_tabs.truncate(wanted_extra);
        while self.split_tabs.len() < wanted_extra {
            let candidate = self
                .tabs
                .iter()
                .enumerate()
                .find(|&(i, t)| {
                    i != self.active_tab
                        && !self.split_tabs.contains(&i)
                        && t.workspace_id == self.active_workspace_id
                })
                .map(|(i, _)| i);
            let next_idx = match candidate {
                Some(i) => i,
                None => {
                    let ws = self.active_workspace_id.clone();
                    self.open_tab_internal("samarium://newtab".to_string(), ws, false, false)
                }
            };
            self.add_tab_to_split(next_idx, ctx);
        }
        self.show_toast(format!("Split View: {total_panes}-pane layout"));
    }

    fn duplicate_tab_full(&mut self, idx: usize, ctx: &egui::Context) {
        let Some(src) = self.tabs.get(idx) else {
            return;
        };
        let url = src.url.clone();
        let title = src.title.clone();
        let is_private = src.is_private;
        let use_wv2 = src.use_webview2;
        let ws = src.workspace_id.clone();
        let group = src.group.clone();
        let container = src.container.clone();
        let history = src.history.clone();
        let history_index = src.history_index;
        let scroll_y = src.scroll_offset_y;
        let cached_md = src.cached_markdown.clone();

        let id = self.next_tab_id;
        self.next_tab_id += 1;
        let mut cloned = Tab::new(id, url.clone(), ws, is_private);
        cloned.title = title;
        cloned.use_webview2 = use_wv2;
        cloned.group = group;
        cloned.container = container;
        cloned.history = history;
        cloned.history_index = history_index;
        cloned.scroll_offset_y = scroll_y;
        cloned.pending_scroll_restore = if scroll_y > 1.0 { Some(scroll_y) } else { None };
        cloned.cached_markdown = cached_md;
        if use_wv2 && !url.starts_with("samarium://") {
            cloned.state = PageState::Internal;
        }

        let insert_at = (idx + 1).min(self.tabs.len());
        self.tabs.insert(insert_at, cloned);
        for st in &mut self.split_tabs {
            if insert_at <= *st {
                *st += 1;
            }
        }
        self.active_tab = insert_at;
        self.record_mru(id);
        if !url.starts_with("samarium://") && !use_wv2 {
            self.start_fetch(insert_at, url, ctx);
        }
        self.sync_address_bar();
        self.persist_session();
        self.update_mcp_snapshot();
        self.show_toast("Duplicated tab (history & scroll cloned)");
    }

    fn close_tabs_by_ids(&mut self, ids: &[u64]) {
        if ids.is_empty() {
            return;
        }
        let target_set: HashSet<u64> = ids.iter().copied().collect();
        let mut indices: Vec<usize> = self
            .tabs
            .iter()
            .enumerate()
            .filter(|(_, t)| target_set.contains(&t.id))
            .map(|(i, _)| i)
            .collect();
        indices.sort_unstable_by(|a, b| b.cmp(a));
        let closed_count = indices.len();
        for idx in indices {
            if idx < self.tabs.len() {
                let tid = self.tabs[idx].id;
                self.selected_tabs.remove(&tid);
                self.close_tab(idx);
            }
        }
        if closed_count > 0 {
            self.show_toast(format!("Closed {closed_count} tab(s)"));
        }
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
        self.apply_smart_tab_rules(idx, true);
        self.persist_session();
        self.update_mcp_snapshot();
    }

    fn invalidate_webview_clip(&mut self, duration_ms: u64) {
        self.last_wv_clip_px = -1;
        self.last_wv_clip_right_px = -1;
        let deadline = Instant::now() + std::time::Duration::from_millis(duration_ms);
        self.force_reclip_until = Some(match self.force_reclip_until {
            Some(prev) => prev.max(deadline),
            None => deadline,
        });
    }

    fn select_tab(&mut self, idx: usize, ctx: &egui::Context) {
        if idx >= self.tabs.len() {
            return;
        }
        self.invalidate_webview_clip(900);
        self.show_suggestions = false;
        self.selected_suggestion = None;
        self.inline_autocomplete = None;
        self.active_tab = idx;
        self.active_workspace_id = self.tabs[idx].workspace_id.clone();
        let sel_id = self.tabs[idx].id;
        self.record_mru(sel_id);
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
        self.invalidate_webview_clip(900);
        self.split_tabs.retain(|&st| st != idx);
        for st in &mut self.split_tabs {
            if idx < *st {
                *st -= 1;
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
                container: removed.container.clone(),
            });
            if self.closed_tabs.len() > 25 {
                self.closed_tabs.remove(0);
            }
        }
        let removed_id = self.tabs[idx].id;
        let was_active = idx == self.active_tab;
        // #53 / #59 / #220 Burn After Closing / Disposable / Clear Site Data on Close
        let should_burn = self.settings.clear_site_data_on_close
            || self.tabs[idx].disposable
            || tab_ops::matches_domain_rule(&self.tabs[idx].url, &self.settings.burn_after_close_domains);
        if should_burn {
            self.webview_host.clear_tab_site_data(removed_id);
            if let Some(host) = tab_ops::extract_host_clean(&self.tabs[idx].url) {
                if let Some(store) = &self.storage {
                    let _ = store.delete_history_by_domain(&host);
                }
            }
        }
        if self.media_device_active.as_ref().is_some_and(|(tid, _)| *tid == removed_id) {
            self.media_device_active = None;
        }
        self.selected_tabs.remove(&removed_id);
        self.mru_tab_ids.retain(|&id| id != removed_id);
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
                tab.container = saved.container;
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
        let split_set: HashSet<usize> = self.split_tabs.iter().copied().collect();
        let mut count = 0;
        for (i, tab) in self.tabs.iter_mut().enumerate() {
            let excluded =
                tab_ops::matches_domain_rule(&tab.url, &self.settings.hibernation_exclude_domains);
            if i != active
                && !split_set.contains(&i)
                && !tab.is_hibernated()
                && !tab.url.starts_with("samarium://")
                && !tab.pinned
                && !excluded
            {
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
        if !self.split_tabs.is_empty() {
            self.split_tabs.clear();
            return;
        }
        self.set_split_pane_count(2, ctx);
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
        let trimmed = raw_input.trim();
        let lower = trimmed.to_ascii_lowercase();

        // #153 Quick DNS / IP Lookup Command (`ip`, `dns <host>`)
        if lower == "ip" || lower.starts_with("dns ") {
            let target_host = if lower == "ip" {
                let active_u = self.tabs[self.active_tab].url.clone();
                let d = domain_from_url(&active_u);
                if d.is_empty() || active_u.starts_with("samarium://") {
                    "one.one.one.one".to_string()
                } else {
                    d
                }
            } else {
                trimmed[4..].trim().to_string()
            };
            let http = self.http.clone();
            let tx = self.tx.clone();
            let egui_ctx = ctx.clone();
            self.show_toast(format!("Looking up DNS/IP for {target_host}…"));
            std::thread::spawn(move || {
                let res = http.lookup_dns(&target_host);
                let _ = tx.send(WorkerEvent::DnsResult(res));
                egui_ctx.request_repaint();
            });
            return;
        }

        // #148 Multi-Engine Side-by-Side Search Compare (`cmp <query>`)
        if let Some(q) = trimmed
            .strip_prefix("cmp ")
            .or_else(|| trimmed.strip_prefix("CMP "))
            .map(str::trim)
            .filter(|q| !q.is_empty())
        {
            self.compare_search_multi_engine(q, ctx);
            return;
        }

        // #142 Custom Omnibox Keyword Aliases (e.g. `yt rust`, `gh wry`, `w rust`)
        if let Some((eng_name, expanded)) =
            nav_tools::resolve_omnibox_alias(trimmed, &self.settings.custom_search_engines)
        {
            self.show_toast(format!("Searching {eng_name}…"));
            self.navigate_tab(self.active_tab, expanded, true, ctx);
            return;
        }

        let target = resolve_input(trimmed, self.search_engine());
        self.navigate_tab(self.active_tab, target, true, ctx);
    }

    fn compare_search_multi_engine(&mut self, query: &str, ctx: &egui::Context) {
        let enc: String = query
            .bytes()
            .map(|b| match b {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                    (b as char).to_string()
                }
                b' ' => "+".to_string(),
                other => format!("%{other:02X}"),
            })
            .collect();
        let u1 = format!("https://search.brave.com/search?q={enc}");
        let u2 = format!("https://www.google.com/search?q={enc}");
        let u3 = format!("https://duckduckgo.com/?q={enc}");
        self.split_tabs.clear();
        self.navigate_tab(self.active_tab, u1, true, ctx);
        self.open_link_in_split(u2, false, ctx);
        self.open_link_in_split(u3, false, ctx);
        self.show_toast(format!("Comparing Brave / Google / DuckDuckGo for \"{query}\""));
    }

    fn copy_clean_active_url(&mut self) {
        let url = self.tabs[self.active_tab].url.clone();
        let clean = if url.starts_with("http://") || url.starts_with("https://") {
            strip_tracking_params(&url)
        } else {
            url
        };
        if set_clipboard_text(&clean) {
            self.last_seen_clipboard = clean.clone();
            self.show_toast(format!("Copied Clean URL: {}", truncate(&clean, 48)));
        }
    }

    fn export_active_to_pdf(&mut self) {
        let tab = &self.tabs[self.active_tab];
        if tab.use_webview2 && !tab.url.starts_with("samarium://") {
            self.webview_host.print_page(tab.id);
            self.show_toast("Opened Print / Save as PDF dialog");
            return;
        }
        let title = tab.title.clone();
        let url = tab.url.clone();
        let body = tab.extracted_markdown();
        let safe_name: String = title
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .take(40)
            .collect();
        let fname = format!(
            "{}_{}.pdf",
            if safe_name.is_empty() { "samarium_page" } else { &safe_name },
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0)
        );
        let out_path = PathBuf::from(&self.settings.download_dir).join(&fname);
        match nav_tools::export_text_to_pdf(&title, &url, &body, &out_path) {
            Ok(bytes) => {
                if let Some(store) = &self.storage {
                    let _ = store.record_download(
                        &url,
                        &fname,
                        &out_path.to_string_lossy(),
                        bytes as i64,
                        "PDF Exported",
                    );
                }
                self.show_toast(format!("Exported PDF: {} ({} KB)", fname, (bytes / 1024).max(1)));
            }
            Err(e) => self.show_toast(format!("PDF export failed: {e}")),
        }
    }

    fn take_full_page_screenshot(&mut self, ctx: &egui::Context) {
        // Capture full window/document snapshot; for WebView2 also scroll-reset and save high-res PNG
        let tab = &self.tabs[self.active_tab];
        if tab.use_webview2 {
            self.webview_host.scroll_to_y(tab.id, 0.0);
        }
        self.take_screenshot(ctx);
        self.show_toast("Full-page screenshot captured to Pictures\\Samarium");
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
        self.apply_smart_tab_rules(idx, idx == self.active_tab);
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
            self.show_toast("Switched tab to WebView2 Mode");
        } else {
            self.webview_host.close_tab(tid);
            self.start_fetch(idx, url, ctx);
            self.show_toast("Switched tab to Pure-Rust Engine");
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
                let media = MediaContext {
                    viewport_width: ctx.screen_rect().width().max(320.0),
                    dark_mode: self.settings.theme.is_dark(),
                };
                *styled = compute_styles_with_media(doc, &sheets, media);
                *cached_layout = None;
            }
        }
        if let Some(nav) = out.navigate_to {
            self.navigate_active(&nav, ctx);
        }
    }

    fn is_history_paused(&self) -> bool {
        self.history_paused_until_restart
            || self
                .history_paused_until
                .is_some_and(|until| Instant::now() < until)
    }

    fn record_visit_if_allowed(&self, url: &str, title: &str) {
        if self.is_history_paused() {
            return;
        }
        if let Some(store) = &self.storage {
            let _ = store.record_visit(url, title);
        }
    }

    fn start_download(&mut self, raw_url: String, resume: bool, ctx: &egui::Context) {
        let http = self.http.clone();
        let tx = self.tx.clone();
        let egui_ctx = ctx.clone();
        let configured_dl_dir = self.settings.download_dir.trim().to_string();
        let auto_cat = self.settings.auto_categorize_downloads;
        let keep_motw = self.settings.preserve_motw;

        let filename = url::Url::parse(&raw_url)
            .ok()
            .and_then(|u| u.path_segments()?.last().map(str::to_string))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "download.bin".to_string());
        let base_dir = if !configured_dl_dir.is_empty() {
            configured_dl_dir
        } else {
            directories::UserDirs::new()
                .and_then(|u| u.download_dir().map(|p| p.to_string_lossy().to_string()))
                .unwrap_or_else(|| ".".to_string())
        };
        let save_path = storage_tools::target_download_path(&base_dir, &filename, auto_cat);
        let save_str = save_path.to_string_lossy().to_string();

        let dl_id = self.next_download_id;
        self.next_download_id += 1;
        self.active_downloads.push(storage_tools::ActiveDownloadState::new(
            dl_id,
            raw_url.clone(),
            filename.clone(),
            save_str.clone(),
        ));
        if self.active_downloads.len() > 8 {
            self.active_downloads.remove(0);
        }

        std::thread::spawn(move || {
            let tx_prog = tx.clone();
            let ctx_prog = egui_ctx.clone();
            match http.download_file_resumable(&raw_url, &save_path, resume, move |rec, tot| {
                let _ = tx_prog.send(WorkerEvent::DownloadProgress {
                    id: dl_id,
                    received: rec,
                    total: tot,
                });
                ctx_prog.request_repaint();
            }) {
                Ok((bytes, _)) => {
                    if keep_motw {
                        storage_tools::write_motw_zone_identifier(&save_path, &raw_url);
                    }
                    let _ = tx.send(WorkerEvent::DownloadFinished {
                        id: dl_id,
                        url: raw_url,
                        filename,
                        save_path: save_str,
                        bytes: bytes as usize,
                        ok: true,
                    });
                }
                Err(_) => {
                    let _ = tx.send(WorkerEvent::DownloadFinished {
                        id: dl_id,
                        url: raw_url,
                        filename,
                        save_path: save_str,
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
        let media_ctx = MediaContext {
            viewport_width: ctx.screen_rect().width().max(320.0),
            dark_mode: self.settings.theme.is_dark(),
        };
        if self.servo_backend.enabled {
            self.servo_backend.navigate(&url, media_ctx.viewport_width as u32, 800);
        }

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

                    let styled = compute_styles_with_media(&doc, &stylesheets, media_ctx);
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
                        redirect_chain: fetched.redirect_chain,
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
                    redirect_chain,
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
                        tab.redirect_chain = redirect_chain;
                        self.total_blocked += blocked;
                        tab.state = PageState::Ready {
                            doc,
                            styled,
                            cached_layout: None,
                            textures: HashMap::new(),
                            form_values: HashMap::new(),
                        };
                    if !is_private {
                        self.record_visit_if_allowed(&final_url, &title);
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
                WorkerEvent::DownloadProgress { id, received, total } => {
                    if let Some(active) = self.active_downloads.iter_mut().find(|d| d.id == id) {
                        active.update_progress(received, total);
                    }
                }
                WorkerEvent::DownloadFinished {
                    id,
                    url,
                    filename,
                    save_path,
                    bytes,
                    ok,
                } => {
                    if let Some(active) = self.active_downloads.iter_mut().find(|d| d.id == id) {
                        active.received = bytes as u64;
                        active.completed = true;
                    }
                    let status = if ok { "Completed" } else { "Failed" };
                    if let Some(store) = &self.storage {
                        let _ = store.record_download(&url, &filename, &save_path, bytes as i64, status);
                    }
                    if ok && self.settings.download_sound_enabled {
                        storage_tools::play_download_complete_sound();
                    }
                    self.show_toast(if ok {
                        format!("Downloaded {filename} ({} KB)", (bytes / 1024).max(1))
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
                WorkerEvent::DnsResult(res) => {
                    self.dns_modal_result = Some(res);
                }
                WorkerEvent::ProxyTestDone(res) => {
                    self.proxy_test_result = Some(res);
                }
                WorkerEvent::TlsCertDone(info) => {
                    self.tls_cert_modal = Some(info);
                }
                WorkerEvent::BreachCheckDone(res) => {
                    self.breach_result_msg = Some(match res {
                        Ok(0) => "SAFE: 0 breaches found in HIBP k-Anonymity database.".into(),
                        Ok(n) => format!("BREACHED: Found in {n} known data breach(es) — rotate immediately!"),
                        Err(e) => format!("Breach check error: {e}"),
                    });
                }
                WorkerEvent::FeedsLoaded(articles) => {
                    let n = articles.len();
                    self.rss_articles = articles;
                    self.show_toast(format!("Refreshed RSS/Atom feeds ({n} articles)"));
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
                WebViewIpcEvent::OpenNewTab {
                    tab_id,
                    url,
                    background,
                } => {
                    let is_private = self
                        .tabs
                        .iter()
                        .find(|t| t.id == tab_id)
                        .map(|t| t.is_private)
                        .unwrap_or(false);
                    if background {
                        self.open_background_tab(url, is_private, ctx);
                    } else {
                        self.open_new_tab(url, is_private, ctx);
                    }
                }
                WebViewIpcEvent::OpenInSplit { tab_id, url } => {
                    let is_private = self
                        .tabs
                        .iter()
                        .find(|t| t.id == tab_id)
                        .map(|t| t.is_private)
                        .unwrap_or(false);
                    self.open_link_in_split(url, is_private, ctx);
                }
                WebViewIpcEvent::PipState {
                    tab_id,
                    active,
                    paused,
                    muted,
                    rate,
                    current_time,
                    duration,
                    title,
                } => {
                    if active {
                        self.pip_state = Some(PipHudState {
                            tab_id,
                            paused,
                            muted,
                            rate,
                            current_time,
                            duration,
                            title,
                        });
                    } else if self.pip_state.as_ref().is_some_and(|p| p.tab_id == tab_id) {
                        self.pip_state = None;
                    }
                }
                WebViewIpcEvent::DownloadStarted {
                    url,
                    filename,
                    save_path,
                } => {
                    if let Some(store) = &self.storage {
                        let _ = store.record_download(&url, &filename, &save_path, 0, "Downloading");
                    }
                    self.show_toast(format!("Downloading {filename}…"));
                }
                WebViewIpcEvent::DownloadCompleted {
                    url,
                    save_path,
                    success,
                } => {
                    if success && self.settings.preserve_motw && !save_path.is_empty() {
                        storage_tools::write_motw_zone_identifier(PathBuf::from(&save_path).as_path(), &url);
                    }
                    let bytes = std::fs::metadata(&save_path)
                        .map(|m| m.len() as i64)
                        .unwrap_or(0);
                    let fname = PathBuf::from(&save_path)
                        .file_name()
                        .map(|f| f.to_string_lossy().to_string())
                        .unwrap_or_else(|| "download".to_string());
                    let status = if success { "Completed" } else { "Failed" };
                    if let Some(store) = &self.storage {
                        let _ = store.record_download(&url, &fname, &save_path, bytes, status);
                    }
                    if success && self.settings.download_sound_enabled {
                        storage_tools::play_download_complete_sound();
                    }
                    self.show_toast(if success {
                        format!("Downloaded {fname} ({} KB)", (bytes / 1024).max(1))
                    } else {
                        format!("Download failed: {fname}")
                    });
                }
                WebViewIpcEvent::PageContextMenu {
                    tab_id,
                    x,
                    y,
                    href,
                    selection,
                    img_src,
                } => {
                    if self.settings.custom_context_menu {
                        let origin = self.active_viewport_rect.min;
                        self.page_context_menu = Some(PageContextMenuState {
                            tab_id,
                            pos: Pos2::new(origin.x + x, origin.y + y),
                            href,
                            selection,
                            img_src,
                        });
                        if let Some(hwnd) = self.main_hwnd {
                            reclaim_keyboard_focus(hwnd);
                        }
                    }
                }
                WebViewIpcEvent::NavigationHop { tab_id, url } => {
                    if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
                        if tab.redirect_chain.last().map(|(_, u)| u.as_str()) != Some(url.as_str()) {
                            tab.redirect_chain.push((302, url));
                            if tab.redirect_chain.len() > 12 {
                                tab.redirect_chain.remove(0);
                            }
                        }
                    }
                }
                WebViewIpcEvent::MediaDeviceActive {
                    tab_id,
                    active,
                    kind,
                } => {
                    if active {
                        self.media_device_active = Some((tab_id, kind));
                    } else if self.media_device_active.as_ref().is_some_and(|(t, _)| *t == tab_id) {
                        self.media_device_active = None;
                    }
                }
                WebViewIpcEvent::CookieJarSnapshot { cookies } => {
                    self.cookie_jar_entries = cookies
                        .split(';')
                        .filter_map(|pair| {
                            let (k, v) = pair.trim().split_once('=')?;
                            Some((k.trim().to_string(), v.trim().to_string()))
                        })
                        .collect();
                }
                WebViewIpcEvent::ElementZapped { domain, selector } => {
                    if !domain.is_empty() && !selector.is_empty() {
                        let rule_css = format!("{selector} {{ display: none !important; }}");
                        let boost_id = format!("zapper_{domain}");
                        if let Some(existing) = self
                            .settings
                            .site_boosts
                            .iter_mut()
                            .find(|b| b.id == boost_id)
                        {
                            existing.custom_css.push('\n');
                            existing.custom_css.push_str(&rule_css);
                            existing.enabled = true;
                        } else {
                            self.settings.site_boosts.push(SiteBoost {
                                id: boost_id,
                                name: format!("Zapped on {domain}"),
                                domain: domain.clone(),
                                custom_css: rule_css,
                                font_family: String::new(),
                                enabled: true,
                            });
                        }
                        self.persist_settings(ctx);
                        self.show_toast(format!("Zapped `{selector}` permanently on {domain}"));
                    }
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
                    scroll_y,
                } => {
                    let mut restore_scroll: Option<f32> = None;
                    if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
                        if !title.trim().is_empty() {
                            tab.title = title;
                        }
                        if (url.starts_with("http://") || url.starts_with("https://"))
                            && tab.url != url
                        {
                            tab.url = url;
                        }
                        if let Some(pending_y) = tab.pending_scroll_restore.take() {
                            restore_scroll = Some(pending_y);
                        } else {
                            tab.scroll_offset_y = scroll_y;
                        }
                        tab.cached_markdown = markdown;
                        snapshot_dirty = true;
                    }
                    if let Some(y) = restore_scroll {
                        self.webview_host.scroll_to_y(tab_id, y);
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
            // #80 Live Agent Action Indicator & #79 Human-in-the-Loop MCP Approval Gate
            let action_label = match &cmd {
                RemoteCommand::OpenTab { .. } => "samarium_open_tab",
                RemoteCommand::Navigate { .. } => "samarium_navigate",
                RemoteCommand::ClickTarget { .. } => "samarium_click",
                RemoteCommand::TypeTarget { .. } => "samarium_type",
                RemoteCommand::FillForm { .. } => "samarium_fill_form",
                RemoteCommand::EvalJs { .. } => "samarium_eval_js",
                RemoteCommand::ExportPdf { .. } => "samarium_export_pdf",
                RemoteCommand::WaitNetworkIdle { .. } => "samarium_wait_network_idle",
                _ => "mcp_tool",
            };
            self.agent_last_action = Some((action_label.to_string(), Instant::now()));
            let is_sensitive = matches!(
                cmd,
                RemoteCommand::ClickTarget { .. }
                    | RemoteCommand::TypeTarget { .. }
                    | RemoteCommand::FillForm { .. }
                    | RemoteCommand::EvalJs { .. }
            );
            if self.settings.mcp_require_approval && is_sensitive && self.pending_mcp_approval.is_none() {
                self.pending_mcp_approval = Some((action_label.to_string(), cmd));
                continue;
            }
            self.execute_remote_command(cmd, ctx);
            snapshot_dirty = true;
        }

        if snapshot_dirty {
            self.update_mcp_snapshot();
        }
    }

    fn execute_remote_command(&mut self, cmd: RemoteCommand, ctx: &egui::Context) {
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
                RemoteCommand::ExportPdf { filename, reply } => {
                    let tab = &self.tabs[self.active_tab];
                    if tab.use_webview2 && !tab.url.starts_with("samarium://") {
                        self.webview_host.print_page(tab.id);
                        let _ = reply.send(McpToolReply::Text(
                            "Triggered WebView2 Print/Save-as-PDF dialog".into(),
                        ));
                    } else {
                        let fname = filename.unwrap_or_else(|| {
                            format!(
                                "samarium_mcp_{}.pdf",
                                SystemTime::now()
                                    .duration_since(UNIX_EPOCH)
                                    .map(|d| d.as_secs())
                                    .unwrap_or(0)
                            )
                        });
                        let out = PathBuf::from(&self.settings.download_dir).join(&fname);
                        match nav_tools::export_text_to_pdf(
                            &tab.title,
                            &tab.url,
                            &tab.extracted_markdown(),
                            &out,
                        ) {
                            Ok(bytes) => {
                                let _ = reply.send(McpToolReply::Text(format!(
                                    "Saved PDF to {} ({bytes} bytes)",
                                    out.display()
                                )));
                            }
                            Err(e) => {
                                let _ = reply.send(McpToolReply::Error(e));
                            }
                        }
                    }
                }
                RemoteCommand::WaitNetworkIdle {
                    quiet_ms,
                    timeout_ms,
                    reply,
                } => {
                    if self.tabs[self.active_tab].use_webview2 {
                        let tid = self.tabs[self.active_tab].id;
                        let req_id = self.next_rpc_id;
                        self.next_rpc_id += 1;
                        let payload = serde_json::json!({
                            "quiet_ms": quiet_ms,
                            "timeout_ms": timeout_ms
                        });
                        if self
                            .webview_host
                            .dispatch_rpc(tid, req_id, "wait_network_idle", &payload)
                        {
                            self.pending_rpc.insert(req_id, reply);
                        } else {
                            let _ = reply.send(McpToolReply::Text("Network idle".into()));
                        }
                    } else {
                        let _ = reply.send(McpToolReply::Text(
                            "Rust-engine page already idle".into(),
                        ));
                    }
                }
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

    fn build_current_session(&self) -> SavedSession {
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
                container: t.container.clone(),
            })
            .collect();
        SavedSession {
            tabs: saved_tabs,
            active_index: self.active_tab,
            workspaces: self.workspaces.clone(),
            active_workspace_id: self.active_workspace_id.clone(),
        }
    }

    fn apply_saved_session(&mut self, session: SavedSession, replace: bool, ctx: &egui::Context) {
        if replace {
            for t in &self.tabs {
                self.webview_host.close_tab(t.id);
            }
            self.tabs.clear();
            self.split_tabs.clear();
            self.selected_tabs.clear();
            if !session.workspaces.is_empty() {
                self.workspaces = session.workspaces;
                // Auto-migrate legacy missing-glyph workspace icons to Segoe-safe glyphs
                for ws in &mut self.workspaces {
                    match ws.icon.as_str() {
                        "◆" | "" => ws.icon = "●".to_string(),
                        "⚡" => ws.icon = "★".to_string(),
                        "🔒" => ws.icon = "•".to_string(),
                        _ => {}
                    }
                }
                self.active_workspace_id = session.active_workspace_id;
            }
        }
        let start_len = self.tabs.len();
        let target_active = if replace {
            session.active_index.min(session.tabs.len().saturating_sub(1))
        } else {
            start_len
        };
        for (i, saved) in session.tabs.into_iter().enumerate() {
            let ws = if self.workspaces.iter().any(|w| w.id == saved.workspace_id) {
                saved.workspace_id
            } else {
                self.active_workspace_id.clone()
            };
            let idx = self.open_tab_internal(saved.url.clone(), ws, false, false);
            self.tabs[idx].pinned = saved.pinned;
            self.tabs[idx].group = saved.group;
            self.tabs[idx].container = saved.container;
            if !saved.title.is_empty() {
                self.tabs[idx].title = saved.title;
            }
            if !saved.url.starts_with("samarium://") {
                let use_wv2 = self.settings.default_engine_webview2
                    || (self.settings.auto_webview2 && should_auto_webview(&saved.url));
                self.tabs[idx].use_webview2 = use_wv2;
                if idx == target_active || (replace && i == target_active) || saved.pinned {
                    if use_wv2 {
                        self.tabs[idx].state = PageState::Internal;
                    } else {
                        self.start_fetch(idx, saved.url, ctx);
                    }
                } else {
                    self.tabs[idx].state = PageState::Hibernated;
                }
            }
        }
        if self.tabs.is_empty() {
            let ws = self.active_workspace_id.clone();
            self.open_tab_internal("samarium://newtab".to_string(), ws, false, true);
        } else {
            self.active_tab = target_active.min(self.tabs.len() - 1);
            let active_id = self.tabs[self.active_tab].id;
            self.record_mru(active_id);
            self.sync_address_bar();
        }
        self.persist_session();
        self.update_mcp_snapshot();
    }

    fn detach_tab_to_window(&mut self, idx: usize) {
        let Some(tab) = self.tabs.get(idx) else {
            return;
        };
        let url = tab.url.clone();
        let container = tab.container.clone();
        let Ok(exe) = std::env::current_exe() else {
            self.show_toast("Failed to locate samarium.exe for detached window");
            return;
        };
        let mut cmd = std::process::Command::new(exe);
        cmd.arg("--detached").arg("--url").arg(&url);
        if let Some(cid) = &container {
            cmd.arg("--container").arg(cid);
        }
        match cmd.spawn() {
            Ok(_) => {
                self.close_tab(idx);
                self.show_toast(format!("Detached {} to new window", domain_from_url(&url)));
            }
            Err(e) => {
                self.show_toast(format!("Detach window failed: {e}"));
            }
        }
    }

    fn open_container_tab(&mut self, container_id: String, url: String, ctx: &egui::Context) {
        self.open_new_tab(url, false, ctx);
        if let Some(tab) = self.tabs.get_mut(self.active_tab) {
            tab.container = Some(container_id.clone());
        }
        let cname = self
            .settings
            .containers
            .iter()
            .find(|c| c.id == container_id)
            .map(|c| c.name.clone())
            .unwrap_or(container_id);
        self.persist_session();
        self.show_toast(format!("Opened isolated container tab: {cname}"));
    }

    fn cycle_tab_container(&mut self, idx: usize) {
        if idx >= self.tabs.len() || self.settings.containers.is_empty() {
            return;
        }
        let next = match self.tabs[idx].container.as_deref() {
            None => Some(self.settings.containers[0].id.clone()),
            Some(cur) => {
                let pos = self
                    .settings
                    .containers
                    .iter()
                    .position(|c| c.id == cur)
                    .unwrap_or(0);
                if pos + 1 < self.settings.containers.len() {
                    Some(self.settings.containers[pos + 1].id.clone())
                } else {
                    None
                }
            }
        };
        let label = next
            .as_deref()
            .and_then(|id| self.settings.containers.iter().find(|c| c.id == id))
            .map(|c| c.name.clone())
            .unwrap_or_else(|| "Default (No Container)".to_string());
        self.tabs[idx].container = next;
        self.persist_session();
        self.show_toast(format!("Tab container: {label}"));
    }

    fn persist_session(&self) {
        if self.is_detached_window {
            return;
        }
        if let Some(store) = &self.storage {
            let session = self.build_current_session();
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
            Some(if self.settings.tor_proxy_enabled {
                "socks5h://127.0.0.1:9050"
            } else {
                self.settings.profile_proxy.as_str()
            }),
        );
        self.http.set_network_controls(
            self.settings.bandwidth_limit_kbps,
            self.settings.disk_cache_enabled,
            &self.settings.referrer_policy,
            self.settings.spoof_sec_ch_ua,
        );
        privacy_tools::apply_cpu_limiter(self.settings.cpu_limit_percent);
        self.mcp_no_screenshots.store(
            self.settings.mcp_no_screenshots,
            std::sync::atomic::Ordering::Relaxed,
        );
        if let Ok(mut tok) = self.mcp_auth_token.lock() {
            let trimmed = self.settings.mcp_auth_token.trim();
            *tok = if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            };
        }
        self.webview_host.set_download_dir(&self.settings.download_dir);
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
        let mut mru_step: i32 = 0;
        let mut mru_cancel = false;
        let mut toggle_split = false;
        let mut toggle_web_panel = false;
        let mut toggle_sessions = false;
        let mut toggle_devtools = false;
        let mut toggle_reader = false;
        let mut screenshot = false;
        let mut reopen_closed = false;
        let mut toggle_find = false;
        let mut open_tasks = false;
        let mut zoom_delta: i32 = 0;
        let mut zoom_reset = false;
        let mut copy_clean_url = false;
        let mut paste_and_go = false;
        let mut toggle_breadcrumbs = false;
        let mut print_pdf = false;
        let mut toggle_fullscreen = false;
        let mut panic_now = false;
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
            if i.modifiers.ctrl && i.key_pressed(Key::Tab) {
                mru_step = if i.modifiers.shift { -1 } else { 1 };
            }
            if i.key_pressed(Key::Escape) && self.show_mru_switcher {
                mru_cancel = true;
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
            if i.modifiers.alt && i.key_pressed(Key::P) {
                toggle_web_panel = true;
            }
            if i.modifiers.ctrl && i.modifiers.shift && i.key_pressed(Key::S) {
                screenshot = true;
            }
            if i.modifiers.ctrl && i.modifiers.shift && i.key_pressed(Key::C) {
                copy_clean_url = true;
            }
            if i.modifiers.ctrl && i.modifiers.shift && i.key_pressed(Key::V) {
                paste_and_go = true;
            }
            if i.modifiers.ctrl && i.modifiers.shift && i.key_pressed(Key::U) {
                toggle_breadcrumbs = true;
            }
            if i.modifiers.ctrl && !i.modifiers.shift && i.key_pressed(Key::P) {
                print_pdf = true;
            }
            if self.settings.panic_button_enabled
                && i.modifiers.ctrl
                && i.modifiers.shift
                && i.key_pressed(Key::P)
            {
                panic_now = true;
            }
            if i.key_pressed(Key::F11) {
                toggle_fullscreen = true;
            }
            if i.modifiers.ctrl && i.key_pressed(Key::J) {
                open_dl = true;
            }
            if i.modifiers.ctrl && i.modifiers.shift && i.key_pressed(Key::N) {
                new_private = true;
            }
            if i.modifiers.ctrl && i.modifiers.shift && i.key_pressed(Key::M) {
                toggle_sessions = true;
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
        if mru_cancel {
            self.show_mru_switcher = false;
        }
        if mru_step != 0 && self.tabs.len() > 1 {
            let live: HashSet<u64> = self.tabs.iter().map(|t| t.id).collect();
            self.mru_tab_ids.retain(|id| live.contains(id));
            for t in &self.tabs {
                if !self.mru_tab_ids.contains(&t.id) {
                    self.mru_tab_ids.push(t.id);
                }
            }
            let n = self.mru_tab_ids.len();
            if !self.show_mru_switcher {
                self.show_mru_switcher = true;
                self.mru_selected = if mru_step > 0 { 1 % n } else { n - 1 };
                if let Some(hwnd) = self.main_hwnd {
                    reclaim_keyboard_focus(hwnd);
                }
            } else {
                self.mru_selected = ((self.mru_selected as i32 + mru_step).rem_euclid(n as i32)) as usize;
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
        if copy_clean_url {
            self.copy_clean_active_url();
        }
        if paste_and_go {
            if let Some(clip) = get_clipboard_text() {
                let trimmed = clip.trim().to_string();
                if !trimmed.is_empty() {
                    self.navigate_active(&trimmed, ctx);
                }
            }
        }
        if toggle_breadcrumbs {
            self.show_breadcrumbs_bar = !self.show_breadcrumbs_bar;
        }
        if print_pdf {
            self.export_active_to_pdf();
        }
        if toggle_fullscreen {
            self.is_fullscreen = !self.is_fullscreen;
            ctx.send_viewport_cmd(ViewportCommand::Fullscreen(self.is_fullscreen));
            self.show_toast(if self.is_fullscreen {
                "Fullscreen Mode (move mouse to top edge or press F11 to exit)"
            } else {
                "Exited Fullscreen"
            });
        }
        if panic_now {
            self.trigger_instant_panic(ctx);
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
        if toggle_web_panel {
            if self.active_web_panel.is_some() {
                self.active_web_panel = None;
            } else if let Some(first) = self.settings.sidebar_web_panels.first() {
                self.active_web_panel = Some(first.id.clone());
            }
        }
        if toggle_sessions {
            self.show_sessions_modal = !self.show_sessions_modal;
            if self.show_sessions_modal {
                if let Some(hwnd) = self.main_hwnd {
                    reclaim_keyboard_focus(hwnd);
                }
            }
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

    /// Recompute unified omnibox items (internal pages, keyword aliases, history matches + live suggestions).
    fn rebuild_omnibox_state(&mut self) {
        let q = self.address_input.trim();
        let q_lower = q.to_ascii_lowercase();
        self.omnibox_items.clear();
        self.inline_autocomplete = None;

        // #154 Internal `samarium://` & `/` Slash Autocomplete
        let internal_matches = nav_tools::match_internal_pages(q);
        if !internal_matches.is_empty() {
            for (url, desc) in internal_matches.into_iter().take(8) {
                self.omnibox_items.push(OmniboxItem {
                    is_history: true,
                    display: format!("{url}  —  {desc}"),
                    target: url.to_string(),
                });
            }
            self.show_suggestions = true;
            return;
        }

        // #142 Live Keyword Alias preview item (e.g. `yt rust`, `gh wry`)
        if let Some((eng_name, expanded)) =
            nav_tools::resolve_omnibox_alias(q, &self.settings.custom_search_engines)
        {
            self.omnibox_items.push(OmniboxItem {
                is_history: false,
                display: format!("Search {eng_name}: {}", q.split_once(' ').map(|(_, r)| r).unwrap_or(q)),
                target: expanded,
            });
        }

        if q.len() < 2 {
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
        // #128 Fullscreen Edge-Reveal Top Bar: hide top chrome in F11 fullscreen unless pointer nears top edge
        if self.is_fullscreen {
            let near_top = ctx
                .input(|i| i.pointer.hover_pos())
                .map(|pt| pt.y <= 46.0)
                .unwrap_or(false);
            let keep_visible = near_top
                || self.focus_address_bar
                || self.show_suggestions
                || self.show_site_popover
                || self.show_extensions_popover
                || self.show_mcp_popover
                || self.show_downloads_popover
                || self.show_screenshot_popover
                || self.omnibox_context_menu.is_some();
            if !keep_visible {
                return;
            }
        }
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
                    let right_toolbar_w = 126.0 // Windows controls + spacing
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
                                    format!("● {active_blocked}")
                                } else {
                                    "HTTPS".to_string()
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
                                let lock_reserve = if active_url.starts_with("samarium://") {
                                    68.0
                                } else if active_blocked > 0 {
                                    44.0
                                } else {
                                    48.0
                                };
                                let has_redirects = self.tabs[self.active_tab].redirect_chain.len() > 1;
                                let right_chips_w = (if self.mcp_handle.running { 62.0 } else { 0.0 })
                                    + (if active_wv2 { 72.0 } else { 44.0 })
                                    + (if active_ms.is_some() { 48.0 } else { 0.0 })
                                    + (if show_fill { 42.0 } else { 0.0 })
                                    + (if show_zoom { 48.0 } else { 0.0 })
                                    + (if has_redirects { 40.0 } else { 0.0 })
                                    + 12.0;
                                let input_w = (pill_w - lock_reserve - right_chips_w).max(64.0);
                                let pill_clip = ui.max_rect().expand(2.0);
                                ui.set_clip_rect(pill_clip);

                                let resp = ui.add_sized(
                                    Vec2::new(input_w, 24.0),
                                    TextEdit::singleline(&mut self.address_input)
                                        .id(url_id)
                                        .frame(false)
                                        .text_color(if is_focused { p.text } else { Color32::TRANSPARENT })
                                        .font(FontId::proportional(13.0))
                                        .hint_text(format!("Search {engine_name} or enter URL…")),
                                );
                                // #160 Domain Highlighting when omnibox is unfocused (bright host, dimmed scheme & path)
                                if !is_focused && !self.address_input.is_empty() {
                                    let (pre, host, suf) =
                                        nav_tools::split_url_for_highlight(&self.address_input);
                                    let font = FontId::proportional(13.0);
                                    let url_painter = ui.painter().with_clip_rect(resp.rect);
                                    let mut cur_x = resp.rect.min.x + 2.0;
                                    let cy = resp.rect.center().y;
                                    let max_x = resp.rect.max.x - 2.0;
                                    for (seg, col) in [
                                        (pre, p.text_muted),
                                        (host, p.text),
                                        (suf, p.text_muted),
                                    ] {
                                        if seg.is_empty() || cur_x >= max_x {
                                            continue;
                                        }
                                        let g = url_painter.layout_no_wrap(seg, font.clone(), col);
                                        let w = g.size().x;
                                        url_painter.galley(
                                            Pos2::new(cur_x, cy - g.size().y * 0.5),
                                            g,
                                            col,
                                        );
                                        cur_x += w;
                                    }
                                }
                                if resp.secondary_clicked() {
                                    self.omnibox_context_menu = resp
                                        .interact_pointer_pos()
                                        .or(Some(Pos2::new(resp.rect.min.x, resp.rect.max.y + 4.0)));
                                }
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
                                    if q.starts_with("samarium://") || q.starts_with('/') {
                                        self.show_suggestions = true;
                                        self.suggestions.clear();
                                    } else if self.settings.search_suggestions_enabled && q.len() >= 2 {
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

                                    // #156 Redirect Chain Inspector badge
                                    let redir_len = self.tabs[self.active_tab].redirect_chain.len();
                                    if redir_len > 1 {
                                        let redir_resp = pill_chip(
                                            ui,
                                            &format!("->{redir_len}"),
                                            p,
                                            self.show_redirect_popover,
                                        );
                                        if redir_resp.hovered() {
                                            topbar_hover_tip =
                                                Some("Inspect HTTP Redirect Chain".to_string());
                                        }
                                        if redir_resp.clicked() {
                                            self.show_redirect_popover = !self.show_redirect_popover;
                                        }
                                    }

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
                                            .fill(p.surface_active)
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

                        let is_max = self
                            .main_hwnd
                            .map(win32_desktop::is_window_maximized)
                            .unwrap_or_else(|| ctx.input(|i| i.viewport().maximized.unwrap_or(false)));
                        let max_btn = window_control_btn_ex(
                            ui,
                            WinControlKind::Maximize(is_max),
                            p,
                            win32_desktop::is_max_button_hovered(),
                        );
                        // #122 Feed exact Maximize button client pixel rect to WM_NCHITTEST Snap Layouts hook
                        let ppp = ctx.pixels_per_point();
                        win32_desktop::update_max_button_client_rect(
                            (max_btn.rect.min.x * ppp).round() as i32,
                            if is_max { 0 } else { (max_btn.rect.min.y * ppp).round() as i32 },
                            (max_btn.rect.max.x * ppp).round() as i32,
                            (max_btn.rect.max.y * ppp).round() as i32,
                        );
                        if max_btn.clicked() {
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

        // Secondary horizontal tab strip when user chooses Top Tabs mode (#18)
        if self.settings.tab_position == TabPosition::Top {
            self.render_horizontal_tab_strip(ctx, true);
        }
    }

    fn render_horizontal_tab_strip(&mut self, ctx: &egui::Context, is_top: bool) {
        let p = self.palette();
        let panel_id = if is_top {
            "top_tab_strip_bar"
        } else {
            "bottom_tab_strip_bar"
        };
        let panel = if is_top {
            egui::TopBottomPanel::top(panel_id)
        } else {
            egui::TopBottomPanel::bottom(panel_id)
        };
        panel
            .exact_height(34.0)
            .frame(Frame::new().fill(p.shell_bg).inner_margin(Margin::symmetric(12, 3)))
            .show(ctx, |ui| {
                let mut select_idx = None;
                let mut close_idx = None;
                let mut open_new = false;
                let ordered = self.workspace_ordered_tab_indices();
                ScrollArea::horizontal()
                    .id_salt(if is_top { "top_tabs_scroll" } else { "bottom_tabs_scroll" })
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            for idx in ordered {
                                let tab = &self.tabs[idx];
                                let active = idx == self.active_tab;
                                let in_split = self.split_tabs.contains(&idx);
                                let fill = if active {
                                    p.surface_active
                                } else if in_split {
                                    p.accent_soft
                                } else {
                                    Color32::TRANSPARENT
                                };
                                let frame_resp = Frame::new()
                                    .fill(fill)
                                    .stroke(if active || in_split {
                                        Stroke::new(1.0_f32, if in_split { p.accent } else { p.border })
                                    } else {
                                        Stroke::NONE
                                    })
                                    .corner_radius(CornerRadius::same(7))
                                    .inner_margin(Margin::symmetric(9, 3))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 4.0;
                                            let lbl = ui.add(
                                                egui::Label::new(
                                                    RichText::new(truncate(&tab.title, 20))
                                                        .size(12.0)
                                                        .color(if active { p.text } else { p.text_muted }),
                                                )
                                                .sense(Sense::click()),
                                            );
                                            if lbl.clicked() {
                                                select_idx = Some(idx);
                                            }
                                            if lbl.middle_clicked() {
                                                close_idx = Some(idx);
                                            }
                                            if lbl.secondary_clicked() {
                                                let pos = lbl.interact_pointer_pos().unwrap_or(Pos2::new(60.0, 80.0));
                                                self.tab_context_menu = Some((idx, pos));
                                            }
                                            if icon_button(ui, "×", 11.5, p, false, "Close").clicked() {
                                                close_idx = Some(idx);
                                            }
                                        });
                                    })
                                    .response;
                                if frame_resp.middle_clicked() {
                                    close_idx = Some(idx);
                                }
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
                        "●  Samarium  •  Private"
                    } else {
                        "●  Samarium"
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
                        let icon = if self.settings.sidebar_auto_collapse { "[|]" } else { "=" };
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
                            RichText::new(format!("{ms}ms"))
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

                        let is_max = self
                            .main_hwnd
                            .map(win32_desktop::is_window_maximized)
                            .unwrap_or_else(|| ctx.input(|i| i.viewport().maximized.unwrap_or(false)));
                        let max_btn = window_control_btn_ex(
                            ui,
                            WinControlKind::Maximize(is_max),
                            p,
                            win32_desktop::is_max_button_hovered(),
                        );
                        // #122 Feed exact Maximize button client pixel rect to WM_NCHITTEST Snap Layouts hook
                        let ppp = ctx.pixels_per_point();
                        win32_desktop::update_max_button_client_rect(
                            (max_btn.rect.min.x * ppp).round() as i32,
                            if is_max { 0 } else { (max_btn.rect.min.y * ppp).round() as i32 },
                            (max_btn.rect.max.x * ppp).round() as i32,
                            (max_btn.rect.max.y * ppp).round() as i32,
                        );
                        if max_btn.clicked() {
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
                                    "●"
                                } else if active_url.starts_with("https://") {
                                    "SSL"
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
                                    if q.starts_with("samarium://") || q.starts_with('/') {
                                        self.show_suggestions = true;
                                        self.suggestions.clear();
                                    } else if self.settings.search_suggestions_enabled && q.len() >= 2 {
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
                                    if icon_button(ui, "R", 12.5, p, active_reader, "Toggle Reader Mode (Alt+R)").clicked() {
                                        self.tabs[self.active_tab].reader_mode = !active_reader;
                                    }
                                }

                                if self.settings.adblock_enabled && !active_url.starts_with("samarium://") {
                                    let shield_txt = if active_blocked > 0 {
                                        format!("● {active_blocked}")
                                    } else {
                                        "Shield".to_string()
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
                    let mode_label = if active_wv2 { "WebView2" } else { "Rust" };
                    if pill_chip(ui, mode_label, p, active_wv2)
                        .on_hover_text("Switch active tab between Custom Rust Engine and WebView2 (for YouTube/SPAs)")
                        .clicked()
                    {
                        self.toggle_active_engine_mode(ctx);
                    }

                    // Split-Screen
                    if icon_button(ui, "||", 13.0, p, !self.split_tabs.is_empty(), "Split-Screen (Ctrl+\\)").clicked() {
                        self.toggle_split_screen(ctx);
                    }
                    // Screenshot
                    if icon_button(ui, "Shot", 11.5, p, false, "Screenshot Window (Ctrl+Shift+S)").clicked() {
                        self.take_screenshot(ctx);
                    }
                    // DevTools
                    if icon_button(ui, "{}", 12.5, p, self.devtools.open, "DevTools (F12)").clicked() {
                        self.devtools.open = !self.devtools.open;
                    }
                    // Gemini AI / Productivity Drawer
                    let gemini_active = self.right_panel.open && self.right_panel.active_tab == RightPanelTab::Gemini;
                    if pill_chip(ui, "★ Gemini", p, gemini_active)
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
                    if icon_button(ui, "Priv", 11.5, p, false, "New Private Tab (Ctrl+Shift+N)").clicked() {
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
        let p = self.palette();
        let screen = ctx.screen_rect();
        let overlay_h = (screen.height() - 44.0).max(200.0);

        match self.settings.tab_position {
            TabPosition::Top => {
                self.sidebar_anim_w = 0.0;
                return;
            }
            TabPosition::Bottom => {
                self.sidebar_anim_w = 0.0;
                self.render_horizontal_tab_strip(ctx, false);
                return;
            }
            TabPosition::Right => {
                if self.settings.sidebar_auto_collapse {
                    let hover_zone_w = self.sidebar_anim_w.max(52.0);
                    let pointer_in = ctx
                        .input(|i| i.pointer.hover_pos())
                        .map(|pt| pt.x >= screen.max.x - hover_zone_w - 4.0 && pt.y >= 44.0)
                        .unwrap_or(false);
                    let keep_open = self
                        .sidebar_keep_open_until
                        .is_some_and(|until| Instant::now() < until);
                    if !keep_open {
                        self.sidebar_keep_open_until = None;
                    }
                    self.sidebar_hovered =
                        pointer_in || keep_open || self.tab_context_menu.is_some() || self.adding_workspace;

                    let raw_t = ctx.animate_bool_with_time(
                        egui::Id::new("samarium_sidebar_slide_anim_right"),
                        self.sidebar_hovered,
                        0.24,
                    );
                    let anim_t = raw_t * raw_t * (3.0 - 2.0 * raw_t);
                    self.sidebar_anim_w = 52.0 + (234.0 - 52.0) * anim_t;

                    egui::SidePanel::right("right_tab_sidebar")
                        .resizable(false)
                        .exact_width(52.0)
                        .frame(Frame::new().fill(p.shell_bg))
                        .show(ctx, |_ui| {});

                    let overlay_w = self.sidebar_anim_w;
                    let left_x = (screen.max.x - overlay_w).max(0.0);
                    egui::Area::new(egui::Id::new("right_sidebar_slide_overlay"))
                        .fixed_pos(Pos2::new(left_x, 44.0))
                        .order(egui::Order::Foreground)
                        .show(ctx, |ui| {
                            let drawer_rect = Rect::from_min_size(
                                Pos2::new(left_x, 44.0),
                                Vec2::new(overlay_w, overlay_h),
                            );
                            ui.set_clip_rect(drawer_rect);
                            ui.painter().rect_filled(drawer_rect, CornerRadius::ZERO, p.shell_bg);
                            ui.painter().line_segment(
                                [
                                    Pos2::new(drawer_rect.min.x + 0.5, drawer_rect.min.y),
                                    Pos2::new(drawer_rect.min.x + 0.5, drawer_rect.max.y),
                                ],
                                Stroke::new(1.0_f32, p.border),
                            );
                            self.render_unified_sidebar(ui, ctx, anim_t, drawer_rect);
                        });
                    return;
                }
                self.sidebar_hovered = true;
                self.sidebar_anim_w = 234.0;
                egui::SidePanel::right("right_tab_sidebar")
                    .resizable(false)
                    .exact_width(234.0)
                    .frame(Frame::new().fill(p.shell_bg))
                    .show(ctx, |ui| {
                        let drawer_rect = ui.max_rect();
                        self.render_unified_sidebar(ui, ctx, 1.0, drawer_rect);
                    });
                return;
            }
            TabPosition::Left => {}
        }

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

        // Mouse-wheel scrolling over the tab sidebar switches tabs (#2) unless Shift is held
        let ordered_ws_indices = self.workspace_ordered_tab_indices();
        let ordered_ws_ids: Vec<u64> = ordered_ws_indices
            .iter()
            .filter_map(|&i| self.tabs.get(i).map(|t| t.id))
            .collect();
        let wheel_hover = ctx
            .input(|i| i.pointer.hover_pos())
            .map(|pt| tab_area_rect.contains(pt))
            .unwrap_or(false);
        if wheel_hover && ordered_ws_indices.len() > 1 && self.tab_context_menu.is_none() {
            let (scroll_y, shift_down) =
                ctx.input(|i| (i.raw_scroll_delta.y, i.modifiers.shift));
            let cooldown_ok = self
                .last_sidebar_wheel_switch
                .map(|t| t.elapsed().as_millis() >= 95)
                .unwrap_or(true);
            if !shift_down && scroll_y.abs() >= 4.0 && cooldown_ok {
                if let Some(cur_pos) = ordered_ws_indices
                    .iter()
                    .position(|&i| i == self.active_tab)
                {
                    let len = ordered_ws_indices.len() as isize;
                    let step: isize = if scroll_y < 0.0 { 1 } else { -1 };
                    let next_pos = (cur_pos as isize + step).rem_euclid(len) as usize;
                    select_idx = Some(ordered_ws_indices[next_pos]);
                    self.last_sidebar_wheel_switch = Some(Instant::now());
                }
            }
        }

        // Batch action bar for Multi-Select Tabs (#114)
        let mut batch_close_selected = false;
        let mut batch_pin_selected = false;
        let mut batch_group_selected = false;
        let mut batch_clear_selected = false;
        let mut click_select_mod: Option<(usize, bool, bool)> = None;
        let active_sel_count = self
            .selected_tabs
            .iter()
            .filter(|id| self.tabs.iter().any(|t| t.id == **id))
            .count();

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

        if active_sel_count > 1 && anim_t > 0.65 {
            tab_ui.horizontal(|ui| {
                ui.add_space(9.0);
                Frame::new()
                    .fill(p.accent_soft)
                    .stroke(Stroke::new(1.0_f32, p.accent))
                    .corner_radius(CornerRadius::same(7))
                    .inner_margin(Margin::symmetric(6, 3))
                    .show(ui, |ui| {
                        ui.set_width((tile_w - 14.0).max(120.0));
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            ui.label(
                                RichText::new(format!("{active_sel_count} sel"))
                                    .size(10.5)
                                    .strong()
                                    .color(p.text),
                            );
                            if pill_chip(ui, "Pin", p, false).clicked() {
                                batch_pin_selected = true;
                            }
                            if pill_chip(ui, "Grp", p, false).clicked() {
                                batch_group_selected = true;
                            }
                            if pill_chip(ui, "Close", p, true).clicked() {
                                batch_close_selected = true;
                            }
                            if ui
                                .add(
                                    egui::Label::new(
                                        RichText::new("×").size(12.0).color(p.text_muted),
                                    )
                                    .sense(Sense::click()),
                                )
                                .clicked()
                            {
                                batch_clear_selected = true;
                            }
                        });
                    });
            });
        }

        ScrollArea::vertical()
            .id_salt("unified_tabs_scroll")
            .max_height(tab_area_h)
            .show(&mut tab_ui, |ui| {
                // Build Two-Level Tab Stack display list (#101):
                // Pinned tabs first, then unpinned tabs grouped by Tab Island / Stack.
                let mut pinned_indices: Vec<usize> = Vec::new();
                let mut ungrouped_indices: Vec<usize> = Vec::new();
                let mut group_order: Vec<String> = Vec::new();
                let mut group_members: HashMap<String, Vec<usize>> = HashMap::new();
                for &idx in &ordered_ws_indices {
                    let t = &self.tabs[idx];
                    if t.pinned {
                        pinned_indices.push(idx);
                    } else if let Some(grp) = &t.group {
                        if !group_members.contains_key(grp) {
                            group_order.push(grp.clone());
                        }
                        group_members.entry(grp.clone()).or_default().push(idx);
                    } else {
                        ungrouped_indices.push(idx);
                    }
                }

                // Render order: pinned -> each two-level tab stack (header + level-2 children) -> ungrouped
                enum SidebarItem {
                    Tab { idx: usize, stack_rgb: Option<[u8; 3]> },
                    StackHeader { name: String, count: usize, rgb: [u8; 3], first_idx: usize },
                }
                let mut display_items: Vec<SidebarItem> = Vec::new();
                for idx in pinned_indices {
                    display_items.push(SidebarItem::Tab { idx, stack_rgb: None });
                }
                for grp in group_order {
                    if let Some(members) = group_members.remove(&grp) {
                        let rgb = tab_ops::group_accent_rgb(&grp);
                        let collapsed = self.collapsed_groups.contains(&grp);
                        display_items.push(SidebarItem::StackHeader {
                            name: grp.clone(),
                            count: members.len(),
                            rgb,
                            first_idx: members[0],
                        });
                        if !collapsed {
                            for idx in members {
                                display_items.push(SidebarItem::Tab { idx, stack_rgb: Some(rgb) });
                            }
                        }
                    }
                }
                for idx in ungrouped_indices {
                    display_items.push(SidebarItem::Tab { idx, stack_rgb: None });
                }

                let mut toggle_group_collapse: Option<String> = None;

                for item in display_items {
                    let (idx, stack_rgb) = match item {
                        SidebarItem::StackHeader { name, count, rgb, first_idx } => {
                            let is_collapsed = self.collapsed_groups.contains(&name);
                            let grp_col = Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
                            let hdr_h = if anim_t > 0.35 { 26.0 } else { 30.0 };
                            let (hdr_alloc, _) =
                                ui.allocate_exact_size(Vec2::new(drawer_rect.width(), hdr_h), Sense::hover());
                            let hdr_rect = Rect::from_min_size(
                                Pos2::new(tile_left, hdr_alloc.min.y),
                                Vec2::new(tile_w, hdr_h),
                            );
                            let hdr_resp = ui.interact(
                                hdr_rect,
                                ui.id().with(("stack_hdr", &name)),
                                Sense::click(),
                            );
                            let hdr_bg = Color32::from_rgba_unmultiplied(
                                rgb[0],
                                rgb[1],
                                rgb[2],
                                if hdr_resp.hovered() { 48 } else { 28 },
                            );
                            ui.painter().rect_filled(hdr_rect, CornerRadius::same(7), hdr_bg);
                            ui.painter().rect_stroke(
                                hdr_rect,
                                CornerRadius::same(7),
                                Stroke::new(1.0_f32, grp_col),
                                StrokeKind::Inside,
                            );
                            if anim_t <= 0.35 {
                                // Collapsed 52px rail: stacked count badge centered on rail
                                let c = Pos2::new(drawer_rect.min.x + 26.0, hdr_rect.center().y);
                                ui.painter().text(
                                    c,
                                    egui::Align2::CENTER_CENTER,
                                    format!("{count}"),
                                    FontId::proportional(11.0),
                                    grp_col,
                                );
                            } else {
                                // Pure-vector expand/collapse chevron + island name + count pill
                                let cx = hdr_rect.min.x + 12.0;
                                let cy = hdr_rect.center().y;
                                let st = Stroke::new(1.4_f32, grp_col);
                                if is_collapsed {
                                    ui.painter().line_segment([Pos2::new(cx - 2.0, cy - 3.5), Pos2::new(cx + 2.0, cy)], st);
                                    ui.painter().line_segment([Pos2::new(cx + 2.0, cy), Pos2::new(cx - 2.0, cy + 3.5)], st);
                                } else {
                                    ui.painter().line_segment([Pos2::new(cx - 3.5, cy - 1.5), Pos2::new(cx, cy + 2.5)], st);
                                    ui.painter().line_segment([Pos2::new(cx, cy + 2.5), Pos2::new(cx + 3.5, cy - 1.5)], st);
                                }
                                ui.painter().text(
                                    Pos2::new(hdr_rect.min.x + 24.0, cy),
                                    egui::Align2::LEFT_CENTER,
                                    truncate(&name, 16),
                                    FontId::proportional(11.5),
                                    p.text,
                                );
                                ui.painter().text(
                                    Pos2::new(hdr_rect.max.x - 9.0, cy),
                                    egui::Align2::RIGHT_CENTER,
                                    format!("{count}"),
                                    FontId::proportional(10.5),
                                    grp_col,
                                );
                            }
                            if hdr_resp.hovered() {
                                ctx.set_cursor_icon(CursorIcon::PointingHand);
                            }
                            if hdr_resp.clicked() {
                                if anim_t <= 0.35 {
                                    select_idx = Some(first_idx);
                                } else {
                                    toggle_group_collapse = Some(name);
                                }
                            }
                            continue;
                        }
                        SidebarItem::Tab { idx, stack_rgb } => (idx, stack_rgb),
                    };

                    let tab = &self.tabs[idx];
                    let active = idx == self.active_tab;
                    let is_multi_selected = self.selected_tabs.contains(&tab.id);
                    let in_split = self.split_tabs.contains(&idx);

                    let (row_alloc, _) =
                        ui.allocate_exact_size(Vec2::new(drawer_rect.width(), 34.0), Sense::hover());
                    let tile_rect = Rect::from_min_size(
                        Pos2::new(tile_left, row_alloc.min.y),
                        Vec2::new(tile_w, 34.0),
                    );
                    // Level-2 Tab Stack colored connector rail along left edge (#101)
                    if let Some(rgb) = stack_rgb {
                        let rail_col = Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
                        ui.painter().line_segment(
                            [
                                Pos2::new(drawer_rect.min.x + 5.0, tile_rect.min.y - 2.0),
                                Pos2::new(drawer_rect.min.x + 5.0, tile_rect.max.y + 2.0),
                            ],
                            Stroke::new(2.0_f32, rail_col),
                        );
                    }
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

                    let fill = if is_multi_selected {
                        p.accent_soft
                    } else if active {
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
                        Stroke::new(
                            1.0_f32,
                            if is_multi_selected { p.accent } else { p.border },
                        ),
                        StrokeKind::Inside,
                    );

                    // Active / split indicator bar locked to the left edge
                    if active || in_split {
                        let bar_col = if tab.is_private {
                            p.private_accent
                        } else if active {
                            p.accent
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

                    // Multi-Account Container bottom accent bar (#16)
                    if let Some(cid) = &tab.container {
                        let c_rgb = self
                            .settings
                            .containers
                            .iter()
                            .find(|c| &c.id == cid)
                            .map(|c| c.color_rgb)
                            .unwrap_or([99, 102, 241]);
                        let c_col = Color32::from_rgb(c_rgb[0], c_rgb[1], c_rgb[2]);
                        let bar = Rect::from_min_size(
                            Pos2::new(tile_rect.min.x + 6.0, tile_rect.max.y - 2.5),
                            Vec2::new((tile_rect.width() - 12.0).max(8.0), 2.0),
                        );
                        ui.painter().rect_filled(bar, CornerRadius::same(1), c_col);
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
                        let audio_glyph = if tab.muted { "M" } else { "♪" };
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
                        if anim_t > 0.85
                            && self.dragging_tab.is_none()
                            && !close_hovered
                            && !mute_hovered
                        {
                            hovered_tab_preview = Some((idx, tile_rect.max.y));
                        }
                    }
                    if row_resp.clicked() {
                        if close_hovered {
                            close_idx = Some(idx);
                        } else if mute_hovered {
                            mute_idx = Some(idx);
                        } else {
                            let mods = ui.input(|i| i.modifiers);
                            if mods.ctrl || mods.command || mods.shift {
                                click_select_mod = Some((idx, mods.ctrl || mods.command, mods.shift));
                            } else {
                                select_idx = Some(idx);
                            }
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

                if let Some(grp_name) = toggle_group_collapse {
                    if !self.collapsed_groups.remove(&grp_name) {
                        self.collapsed_groups.insert(grp_name);
                    }
                }
            });

        let mut detach_drag_idx: Option<usize> = None;
        if ui.input(|i| !i.pointer.primary_down()) {
            if let Some(drag_idx) = self.dragging_tab.take() {
                // Dragging a tab >120px horizontally out of the sidebar tears it off into a new window (#15)
                if let Some(pt) = ui.input(|i| i.pointer.hover_pos()) {
                    let torn_out = match self.settings.tab_position {
                        TabPosition::Right => pt.x < drawer_rect.min.x - 120.0,
                        _ => pt.x > drawer_rect.max.x + 120.0,
                    };
                    if torn_out && self.tabs.len() > 1 {
                        detach_drag_idx = Some(drag_idx);
                    }
                }
            }
        }
        if let Some(d_idx) = detach_drag_idx {
            self.detach_tab_to_window(d_idx);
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
        // Rich Tab Hover Preview Card strictly clamped inside `drawer_rect` (#102)
        if let Some((h_idx, y_bottom)) = hovered_tab_preview {
            if let Some(tab) = self.tabs.get(h_idx) {
                let card_w = (drawer_rect.width() - 16.0).max(120.0);
                let card_h = 94.0;
                let max_card_y = (drawer_rect.max.y - 126.0 - card_h).max(drawer_rect.min.y + 8.0);
                let card_y = (y_bottom + 6.0).clamp(drawer_rect.min.y + 8.0, max_card_y);
                let card_rect = Rect::from_min_size(
                    Pos2::new(drawer_rect.min.x + 8.0, card_y),
                    Vec2::new(card_w, card_h),
                );
                ui.painter().rect_filled(card_rect, CornerRadius::same(9), p.sidebar_bg);
                ui.painter().rect_stroke(
                    card_rect,
                    CornerRadius::same(9),
                    Stroke::new(1.0_f32, p.accent),
                    StrokeKind::Inside,
                );
                // Header: Title + optional group/private tag
                ui.painter().text(
                    Pos2::new(card_rect.min.x + 9.0, card_rect.min.y + 14.0),
                    egui::Align2::LEFT_CENTER,
                    truncate(&tab.title, 26),
                    FontId::proportional(11.5),
                    p.text,
                );
                let tag = if tab.is_private {
                    "Private".to_string()
                } else if let Some(g) = &tab.group {
                    truncate(g, 10)
                } else if tab.pinned {
                    "Pinned".to_string()
                } else {
                    String::new()
                };
                if !tag.is_empty() {
                    ui.painter().text(
                        Pos2::new(card_rect.max.x - 9.0, card_rect.min.y + 14.0),
                        egui::Align2::RIGHT_CENTER,
                        tag,
                        FontId::proportional(9.5),
                        p.accent,
                    );
                }
                // Middle: 2-line live Markdown/content preview snippet
                let raw_preview = if tab.is_hibernated() {
                    "Tab hibernated — click to wake".to_string()
                } else {
                    let md = tab.extracted_markdown();
                    let cleaned: String = md
                        .lines()
                        .map(|l| l.trim().trim_start_matches('#').trim())
                        .filter(|l| !l.is_empty())
                        .take(3)
                        .collect::<Vec<_>>()
                        .join(" ");
                    if cleaned.is_empty() {
                        tab.url.clone()
                    } else {
                        cleaned
                    }
                };
                let line1: String = raw_preview.chars().take(34).collect();
                let line2: String = raw_preview.chars().skip(34).take(34).collect();
                ui.painter().text(
                    Pos2::new(card_rect.min.x + 9.0, card_rect.min.y + 34.0),
                    egui::Align2::LEFT_CENTER,
                    line1,
                    FontId::proportional(10.0),
                    p.text_muted,
                );
                if !line2.is_empty() {
                    ui.painter().text(
                        Pos2::new(card_rect.min.x + 9.0, card_rect.min.y + 49.0),
                        egui::Align2::LEFT_CENTER,
                        format!("{line2}…"),
                        FontId::proportional(10.0),
                        p.text_muted,
                    );
                }
                // Divider + Telemetry Footer
                ui.painter().line_segment(
                    [
                        Pos2::new(card_rect.min.x + 8.0, card_rect.min.y + 64.0),
                        Pos2::new(card_rect.max.x - 8.0, card_rect.min.y + 64.0),
                    ],
                    Stroke::new(1.0_f32, p.border),
                );
                let eng = if tab.is_hibernated() {
                    "Sleeping"
                } else if tab.use_webview2 {
                    "WebView2"
                } else {
                    "Rust"
                };
                let mut foot = format!("{} • {eng}", truncate(&domain_from_url(&tab.url), 16));
                if let Some(ms) = tab.last_load_ms {
                    foot.push_str(&format!(" • {ms}ms"));
                } else if tab.blocked_count > 0 {
                    foot.push_str(&format!(" • {} blk", tab.blocked_count));
                }
                ui.painter().text(
                    Pos2::new(card_rect.min.x + 9.0, card_rect.min.y + 78.0),
                    egui::Align2::LEFT_CENTER,
                    truncate(&foot, 32),
                    FontId::proportional(9.5),
                    p.text_muted,
                );
            }
        }
        if open_new_tab_clicked {
            self.open_new_tab("samarium://newtab".to_string(), false, ctx);
        }
        if let Some((idx, ctrl, shift)) = click_select_mod {
            if let Some(target_id) = self.tabs.get(idx).map(|t| t.id) {
                if shift {
                    let anchor = self
                        .selection_anchor_tab
                        .or_else(|| self.tabs.get(self.active_tab).map(|t| t.id))
                        .unwrap_or(target_id);
                    let range = tab_ops::shift_select_range(&ordered_ws_ids, anchor, target_id);
                    if !ctrl {
                        self.selected_tabs.clear();
                    }
                    for id in range {
                        self.selected_tabs.insert(id);
                    }
                } else if ctrl {
                    if self.selected_tabs.is_empty() {
                        if let Some(active_id) = self.tabs.get(self.active_tab).map(|t| t.id) {
                            self.selected_tabs.insert(active_id);
                        }
                    }
                    if !self.selected_tabs.remove(&target_id) {
                        self.selected_tabs.insert(target_id);
                    }
                    self.selection_anchor_tab = Some(target_id);
                }
            }
        }
        if batch_clear_selected {
            self.selected_tabs.clear();
            self.selection_anchor_tab = None;
        }
        if batch_pin_selected {
            let ids: Vec<u64> = self.selected_tabs.iter().copied().collect();
            for t in &mut self.tabs {
                if ids.contains(&t.id) {
                    t.pinned = !t.pinned;
                }
            }
            self.selected_tabs.clear();
            self.persist_session();
            self.show_toast(format!("Toggled pin on {} tab(s)", ids.len()));
        }
        if batch_group_selected {
            let ids: Vec<u64> = self.selected_tabs.iter().copied().collect();
            let grp_name = self
                .tabs
                .iter()
                .find(|t| ids.contains(&t.id))
                .map(|t| domain_from_url(&t.url))
                .filter(|d| !d.is_empty())
                .unwrap_or_else(|| "Group".to_string());
            for t in &mut self.tabs {
                if ids.contains(&t.id) {
                    t.group = Some(grp_name.clone());
                }
            }
            self.selected_tabs.clear();
            self.persist_session();
            self.show_toast(format!("Grouped {} tab(s) as \"{grp_name}\"", ids.len()));
        }
        if batch_close_selected {
            let ids: Vec<u64> = self.selected_tabs.iter().copied().collect();
            self.selected_tabs.clear();
            self.selection_anchor_tab = None;
            self.close_tabs_by_ids(&ids);
        }
        if let Some(i) = select_idx {
            self.selected_tabs.clear();
            self.selection_anchor_tab = self.tabs.get(i).map(|t| t.id);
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
                    let icons = ["●", "★", "▲", "♥", "⚙", "♪", "+", "»"];
                    if pill_chip(ui, &self.new_workspace_icon, p, false).clicked() {
                        let cur = icons
                            .iter()
                            .position(|&ic| ic == self.new_workspace_icon)
                            .unwrap_or(0);
                        self.new_workspace_icon = icons[(cur + 1) % icons.len()].to_string();
                    }
                    let resp = ui.add(
                        TextEdit::singleline(&mut self.new_workspace_name)
                            .hint_text("Workspace…")
                            .desired_width(100.0),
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
                                icon: self.new_workspace_icon.clone(),
                                theme_override: None,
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
                            .inner_margin(Margin::symmetric(8, 4))
                            .show(ui, |ui| {
                                let label_txt = if ws.icon.is_empty() {
                                    ws.name.clone()
                                } else {
                                    format!("{} {}", ws.icon, ws.name)
                                };
                                if ui
                                    .add(
                                        egui::Label::new(
                                            RichText::new(label_txt)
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
                    // Quick Persistent Sidebar Web Panel pills (#14)
                    for panel in self.settings.sidebar_web_panels.clone() {
                        let is_open = self.active_web_panel.as_deref() == Some(panel.id.as_str());
                        if pill_chip(ui, &panel.icon, p, is_open).clicked() {
                            if is_open {
                                self.active_web_panel = None;
                            } else {
                                self.active_web_panel = Some(panel.id.clone());
                            }
                        }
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

    fn render_sidebar_web_panel(&mut self, ctx: &egui::Context) {
        let Some(active_id) = self.active_web_panel.clone() else {
            return;
        };
        let Some(panel_idx) = self
            .settings
            .sidebar_web_panels
            .iter()
            .position(|p| p.id == active_id)
        else {
            self.active_web_panel = None;
            return;
        };
        let panel_title = self.settings.sidebar_web_panels[panel_idx].title.clone();
        let panel_url = self.settings.sidebar_web_panels[panel_idx].url.clone();
        let synthetic_id = u64::MAX - 1000 - (panel_idx as u64);
        let p = self.palette();

        let mut close_panel = false;
        let mut open_in_tab: Option<String> = None;
        let mut reload_panel = false;
        let mut switch_panel: Option<String> = None;
        let mut remove_panel_idx: Option<usize> = None;
        let mut add_new_panel: Option<(String, String)> = None;

        let side_panel = if self.settings.tab_position == TabPosition::Right {
            egui::SidePanel::right("persistent_sidebar_web_panel")
        } else {
            egui::SidePanel::left("persistent_sidebar_web_panel")
        };

        side_panel
            .resizable(true)
            .default_width(self.web_panel_width)
            .width_range(260.0..=560.0)
            .frame(
                Frame::new()
                    .fill(p.sidebar_bg)
                    .stroke(Stroke::new(1.0_f32, p.border))
                    .inner_margin(Margin::same(6)),
            )
            .show(ctx, |ui| {
                self.web_panel_width = ui.available_width().clamp(260.0, 560.0);
                // Panel header + switcher strip
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    for wp in &self.settings.sidebar_web_panels {
                        let is_cur = wp.id == active_id;
                        if pill_chip(ui, &truncate(&wp.title, 10), p, is_cur).clicked() {
                            switch_panel = Some(wp.id.clone());
                        }
                    }
                    if pill_chip(ui, "+", p, self.adding_web_panel).clicked() {
                        self.adding_web_panel = !self.adding_web_panel;
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if icon_button(ui, "×", 12.0, p, false, "Close Web Panel (Alt+P)").clicked() {
                            close_panel = true;
                        }
                        if icon_button(ui, "↗", 12.0, p, false, "Open in Full Tab").clicked() {
                            open_in_tab = Some(panel_url.clone());
                        }
                        if icon_button(ui, "↻", 12.5, p, false, "Reload Web Panel").clicked() {
                            reload_panel = true;
                        }
                    });
                });

                if self.adding_web_panel {
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.add(
                            TextEdit::singleline(&mut self.new_panel_title)
                                .hint_text("Title")
                                .desired_width(86.0),
                        );
                        ui.add(
                            TextEdit::singleline(&mut self.new_panel_url)
                                .hint_text("https://...")
                                .desired_width(136.0),
                        );
                        if pill_chip(ui, "Add", p, true).clicked()
                            && !self.new_panel_url.trim().is_empty()
                        {
                            let t = if self.new_panel_title.trim().is_empty() {
                                domain_from_url(&self.new_panel_url)
                            } else {
                                self.new_panel_title.trim().to_string()
                            };
                            let u = resolve_input(&self.new_panel_url, self.search_engine());
                            add_new_panel = Some((t, u));
                            self.new_panel_title.clear();
                            self.new_panel_url.clear();
                            self.adding_web_panel = false;
                        }
                    });
                } else {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("{} • {}", panel_title, domain_from_url(&panel_url)))
                                .size(11.0)
                                .color(p.text_muted),
                        );
                        if self.settings.sidebar_web_panels.len() > 1 {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui
                                    .add(
                                        egui::Label::new(
                                            RichText::new("Remove").size(10.5).color(p.text_muted),
                                        )
                                        .sense(Sense::click()),
                                    )
                                    .clicked()
                                {
                                    remove_panel_idx = Some(panel_idx);
                                }
                            });
                        }
                    });
                }

                ui.add_space(4.0);
                let panel_rect = ui.available_rect_before_wrap();
                ui.painter().rect_filled(panel_rect, CornerRadius::same(6), p.viewport_bg);
                ui.painter().rect_stroke(
                    panel_rect,
                    CornerRadius::same(6),
                    Stroke::new(1.0_f32, p.border),
                    StrokeKind::Inside,
                );
                if panel_rect.width() > 60.0 && panel_rect.height() > 60.0 {
                    self.frame_webview_slots.push((
                        synthetic_id,
                        panel_url.clone(),
                        panel_rect.shrink(1.0),
                        self.settings.default_zoom_percent,
                        None,
                    ));
                }
            });

        if reload_panel {
            self.webview_host.reload(synthetic_id);
        }
        if let Some(u) = open_in_tab {
            self.open_new_tab(u, false, ctx);
        }
        if let Some(next_id) = switch_panel {
            self.active_web_panel = Some(next_id);
        }
        if let Some((title, url)) = add_new_panel {
            let icon = title
                .chars()
                .next()
                .map(|c| c.to_ascii_uppercase().to_string())
                .unwrap_or_else(|| "P".to_string());
            let id = format!(
                "panel_{}",
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_millis())
                    .unwrap_or(1)
            );
            self.settings.sidebar_web_panels.push(SidebarWebPanel {
                id: id.clone(),
                title,
                url,
                icon,
            });
            self.active_web_panel = Some(id);
            self.persist_settings(ctx);
        }
        if let Some(rm_idx) = remove_panel_idx {
            if rm_idx < self.settings.sidebar_web_panels.len() {
                self.webview_host.close_tab(synthetic_id);
                self.settings.sidebar_web_panels.remove(rm_idx);
                self.active_web_panel = self
                    .settings
                    .sidebar_web_panels
                    .first()
                    .map(|p| p.id.clone());
                self.persist_settings(ctx);
            }
        }
        if close_panel {
            self.active_web_panel = None;
        }
    }

    fn render_content(&mut self, ctx: &egui::Context) {
        self.hovered_link = None;
        // (tab_idx, url, disposition: 0 = same tab, 1 = background tab, 2 = split pane)
        let mut pending_nav: Option<(usize, String, u8)> = None;
        let mut focus_pane: Option<usize> = None;
        let mut close_split_idx: Option<usize> = None;
        let mut set_layout_count: Option<usize> = None;
        let p = self.palette();

        // Keep only valid extra split pane indices (up to 3 -> 4-pane 2x2 grid!)
        let valid_splits: Vec<usize> = self
            .split_tabs
            .iter()
            .copied()
            .filter(|&i| i < self.tabs.len() && i != self.active_tab)
            .take(3)
            .collect();

        let render_pane_header = |ui: &mut egui::Ui,
                                  title: &str,
                                  pane_idx: usize,
                                  total_panes: usize,
                                  focus_out: &mut Option<usize>,
                                  close_out: &mut Option<usize>,
                                  layout_out: &mut Option<usize>| {
            Frame::new()
                .fill(p.surface)
                .stroke(Stroke::new(1.0_f32, p.border))
                .corner_radius(CornerRadius::same(7))
                .inner_margin(Margin::symmetric(8, 2))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        ui.label(
                            RichText::new(truncate(title, 26))
                                .size(11.5)
                                .color(p.text_muted),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if icon_button(ui, "×", 11.5, p, false, "Close Pane").clicked() {
                                *close_out = Some(pane_idx);
                            }
                            if icon_button(ui, "<>", 11.5, p, false, "Swap with Primary").clicked() {
                                *focus_out = Some(pane_idx);
                            }
                            for (cnt, lbl) in [(4usize, "2x2"), (3usize, "3P"), (2usize, "2P")] {
                                if pill_chip(ui, lbl, p, total_panes == cnt).clicked() {
                                    *layout_out = Some(cnt);
                                }
                            }
                        });
                    });
                });
        };

        egui::CentralPanel::default()
            .frame(Frame::new().fill(p.shell_bg).inner_margin(Margin::ZERO))
            .show(ctx, |ui| {
                let total_panes = 1 + valid_splits.len();
                match valid_splits.as_slice() {
                    [] => {
                        if let Some((url, disp)) =
                            self.render_tab_pane(ui, self.active_tab, true, false, ctx)
                        {
                            pending_nav = Some((self.active_tab, url, disp));
                        }
                    }
                    &[right_idx] => {
                        // 2-pane horizontal split
                        let total_w = ui.available_width();
                        let left_w = ((total_w - 8.0) * self.split_ratio)
                            .clamp(220.0, (total_w - 228.0).max(220.0));
                        let right_w = (total_w - left_w - 8.0).max(180.0);
                        let avail_h = ui.available_height();

                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = 0.0;
                            ui.allocate_ui(Vec2::new(left_w, avail_h), |ui| {
                                if let Some((url, disp)) =
                                    self.render_tab_pane(ui, self.active_tab, true, false, ctx)
                                {
                                    pending_nav = Some((self.active_tab, url, disp));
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
                                    let t = self.tabs[right_idx].title.clone();
                                    render_pane_header(
                                        ui,
                                        &t,
                                        right_idx,
                                        total_panes,
                                        &mut focus_pane,
                                        &mut close_split_idx,
                                        &mut set_layout_count,
                                    );
                                    ui.add_space(3.0);
                                    if let Some((url, disp)) =
                                        self.render_tab_pane(ui, right_idx, false, true, ctx)
                                    {
                                        pending_nav = Some((right_idx, url, disp));
                                    }
                                });
                            });
                        });
                    }
                    &[p2, p3] => {
                        // 3-pane split: left primary + right stacked top/bottom
                        let total_w = ui.available_width();
                        let left_w = ((total_w - 8.0) * self.split_ratio)
                            .clamp(220.0, (total_w - 228.0).max(220.0));
                        let right_w = (total_w - left_w - 8.0).max(180.0);
                        let avail_h = ui.available_height();
                        let top_h = ((avail_h - 8.0) * self.split_v_ratio)
                            .clamp(140.0, (avail_h - 148.0).max(140.0));
                        let bot_h = (avail_h - top_h - 8.0).max(120.0);

                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = 0.0;
                            ui.allocate_ui(Vec2::new(left_w, avail_h), |ui| {
                                if let Some((url, disp)) =
                                    self.render_tab_pane(ui, self.active_tab, true, false, ctx)
                                {
                                    pending_nav = Some((self.active_tab, url, disp));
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
                                    ui.spacing_mut().item_spacing.y = 0.0;
                                    ui.allocate_ui(Vec2::new(right_w, top_h), |ui| {
                                        ui.vertical(|ui| {
                                            let t = self.tabs[p2].title.clone();
                                            render_pane_header(
                                                ui,
                                                &t,
                                                p2,
                                                total_panes,
                                                &mut focus_pane,
                                                &mut close_split_idx,
                                                &mut set_layout_count,
                                            );
                                            ui.add_space(3.0);
                                            if let Some((url, disp)) =
                                                self.render_tab_pane(ui, p2, false, true, ctx)
                                            {
                                                pending_nav = Some((p2, url, disp));
                                            }
                                        });
                                    });
                                    let (h_rect, h_resp) = ui
                                        .allocate_exact_size(Vec2::new(right_w, 8.0), Sense::drag());
                                    if h_resp.hovered() || h_resp.dragged() {
                                        ctx.set_cursor_icon(CursorIcon::ResizeVertical);
                                        ui.painter().rect_filled(
                                            Rect::from_center_size(h_rect.center(), Vec2::new(48.0, 3.0)),
                                            CornerRadius::same(2),
                                            p.accent,
                                        );
                                    }
                                    if h_resp.dragged() {
                                        let delta = h_resp.drag_delta().y / avail_h.max(1.0);
                                        self.split_v_ratio = (self.split_v_ratio + delta).clamp(0.25, 0.75);
                                    }
                                    ui.allocate_ui(Vec2::new(right_w, bot_h), |ui| {
                                        ui.vertical(|ui| {
                                            let t = self.tabs[p3].title.clone();
                                            render_pane_header(
                                                ui,
                                                &t,
                                                p3,
                                                total_panes,
                                                &mut focus_pane,
                                                &mut close_split_idx,
                                                &mut set_layout_count,
                                            );
                                            ui.add_space(3.0);
                                            if let Some((url, disp)) =
                                                self.render_tab_pane(ui, p3, false, true, ctx)
                                            {
                                                pending_nav = Some((p3, url, disp));
                                            }
                                        });
                                    });
                                });
                            });
                        });
                    }
                    &[p2, p3, p4] => {
                        // 4-pane 2x2 grid split (#12)
                        let total_w = ui.available_width();
                        let left_w = ((total_w - 8.0) * self.split_ratio)
                            .clamp(200.0, (total_w - 208.0).max(200.0));
                        let right_w = (total_w - left_w - 8.0).max(180.0);
                        let avail_h = ui.available_height();
                        let top_h = ((avail_h - 8.0) * self.split_v_ratio)
                            .clamp(140.0, (avail_h - 148.0).max(140.0));
                        let bot_h = (avail_h - top_h - 8.0).max(120.0);

                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 0.0;
                            // Top row: active_tab | p2
                            ui.allocate_ui(Vec2::new(total_w, top_h), |ui| {
                                ui.horizontal_top(|ui| {
                                    ui.spacing_mut().item_spacing.x = 0.0;
                                    ui.allocate_ui(Vec2::new(left_w, top_h), |ui| {
                                        if let Some((url, disp)) =
                                            self.render_tab_pane(ui, self.active_tab, true, false, ctx)
                                        {
                                            pending_nav = Some((self.active_tab, url, disp));
                                        }
                                    });
                                    let (v_rect, v_resp) =
                                        ui.allocate_exact_size(Vec2::new(8.0, top_h), Sense::drag());
                                    if v_resp.hovered() || v_resp.dragged() {
                                        ctx.set_cursor_icon(CursorIcon::ResizeHorizontal);
                                        ui.painter().rect_filled(
                                            Rect::from_center_size(v_rect.center(), Vec2::new(3.0, 36.0)),
                                            CornerRadius::same(2),
                                            p.accent,
                                        );
                                    }
                                    if v_resp.dragged() {
                                        let delta = v_resp.drag_delta().x / total_w.max(1.0);
                                        self.split_ratio = (self.split_ratio + delta).clamp(0.25, 0.75);
                                    }
                                    ui.allocate_ui(Vec2::new(right_w, top_h), |ui| {
                                        ui.vertical(|ui| {
                                            let t = self.tabs[p2].title.clone();
                                            render_pane_header(
                                                ui,
                                                &t,
                                                p2,
                                                total_panes,
                                                &mut focus_pane,
                                                &mut close_split_idx,
                                                &mut set_layout_count,
                                            );
                                            ui.add_space(3.0);
                                            if let Some((url, disp)) =
                                                self.render_tab_pane(ui, p2, false, true, ctx)
                                            {
                                                pending_nav = Some((p2, url, disp));
                                            }
                                        });
                                    });
                                });
                            });
                            // Horizontal grid divider
                            let (h_rect, h_resp) =
                                ui.allocate_exact_size(Vec2::new(total_w, 8.0), Sense::drag());
                            if h_resp.hovered() || h_resp.dragged() {
                                ctx.set_cursor_icon(CursorIcon::ResizeVertical);
                                ui.painter().rect_filled(
                                    Rect::from_center_size(h_rect.center(), Vec2::new(64.0, 3.0)),
                                    CornerRadius::same(2),
                                    p.accent,
                                );
                            }
                            if h_resp.dragged() {
                                let delta = h_resp.drag_delta().y / avail_h.max(1.0);
                                self.split_v_ratio = (self.split_v_ratio + delta).clamp(0.25, 0.75);
                            }
                            // Bottom row: p3 | p4
                            ui.allocate_ui(Vec2::new(total_w, bot_h), |ui| {
                                ui.horizontal_top(|ui| {
                                    ui.spacing_mut().item_spacing.x = 0.0;
                                    ui.allocate_ui(Vec2::new(left_w, bot_h), |ui| {
                                        ui.vertical(|ui| {
                                            let t = self.tabs[p3].title.clone();
                                            render_pane_header(
                                                ui,
                                                &t,
                                                p3,
                                                total_panes,
                                                &mut focus_pane,
                                                &mut close_split_idx,
                                                &mut set_layout_count,
                                            );
                                            ui.add_space(3.0);
                                            if let Some((url, disp)) =
                                                self.render_tab_pane(ui, p3, false, true, ctx)
                                            {
                                                pending_nav = Some((p3, url, disp));
                                            }
                                        });
                                    });
                                    ui.allocate_exact_size(Vec2::new(8.0, bot_h), Sense::hover());
                                    ui.allocate_ui(Vec2::new(right_w, bot_h), |ui| {
                                        ui.vertical(|ui| {
                                            let t = self.tabs[p4].title.clone();
                                            render_pane_header(
                                                ui,
                                                &t,
                                                p4,
                                                total_panes,
                                                &mut focus_pane,
                                                &mut close_split_idx,
                                                &mut set_layout_count,
                                            );
                                            ui.add_space(3.0);
                                            if let Some((url, disp)) =
                                                self.render_tab_pane(ui, p4, false, true, ctx)
                                            {
                                                pending_nav = Some((p4, url, disp));
                                            }
                                        });
                                    });
                                });
                            });
                        });
                    }
                    _ => {}
                }
            });

        if let Some(rm) = close_split_idx {
            self.split_tabs.retain(|&i| i != rm);
        }
        if let Some(cnt) = set_layout_count {
            self.set_split_pane_count(cnt, ctx);
        }
        if let Some(new_active) = focus_pane {
            let old = self.active_tab;
            if let Some(pos) = self.split_tabs.iter().position(|&i| i == new_active) {
                self.split_tabs[pos] = old;
            }
            self.active_tab = new_active;
            let active_id = self.tabs[new_active].id;
            self.record_mru(active_id);
            self.sync_address_bar();
        }
        if let Some((tab_idx, url, disp)) = pending_nav {
            let target = resolve_input(&url, self.search_engine());
            let is_private = self
                .tabs
                .get(tab_idx)
                .map(|t| t.is_private)
                .unwrap_or(false);
            match disp {
                1 => self.open_background_tab(target, is_private, ctx),
                2 => self.open_link_in_split(target, is_private, ctx),
                _ => self.navigate_tab(tab_idx, target, true, ctx),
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
    ) -> Option<(String, u8)> {
        let p = self.palette();
        let mut clicked_nav: Option<(String, u8)> = None;
        let in_split = !self.split_tabs.is_empty();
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
                let pane_rect = ui.max_rect();
                if is_primary {
                    self.active_viewport_rect = pane_rect;
                }
                let url = self.tabs[tab_idx].url.clone();
                if url.starts_with("samarium://") {
                    clicked_nav = self.render_internal_page(ui, &url, ctx).map(|u| (u, 0));
                    return;
                }
                if self.tabs[tab_idx].use_webview2 && !self.tabs[tab_idx].reader_mode {
                    let zoom = self
                        .settings
                        .site_zooms
                        .get(&domain_from_url(&url))
                        .copied()
                        .unwrap_or(self.settings.default_zoom_percent);
                    if pane_rect.width() > 40.0 && pane_rect.height() > 40.0 {
                        self.frame_webview_slots.push((
                            self.tabs[tab_idx].id,
                            url.clone(),
                            pane_rect,
                            zoom,
                            self.tabs[tab_idx].container.clone(),
                        ));
                    }
                    ui.centered_and_justified(|ui| {
                        ui.label(
                            RichText::new(format!("WebView2 active: {}", domain_from_url(&url)))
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
                                ui.label(RichText::new("Tab Hibernated").size(18.0).strong().color(p.text));
                                ui.label(RichText::new("Memory freed while inactive.").size(13.0).color(p.text_muted));
                                ui.add_space(12.0);
                                if pill_chip(ui, "Wake Tab", p, true).clicked() {
                                    clicked_nav = Some((tab.url.clone(), 0));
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
                                                clicked_nav = Some((url.clone(), 0));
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
                                        clicked_nav = Some((resolved, 0));
                                    }
                                }
                                if let Some(href) =
                                    interaction.middle_clicked_link.or(interaction.ctrl_clicked_link)
                                {
                                    if let Some(resolved) = resolve_url(&tab.url, &href) {
                                        clicked_nav = Some((resolved, 1));
                                    }
                                }
                                if let Some(href) = interaction.split_clicked_link {
                                    if let Some(resolved) = resolve_url(&tab.url, &href) {
                                        clicked_nav = Some((resolved, 2));
                                    }
                                }
                                if let Some(form_url) = interaction.form_submit {
                                    if let Some(resolved) = resolve_url(&tab.url, &form_url) {
                                        clicked_nav = Some((resolved, 0));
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

        egui::Window::new(format!("Shield • {domain}"))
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
                        // #188 Live active downloads with speed sparkline & ETA
                        for ad in self.active_downloads.iter().filter(|d| !d.completed).take(2) {
                            Frame::new()
                                .fill(p.sidebar_bg)
                                .stroke(Stroke::new(1.0_f32, p.accent))
                                .corner_radius(CornerRadius::same(8))
                                .inner_margin(Margin::symmetric(10, 6))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(RichText::new(truncate(&ad.filename, 22)).strong().size(11.5).color(p.text));
                                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                            ui.label(RichText::new(ad.eta_label()).size(10.5).color(p.accent));
                                        });
                                    });
                                    ui.horizontal(|ui| {
                                        storage_tools::paint_sparkline(
                                            ui,
                                            &ad.speed_samples_kbps,
                                            Vec2::new(160.0, 22.0),
                                            p.success,
                                            p,
                                        );
                                        ui.label(
                                            RichText::new(format!("{:.0} KB/s", ad.current_kbps()))
                                                .size(10.5)
                                                .color(p.text_muted),
                                        );
                                    });
                                });
                            ui.add_space(4.0);
                        }
                        if dls.is_empty() && self.active_downloads.is_empty() {
                            ui.label(RichText::new("No downloads yet.").size(12.0).color(p.text_muted));
                        } else {
                            let mut copied_path: Option<String> = None;
                            for dl in dls.iter().take(5) {
                                let card_resp = Frame::new()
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
                                                // #200 Reveal in Explorer & Copy File Path
                                                if pill_chip(ui, "Copy", p, false).clicked() {
                                                    copied_path = Some(dl.save_path.clone());
                                                }
                                                if pill_chip(ui, "Reveal", p, false).clicked() {
                                                    storage_tools::reveal_in_explorer(&dl.save_path);
                                                }
                                                if pill_chip(ui, "Open", p, false).clicked() {
                                                    let _ = std::process::Command::new("cmd")
                                                        .args(["/C", "start", "", &dl.save_path])
                                                        .spawn();
                                                }
                                            });
                                        });
                                    })
                                    .response
                                    .interact(Sense::drag());
                                // #192 Drag Completed Download Out of Popover
                                if card_resp.drag_stopped() {
                                    if let Some(pt) = ui.input(|i| i.pointer.hover_pos()) {
                                        if !card_resp.rect.expand(40.0).contains(pt) {
                                            set_clipboard_text(&dl.save_path);
                                            storage_tools::reveal_in_explorer(&dl.save_path);
                                            copied_path = Some(dl.save_path.clone());
                                        }
                                    }
                                }
                                ui.add_space(4.0);
                            }
                            if let Some(cp) = copied_path {
                                set_clipboard_text(&cp);
                                self.show_toast(format!("Copied path: {}", truncate(&cp, 46)));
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
                        if pill_chip(ui, "Full-Page Scrolling Screenshot", p, false).clicked() {
                            self.take_full_page_screenshot(ctx);
                            close_pop = true;
                        }
                        ui.add_space(5.0);
                        if pill_chip(ui, "Export Page as PDF (Ctrl+P)", p, false).clicked() {
                            self.export_active_to_pdf();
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
            ("Split View: 2-Pane".into(), "Layout".into(), CommandAction::SplitGrid(2)),
            ("Split View: 3-Pane".into(), "Layout".into(), CommandAction::SplitGrid(3)),
            ("Split View: 4-Pane (2x2 Grid)".into(), "Layout".into(), CommandAction::SplitGrid(4)),
            ("Close All Split Panes".into(), "Layout".into(), CommandAction::CloseSplitPanes),
            ("Toggle Persistent Sidebar Web Panel".into(), "Alt+P".into(), CommandAction::ToggleWebPanel),
            ("Toggle DevTools (DOM / Console / Network)".into(), "F12".into(), CommandAction::ToggleDevTools),
            ("Open Gemini AI Sidebar".into(), "AI".into(), CommandAction::ToggleGemini),
            ("Open Side Notes & Web Clipper".into(), "Notes".into(), CommandAction::ToggleNotes),
            ("Open Bitwarden / Password Vault".into(), "Vault".into(), CommandAction::ToggleVault),
            ("Toggle Reader Mode".into(), "Alt+R".into(), CommandAction::ToggleReaderMode),
            ("Toggle Engine Mode (Rust / WebView2)".into(), "Dual-Mode".into(), CommandAction::ToggleEngineMode),
            ("Take Window Screenshot".into(), "Ctrl+Shift+S".into(), CommandAction::TakeScreenshot),
            ("Hibernate Inactive Tabs".into(), "Free RAM".into(), CommandAction::HibernateInactive),
            ("Toggle Ad & Tracker Blocker".into(), if self.settings.adblock_enabled { "On" } else { "Off" }.into(), CommandAction::ToggleAdBlock),
            ("Switch Tab Bar Placement (Left/Right/Top/Bottom)".into(), "Layout".into(), CommandAction::ToggleTabPosition),
            ("Cycle Theme".into(), self.settings.theme.name().into(), CommandAction::CycleTheme),
            ("Close Other Tabs".into(), "Tab Cleanup".into(), CommandAction::CloseOtherTabs),
            ("Close Duplicate Tabs".into(), "Tab Cleanup".into(), CommandAction::CloseDuplicateTabs),
            ("Auto-Group Tabs (Tab Islands)".into(), "Organize".into(), CommandAction::AutoGroupTabs),
            ("Detach Active Tab to New Window".into(), "Tear-Off".into(), CommandAction::DetachActiveTab),
            ("Saved Window Sessions (Save / Restore)".into(), "Ctrl+Shift+M".into(), CommandAction::OpenSessionsModal),
            ("QR Code for Active URL".into(), "Share".into(), CommandAction::ShowQrCode),
            ("Export Page to PDF / Print".into(), "Ctrl+P".into(), CommandAction::ExportPdf),
            ("Full-Page Scrolling Screenshot".into(), "Capture".into(), CommandAction::FullPageScreenshot),
            ("Copy Clean URL (Strip Tracking)".into(), "Ctrl+Shift+C".into(), CommandAction::CopyCleanUrl),
            ("Toggle Clickable URL Breadcrumbs".into(), "Ctrl+Shift+U".into(), CommandAction::ToggleBreadcrumbs),
            ("Toggle Fullscreen Edge-Reveal".into(), "F11".into(), CommandAction::ToggleFullscreen),
            ("Global Quick-Search Bar".into(), "Win+Alt+Space".into(), CommandAction::OpenQuickSearch),
            ("Share Active Page (Windows Share)".into(), "Share".into(), CommandAction::ShareActivePage),
            ("Minimize to System Tray".into(), "Tray".into(), CommandAction::HideToTray),
            ("New Disposable Sandbox Tab".into(), "Ephemeral".into(), CommandAction::NewDisposableTab),
            ("Toggle Tor / Onion Proxy (127.0.0.1:9050)".into(), if self.settings.tor_proxy_enabled { "On" } else { "Off" }.into(), CommandAction::ToggleTorProxy),
            ("Inspect Active Site TLS Certificate".into(), "TLS".into(), CommandAction::InspectTlsCert),
            ("Instant Panic Button (Mute & Hide)".into(), "Ctrl+Shift+P".into(), CommandAction::TriggerPanic),
            ("Privacy & Fingerprint Audit Dashboard".into(), "samarium://privacy".into(), CommandAction::OpenUrl("samarium://privacy".into())),
            ("Boosts & Themes Marketplace".into(), "samarium://themes".into(), CommandAction::OpenUrl("samarium://themes".into())),
            ("Interactive Element Zapper (uBlock Picker)".into(), "Click to Hide".into(), CommandAction::StartElementZapper),
            ("Toggle Auto-Dark Mode for Any Website".into(), if self.settings.auto_dark_mode { "On" } else { "Off" }.into(), CommandAction::ToggleAutoDarkMode),
            ("Global Media Control Hub & Queue".into(), "Media".into(), CommandAction::OpenMediaHub),
            ("Add Active Tab to Media Queue".into(), "Playlist".into(), CommandAction::AddToMediaQueue),
            ("Offline Webpage Archive (MHTML)".into(), "Archive".into(), CommandAction::ArchiveMhtml),
            ("Offline Webpage Archive (Markdown Bundle)".into(), "Archive".into(), CommandAction::ArchiveMarkdown),
            ("RSS / Atom Feed Reader".into(), "samarium://feeds".into(), CommandAction::OpenUrl("samarium://feeds".into())),
            ("Custom Search Engine Manager".into(), "Aliases".into(), CommandAction::OpenUrl("samarium://settings/search".into())),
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
        for c in &self.settings.containers {
            items.push((
                format!("New Container Tab: {}", c.name),
                "Isolated Cookies".into(),
                CommandAction::NewContainerTab(c.id.clone()),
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
                    CommandAction::SplitGrid(n) => self.set_split_pane_count(n, ctx),
                    CommandAction::CloseSplitPanes => self.split_tabs.clear(),
                    CommandAction::ToggleWebPanel => {
                        if self.active_web_panel.is_some() {
                            self.active_web_panel = None;
                        } else if let Some(first) = self.settings.sidebar_web_panels.first() {
                            self.active_web_panel = Some(first.id.clone());
                        }
                    }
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
                            TabPosition::Left => TabPosition::Right,
                            TabPosition::Right => TabPosition::Top,
                            TabPosition::Top => TabPosition::Bottom,
                            TabPosition::Bottom => TabPosition::Left,
                        };
                        self.persist_settings(ctx);
                    }
                    CommandAction::CycleTheme => self.cycle_theme(ctx),
                    CommandAction::CloseOtherTabs => {
                        if let Some(active_id) = self.tabs.get(self.active_tab).map(|t| t.id) {
                            let metas = self.tab_metas();
                            let ids = tab_ops::ids_other_tabs(&metas, &self.active_workspace_id, active_id);
                            self.close_tabs_by_ids(&ids);
                        }
                    }
                    CommandAction::CloseDuplicateTabs => {
                        if let Some(active_id) = self.tabs.get(self.active_tab).map(|t| t.id) {
                            let metas = self.tab_metas();
                            let ids = tab_ops::ids_duplicate_tabs(&metas, &self.active_workspace_id, active_id);
                            self.close_tabs_by_ids(&ids);
                        }
                    }
                    CommandAction::AutoGroupTabs => self.auto_group_active_workspace(),
                    CommandAction::DetachActiveTab => self.detach_tab_to_window(self.active_tab),
                    CommandAction::OpenSessionsModal => self.show_sessions_modal = true,
                    CommandAction::NewContainerTab(cid) => {
                        self.open_container_tab(cid, "samarium://newtab".to_string(), ctx);
                    }
                    CommandAction::ShowQrCode => self.show_qr_modal = true,
                    CommandAction::ExportPdf => self.export_active_to_pdf(),
                    CommandAction::FullPageScreenshot => self.take_full_page_screenshot(ctx),
                    CommandAction::CopyCleanUrl => self.copy_clean_active_url(),
                    CommandAction::ToggleBreadcrumbs => {
                        self.show_breadcrumbs_bar = !self.show_breadcrumbs_bar;
                    }
                    CommandAction::ToggleFullscreen => {
                        self.is_fullscreen = !self.is_fullscreen;
                        ctx.send_viewport_cmd(ViewportCommand::Fullscreen(self.is_fullscreen));
                    }
                    CommandAction::OpenQuickSearch => {
                        self.show_quick_search_bar = true;
                        self.quick_search_query.clear();
                    }
                    CommandAction::ShareActivePage => {
                        let tab = &self.tabs[self.active_tab];
                        match win32_desktop::trigger_windows_share(&tab.title, &tab.url) {
                            Ok(()) => self.show_toast("Opened Windows Share / Mail client"),
                            Err(e) => self.show_toast(format!("Share failed: {e}")),
                        }
                    }
                    CommandAction::HideToTray => {
                        if let Some(hwnd) = self.main_hwnd {
                            win32_desktop::hide_window_to_tray(hwnd);
                        }
                    }
                    CommandAction::NewDisposableTab => {
                        self.open_new_tab("samarium://newtab".into(), true, ctx);
                        if let Some(t) = self.tabs.get_mut(self.active_tab) {
                            t.disposable = true;
                            t.container = Some(format!("disposable_{}", t.id));
                        }
                        self.show_toast("Opened Disposable Sandbox Tab (auto-burned on close)");
                    }
                    CommandAction::ToggleTorProxy => {
                        self.settings.tor_proxy_enabled = !self.settings.tor_proxy_enabled;
                        let persona = persona_from_settings(&self.settings, parse_cli_cdp_port());
                        self.webview_host.switch_persona(persona);
                        self.persist_settings(ctx);
                        self.show_toast(if self.settings.tor_proxy_enabled {
                            "Tor SOCKS5 proxy enabled (127.0.0.1:9050)"
                        } else {
                            "Tor proxy disabled"
                        });
                    }
                    CommandAction::InspectTlsCert => self.launch_tls_cert_inspector(ctx),
                    CommandAction::TriggerPanic => self.trigger_instant_panic(ctx),
                    CommandAction::StartElementZapper => {
                        let tid = self.tabs[self.active_tab].id;
                        self.webview_host.start_element_zapper(tid);
                        self.show_toast("Element Zapper active: click any page element to hide (Esc to cancel)");
                    }
                    CommandAction::ToggleAutoDarkMode => {
                        self.settings.auto_dark_mode = !self.settings.auto_dark_mode;
                        let tid = self.tabs[self.active_tab].id;
                        self.webview_host.set_auto_dark_mode(tid, self.settings.auto_dark_mode);
                        self.persist_settings(ctx);
                        self.show_toast(if self.settings.auto_dark_mode {
                            "Auto-Dark Mode enabled"
                        } else {
                            "Auto-Dark Mode disabled"
                        });
                    }
                    CommandAction::OpenMediaHub => self.show_media_hub = !self.show_media_hub,
                    CommandAction::AddToMediaQueue => {
                        let title = self.tabs[self.active_tab].title.clone();
                        let url = self.tabs[self.active_tab].url.clone();
                        self.settings.media_queue.push(MediaQueueItem {
                            title: title.clone(),
                            url,
                        });
                        self.persist_settings(ctx);
                        self.show_toast(format!("Added \"{}\" to Media Queue", truncate(&title, 32)));
                    }
                    CommandAction::ArchiveMhtml => self.archive_active_page(true),
                    CommandAction::ArchiveMarkdown => self.archive_active_page(false),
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
        let is_internal_slash = q.starts_with("samarium://") || q.starts_with('/');
        if (!is_internal_slash && q.len() < 2) || self.omnibox_items.is_empty() {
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

        let menu_w: f32 = 176.0;
        let screen = ctx.screen_rect();
        let multi_sel_count = if self.selected_tabs.contains(&self.tabs[idx].id) {
            self.selected_tabs
                .iter()
                .filter(|id| self.tabs.iter().any(|t| t.id == **id))
                .count()
        } else {
            0
        };
        let approx_menu_h: f32 = if multi_sel_count > 1 { 520.0 } else { 492.0 };
        let clamped_pos = Pos2::new(
            pos.x.clamp(8.0, (238.0_f32 - menu_w - 8.0).max(8.0)),
            pos.y.clamp(48.0, (screen.max.y - approx_menu_h).max(48.0)),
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
                        let tab_url = &self.tabs[idx].url;
                        let is_auto_pin = tab_ops::matches_domain_rule(tab_url, &self.settings.auto_pin_domains);
                        let is_hib_excl = tab_ops::matches_domain_rule(tab_url, &self.settings.hibernation_exclude_domains);
                        let container_lbl = self.tabs[idx]
                            .container
                            .as_deref()
                            .and_then(|cid| self.settings.containers.iter().find(|c| c.id == cid))
                            .map(|c| format!("Container: {}", c.name))
                            .unwrap_or_else(|| "Container: None".to_string());
                        let mut items: Vec<(String, &'static str)> = vec![
                            (if is_pinned { "Unpin Tab" } else { "Pin Tab" }.into(), "pin"),
                            ("Duplicate Tab".into(), "duplicate"),
                            ("Detach to New Window".into(), "detach"),
                            (container_lbl, "container"),
                            (if is_muted { "Unmute Tab" } else { "Mute Tab" }.into(), "mute"),
                            ("Picture-in-Picture".into(), "pip"),
                            (if has_group { "Remove Group" } else { "Group: Research" }.into(), "group"),
                            ("Auto-Group by Domain".into(), "auto_group"),
                            ("Split-Screen".into(), "split"),
                            ("Hibernate Tab".into(), "hibernate"),
                            (if is_auto_pin { "Remove Auto-Pin Rule" } else { "Always Pin Domain" }.into(), "auto_pin_domain"),
                            (if is_hib_excl { "Allow Hibernating Domain" } else { "Never Hibernate Domain" }.into(), "hib_exclude_domain"),
                            ("Close Other Tabs".into(), "close_others"),
                            ("Close Tabs Above".into(), "close_above"),
                            ("Close Tabs Below".into(), "close_below"),
                            ("Close Duplicates".into(), "close_dupes"),
                            ("Close Tab".into(), "close"),
                        ];
                        if multi_sel_count > 1 {
                            items.push((
                                format!("Close Selected ({multi_sel_count})"),
                                "close_selected",
                            ));
                        }
                        for (label, id) in items {
                            if id == "close_others" || id == "close" {
                                ui.separator();
                            }
                            let (rect, resp) =
                                ui.allocate_exact_size(Vec2::new(menu_w - 4.0, 25.0), Sense::click());
                            if resp.hovered() {
                                ui.painter().rect_filled(rect, CornerRadius::same(6), p.surface_hover);
                                ctx.set_cursor_icon(CursorIcon::PointingHand);
                            }
                            let col = if id.starts_with("close") {
                                Color32::from_rgb(248, 113, 113)
                            } else {
                                p.text
                            };
                            ui.painter().text(
                                Pos2::new(rect.min.x + 10.0, rect.center().y),
                                egui::Align2::LEFT_CENTER,
                                label,
                                FontId::proportional(12.0),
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
                    self.duplicate_tab_full(idx, ctx);
                }
                "detach" => {
                    self.detach_tab_to_window(idx);
                }
                "container" => {
                    self.cycle_tab_container(idx);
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
                        let lbl = tab_ops::domain_group_label(&self.tabs[idx].url)
                            .unwrap_or_else(|| "Research".to_string());
                        self.tabs[idx].group = Some(lbl);
                    }
                    self.persist_session();
                }
                "auto_group" => {
                    self.auto_group_active_workspace();
                }
                "auto_pin_domain" => {
                    if let Some(host) = tab_ops::extract_host_clean(&self.tabs[idx].url) {
                        if let Some(pos) = self
                            .settings
                            .auto_pin_domains
                            .iter()
                            .position(|d| d.eq_ignore_ascii_case(&host))
                        {
                            self.settings.auto_pin_domains.remove(pos);
                            self.show_toast(format!("Removed auto-pin rule for {host}"));
                        } else {
                            self.settings.auto_pin_domains.push(host.clone());
                            self.tabs[idx].pinned = true;
                            self.show_toast(format!("Always pinning {host}"));
                        }
                        self.persist_settings(ctx);
                        self.persist_session();
                    }
                }
                "hib_exclude_domain" => {
                    if let Some(host) = tab_ops::extract_host_clean(&self.tabs[idx].url) {
                        if let Some(pos) = self
                            .settings
                            .hibernation_exclude_domains
                            .iter()
                            .position(|d| d.eq_ignore_ascii_case(&host))
                        {
                            self.settings.hibernation_exclude_domains.remove(pos);
                            self.show_toast(format!("Allowed hibernating {host}"));
                        } else {
                            self.settings.hibernation_exclude_domains.push(host.clone());
                            self.show_toast(format!("Excluded {host} from hibernation"));
                        }
                        self.persist_settings(ctx);
                    }
                }
                "split" => {
                    self.add_tab_to_split(idx, ctx);
                }
                "hibernate" => {
                    if idx != self.active_tab {
                        self.tabs[idx].hibernate();
                        self.webview_host.close_tab(self.tabs[idx].id);
                    }
                }
                "close_others" => {
                    let keep_id = self.tabs[idx].id;
                    let ws = self.tabs[idx].workspace_id.clone();
                    let metas = self.tab_metas();
                    let ids = tab_ops::ids_other_tabs(&metas, &ws, keep_id);
                    self.close_tabs_by_ids(&ids);
                }
                "close_above" => {
                    let target_id = self.tabs[idx].id;
                    let ordered_ids: Vec<u64> = self
                        .workspace_ordered_tab_indices()
                        .into_iter()
                        .filter_map(|i| self.tabs.get(i).map(|t| t.id))
                        .collect();
                    let metas = self.tab_metas();
                    let ids = tab_ops::ids_tabs_above(&ordered_ids, &metas, target_id);
                    self.close_tabs_by_ids(&ids);
                }
                "close_below" => {
                    let target_id = self.tabs[idx].id;
                    let ordered_ids: Vec<u64> = self
                        .workspace_ordered_tab_indices()
                        .into_iter()
                        .filter_map(|i| self.tabs.get(i).map(|t| t.id))
                        .collect();
                    let metas = self.tab_metas();
                    let ids = tab_ops::ids_tabs_below(&ordered_ids, &metas, target_id);
                    self.close_tabs_by_ids(&ids);
                }
                "close_dupes" => {
                    let keep_id = self.tabs[idx].id;
                    let ws = self.tabs[idx].workspace_id.clone();
                    let metas = self.tab_metas();
                    let ids = tab_ops::ids_duplicate_tabs(&metas, &ws, keep_id);
                    self.close_tabs_by_ids(&ids);
                }
                "close_selected" => {
                    let ids: Vec<u64> = self.selected_tabs.iter().copied().collect();
                    self.selected_tabs.clear();
                    self.close_tabs_by_ids(&ids);
                }
                "close" => self.close_tab(idx),
                _ => {}
            }
        }

        if close_menu {
            self.tab_context_menu = None;
        }
    }

    fn render_mru_switcher(&mut self, ctx: &egui::Context) {
        if !self.show_mru_switcher {
            return;
        }
        let live: HashSet<u64> = self.tabs.iter().map(|t| t.id).collect();
        self.mru_tab_ids.retain(|id| live.contains(id));
        for t in &self.tabs {
            if !self.mru_tab_ids.contains(&t.id) {
                self.mru_tab_ids.push(t.id);
            }
        }
        if self.mru_tab_ids.is_empty() {
            self.show_mru_switcher = false;
            return;
        }
        let len = self.mru_tab_ids.len();
        if self.mru_selected >= len {
            self.mru_selected = 0;
        }

        let mut commit_tab_id: Option<u64> = None;
        let mut cancel = false;
        ctx.input(|i| {
            if i.key_pressed(Key::ArrowDown) {
                self.mru_selected = (self.mru_selected + 1) % len;
            }
            if i.key_pressed(Key::ArrowUp) {
                self.mru_selected = (self.mru_selected + len - 1) % len;
            }
            if i.key_pressed(Key::Escape) {
                cancel = true;
            } else if i.key_pressed(Key::Enter) || !i.modifiers.ctrl {
                commit_tab_id = Some(self.mru_tab_ids[self.mru_selected]);
            }
        });

        if cancel {
            self.show_mru_switcher = false;
            return;
        }

        let p = self.palette();
        let visible_ids: Vec<u64> = self.mru_tab_ids.iter().copied().take(10).collect();

        egui::Area::new(egui::Id::new("mru_tab_switcher_modal"))
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                Frame::new()
                    .fill(p.surface)
                    .stroke(Stroke::new(1.5_f32, p.accent))
                    .corner_radius(CornerRadius::same(14))
                    .inner_margin(Margin::same(14))
                    .show(ui, |ui| {
                        ui.set_width(500.0);
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("Recent Tabs (Ctrl+Tab)")
                                    .strong()
                                    .size(13.5)
                                    .color(p.text),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(
                                    RichText::new("Release Ctrl to switch • Esc to cancel")
                                        .size(11.0)
                                        .color(p.text_muted),
                                );
                            });
                        });
                        ui.add_space(6.0);
                        ui.separator();
                        ui.add_space(6.0);

                        for (pos, tid) in visible_ids.iter().enumerate() {
                            let Some(tab) = self.tabs.iter().find(|t| t.id == *tid) else {
                                continue;
                            };
                            let is_sel = pos == self.mru_selected;
                            let (rect, resp) =
                                ui.allocate_exact_size(Vec2::new(472.0, 38.0), Sense::click());
                            if is_sel || resp.hovered() {
                                ui.painter().rect_filled(
                                    rect,
                                    CornerRadius::same(8),
                                    if is_sel { p.accent_soft } else { p.surface_hover },
                                );
                                if is_sel {
                                    ui.painter().rect_stroke(
                                        rect,
                                        CornerRadius::same(8),
                                        Stroke::new(1.0_f32, p.accent),
                                        StrokeKind::Inside,
                                    );
                                }
                            }
                            let center = Pos2::new(rect.min.x + 20.0, rect.center().y);
                            let domain = domain_from_url(&tab.url);
                            if !tab.url.starts_with("samarium://") {
                                if let Some(tex) = self.favicons.get(&domain) {
                                    ui.painter().image(
                                        tex.id(),
                                        Rect::from_center_size(center, Vec2::new(18.0, 18.0)),
                                        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                                        Color32::WHITE,
                                    );
                                } else {
                                    let (ch, col) =
                                        site_badge(&tab.url, &tab.title, tab.is_private, p.accent);
                                    ui.painter().circle_filled(center, 9.0, col);
                                    ui.painter().text(
                                        center,
                                        egui::Align2::CENTER_CENTER,
                                        ch,
                                        FontId::proportional(10.0),
                                        Color32::WHITE,
                                    );
                                }
                            } else {
                                let (ch, col) =
                                    site_badge(&tab.url, &tab.title, tab.is_private, p.accent);
                                ui.painter().circle_filled(center, 9.0, col);
                                ui.painter().text(
                                    center,
                                    egui::Align2::CENTER_CENTER,
                                    ch,
                                    FontId::proportional(10.0),
                                    Color32::WHITE,
                                );
                            }
                            ui.painter().text(
                                Pos2::new(rect.min.x + 40.0, rect.center().y - 6.0),
                                egui::Align2::LEFT_CENTER,
                                truncate(&tab.title, 44),
                                FontId::proportional(12.5),
                                p.text,
                            );
                            ui.painter().text(
                                Pos2::new(rect.min.x + 40.0, rect.center().y + 9.0),
                                egui::Align2::LEFT_CENTER,
                                truncate(&domain, 40),
                                FontId::proportional(10.5),
                                p.text_muted,
                            );
                            let ws_name = self
                                .workspaces
                                .iter()
                                .find(|w| w.id == tab.workspace_id)
                                .map(|w| w.name.as_str())
                                .unwrap_or("Personal");
                            ui.painter().text(
                                Pos2::new(rect.max.x - 10.0, rect.center().y),
                                egui::Align2::RIGHT_CENTER,
                                ws_name,
                                FontId::proportional(10.5),
                                p.text_muted,
                            );
                            if resp.clicked() {
                                commit_tab_id = Some(*tid);
                            }
                        }
                    });
            });

        if let Some(tid) = commit_tab_id {
            self.show_mru_switcher = false;
            if let Some(idx) = self.tabs.iter().position(|t| t.id == tid) {
                self.select_tab(idx, ctx);
            }
        }
    }

    fn render_pip_controls_bar(&mut self, ctx: &egui::Context) {
        let Some(pip) = self.pip_state.clone() else {
            return;
        };
        let p = self.palette();
        let mut focus_source_tab = false;
        let mut pip_cmd: Option<&'static str> = None;

        let fmt_time = |secs: f32| -> String {
            let s = secs.max(0.0).round() as u64;
            format!("{:02}:{:02}", s / 60, s % 60)
        };

        egui::TopBottomPanel::bottom("pip_enhanced_controls_bar")
            .exact_height(32.0)
            .frame(
                Frame::new()
                    .fill(p.surface)
                    .stroke(Stroke::new(1.0_f32, p.accent))
                    .inner_margin(Margin::symmetric(12, 4)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.label(
                        RichText::new("● PiP")
                            .strong()
                            .size(11.5)
                            .color(p.accent),
                    );
                    ui.label(
                        RichText::new(truncate(&pip.title, 34))
                            .size(12.0)
                            .color(p.text),
                    );
                    if pill_chip(ui, "Return to Tab", p, false).clicked() {
                        focus_source_tab = true;
                    }
                    if pill_chip(ui, "-10s", p, false).clicked() {
                        pip_cmd = Some("seek_back");
                    }
                    if pill_chip(ui, if pip.paused { "Play" } else { "Pause" }, p, true).clicked() {
                        pip_cmd = Some("toggle_play");
                    }
                    if pill_chip(ui, "+10s", p, false).clicked() {
                        pip_cmd = Some("seek_fwd");
                    }
                    if pill_chip(ui, if pip.muted { "Unmute" } else { "Mute" }, p, pip.muted).clicked() {
                        pip_cmd = Some("toggle_mute");
                    }
                    if pill_chip(ui, &format!("{:.2}x", pip.rate), p, (pip.rate - 1.0).abs() > 0.05)
                        .clicked()
                    {
                        pip_cmd = Some("cycle_rate");
                    }
                    ui.label(
                        RichText::new(format!(
                            "{} / {}",
                            fmt_time(pip.current_time),
                            fmt_time(pip.duration)
                        ))
                        .font(FontId::monospace(11.0))
                        .color(p.text_muted),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if pill_chip(ui, "Exit PiP ×", p, false).clicked() {
                            pip_cmd = Some("exit");
                        }
                    });
                });
            });

        if focus_source_tab {
            if let Some(idx) = self.tabs.iter().position(|t| t.id == pip.tab_id) {
                self.select_tab(idx, ctx);
            }
        }
        if let Some(cmd) = pip_cmd {
            self.webview_host.pip_action(pip.tab_id, cmd);
            if cmd == "exit" {
                self.pip_state = None;
            }
        }
    }

    fn render_sessions_modal(&mut self, ctx: &egui::Context) {
        if !self.show_sessions_modal {
            return;
        }
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.show_sessions_modal = false;
            return;
        }
        let p = self.palette();
        let saved_list = self
            .storage
            .as_ref()
            .and_then(|s| s.list_named_sessions().ok())
            .unwrap_or_default();

        let mut save_name: Option<String> = None;
        let mut restore_req: Option<(String, bool)> = None;
        let mut delete_name: Option<String> = None;
        let mut close_modal = false;

        egui::Area::new(egui::Id::new("named_sessions_modal"))
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                Frame::new()
                    .fill(p.surface)
                    .stroke(Stroke::new(1.5_f32, p.accent))
                    .corner_radius(CornerRadius::same(14))
                    .inner_margin(Margin::same(16))
                    .show(ui, |ui| {
                        ui.set_width(520.0);
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("Named Saved Window Sessions")
                                    .strong()
                                    .size(15.0)
                                    .color(p.text),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if icon_button(ui, "×", 13.0, p, false, "Close (Esc)").clicked() {
                                    close_modal = true;
                                }
                            });
                        });
                        ui.label(
                            RichText::new("Save your current tabs, groups, workspaces & containers as a reusable session.")
                                .size(11.5)
                                .color(p.text_muted),
                        );
                        ui.add_space(10.0);
                        ui.horizontal(|ui| {
                            let resp = ui.add(
                                TextEdit::singleline(&mut self.new_session_name)
                                    .hint_text("Session name (e.g. Rust Sprint, Research)…")
                                    .desired_width(360.0),
                            );
                            if (resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)))
                                || pill_chip(ui, "Save Current", p, true).clicked()
                            {
                                let n = self.new_session_name.trim().to_string();
                                if !n.is_empty() {
                                    save_name = Some(n);
                                    self.new_session_name.clear();
                                }
                            }
                        });
                        ui.add_space(10.0);
                        ui.separator();
                        ui.add_space(8.0);
                        if saved_list.is_empty() {
                            ui.label(
                                RichText::new("No named sessions saved yet.")
                                    .size(12.0)
                                    .color(p.text_muted),
                            );
                        } else {
                            ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                                for s in &saved_list {
                                    Frame::new()
                                        .fill(p.sidebar_bg)
                                        .stroke(Stroke::new(1.0_f32, p.border))
                                        .corner_radius(CornerRadius::same(8))
                                        .inner_margin(Margin::symmetric(10, 7))
                                        .show(ui, |ui| {
                                            ui.horizontal(|ui| {
                                                ui.vertical(|ui| {
                                                    ui.label(RichText::new(&s.name).strong().size(13.0).color(p.text));
                                                    ui.label(
                                                        RichText::new(format!("{} tab(s)", s.tab_count))
                                                            .size(11.0)
                                                            .color(p.text_muted),
                                                    );
                                                });
                                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                                    if pill_chip(ui, "Delete", p, false).clicked() {
                                                        delete_name = Some(s.name.clone());
                                                    }
                                                    if pill_chip(ui, "Append", p, false).clicked() {
                                                        restore_req = Some((s.name.clone(), false));
                                                    }
                                                    if pill_chip(ui, "Restore", p, true).clicked() {
                                                        restore_req = Some((s.name.clone(), true));
                                                    }
                                                });
                                            });
                                        });
                                    ui.add_space(5.0);
                                }
                            });
                        }
                    });
            });

        if let Some(name) = save_name {
            let sess = self.build_current_session();
            let count = sess.tabs.len();
            if let Some(store) = &self.storage {
                if store.save_named_session(&name, &sess).is_ok() {
                    self.show_toast(format!("Saved session \"{name}\" ({count} tabs)"));
                }
            }
        }
        if let Some((name, replace)) = restore_req {
            let loaded = self
                .storage
                .as_ref()
                .and_then(|s| s.load_named_session(&name).ok().flatten());
            if let Some(sess) = loaded {
                self.apply_saved_session(sess, replace, ctx);
                self.show_sessions_modal = false;
                self.show_toast(format!(
                    "{} session \"{name}\"",
                    if replace { "Restored" } else { "Appended" }
                ));
            }
        }
        if let Some(name) = delete_name {
            if let Some(store) = &self.storage {
                let _ = store.delete_named_session(&name);
                self.show_toast(format!("Deleted session \"{name}\""));
            }
        }
        if close_modal {
            self.show_sessions_modal = false;
        }
    }

    fn handle_mouse_gestures(&mut self, ctx: &egui::Context) {
        let p = self.palette();
        // #23 Rocker Gestures (Hold Right + Click Left = Back; Hold Left + Click Right = Forward)
        let mut rocker_back = false;
        let mut rocker_fwd = false;
        let mut finish_action: Option<nav_tools::MouseGestureAction> = None;

        ctx.input(|i| {
            let r_down = i.pointer.secondary_down();
            let l_down = i.pointer.primary_down();
            if self.settings.rocker_gestures_enabled {
                if r_down && i.pointer.primary_clicked() {
                    rocker_back = true;
                    self.mouse_gesture.rocker_fired = true;
                } else if l_down && i.pointer.secondary_clicked() {
                    rocker_fwd = true;
                    self.mouse_gesture.rocker_fired = true;
                }
            }
            // #22 Native Mouse Gestures (Right-button drag inside viewport)
            if self.settings.mouse_gestures_enabled {
                if i.pointer.secondary_pressed() {
                    if let Some(pos) = i.pointer.interact_pos() {
                        if pos.y > 44.0 {
                            self.mouse_gesture.start(pos);
                        }
                    }
                } else if r_down && self.mouse_gesture.active {
                    if let Some(pos) = i.pointer.hover_pos() {
                        self.mouse_gesture.push(pos);
                    }
                } else if self.mouse_gesture.active && !r_down {
                    finish_action = self.mouse_gesture.finish();
                }
            }
        });

        // Paint live gesture trail & action badge while dragging
        if self.mouse_gesture.active && self.mouse_gesture.points.len() >= 2 {
            let pts = self.mouse_gesture.points.clone();
            let act_lbl = self
                .mouse_gesture
                .current_action()
                .map(|a| a.label())
                .unwrap_or("Gesture…");
            egui::Area::new(egui::Id::new("mouse_gesture_hud"))
                .fixed_pos(Pos2::ZERO)
                .order(egui::Order::Foreground)
                .interactable(false)
                .show(ctx, |ui| {
                    let painter = ui.ctx().layer_painter(egui::LayerId::new(
                        egui::Order::Foreground,
                        egui::Id::new("mouse_gesture_trail"),
                    ));
                    for seg in pts.windows(2) {
                        painter.line_segment([seg[0], seg[1]], Stroke::new(2.5_f32, p.accent));
                    }
                    if let Some(&last) = pts.last() {
                        let badge = Rect::from_center_size(
                            Pos2::new(last.x, (last.y - 26.0).max(56.0)),
                            Vec2::new(118.0, 24.0),
                        );
                        painter.rect_filled(badge, CornerRadius::same(7), p.surface);
                        painter.rect_stroke(
                            badge,
                            CornerRadius::same(7),
                            Stroke::new(1.0_f32, p.accent),
                            StrokeKind::Inside,
                        );
                        painter.text(
                            badge.center(),
                            egui::Align2::CENTER_CENTER,
                            act_lbl,
                            FontId::proportional(11.5),
                            p.text,
                        );
                    }
                });
        }

        if rocker_back {
            self.go_back(ctx);
            self.show_toast("Rocker Gesture: Back");
        } else if rocker_fwd {
            self.go_forward(ctx);
            self.show_toast("Rocker Gesture: Forward");
        } else if let Some(act) = finish_action {
            match act {
                nav_tools::MouseGestureAction::Back => self.go_back(ctx),
                nav_tools::MouseGestureAction::Forward => self.go_forward(ctx),
                nav_tools::MouseGestureAction::NewTab => {
                    self.open_new_tab("samarium://newtab".into(), false, ctx);
                }
                nav_tools::MouseGestureAction::CloseTab => self.close_tab(self.active_tab),
                nav_tools::MouseGestureAction::ScrollTop => {
                    let tab = &mut self.tabs[self.active_tab];
                    tab.scroll_offset_y = 0.0;
                    if tab.use_webview2 {
                        self.webview_host.scroll_to_y(tab.id, 0.0);
                    }
                }
                nav_tools::MouseGestureAction::Reload => self.reload_active(ctx),
                nav_tools::MouseGestureAction::ReopenClosedTab => self.reopen_closed_tab(ctx),
            }
            self.show_toast(format!("Mouse Gesture: {}", act.label()));
        }
    }

    fn render_top_utility_banners(&mut self, ctx: &egui::Context) {
        let p = self.palette();

        // #155 Poll clipboard periodically (every 1.2s) for new HTTP(S) URLs
        if self.settings.smart_clipboard_banner && self.last_clipboard_poll.elapsed().as_millis() >= 1200 {
            self.last_clipboard_poll = Instant::now();
            if let Some(clip) = get_clipboard_text() {
                let trimmed = clip.trim().to_string();
                if trimmed != self.last_seen_clipboard {
                    self.last_seen_clipboard = trimmed.clone();
                    if (trimmed.starts_with("http://") || trimmed.starts_with("https://"))
                        && trimmed.len() <= 512
                        && !trimmed.contains(char::is_whitespace)
                        && self.tabs.get(self.active_tab).map(|t| t.url.as_str()) != Some(trimmed.as_str())
                    {
                        self.clipboard_banner_url = Some(trimmed);
                    }
                }
            }
        }

        // #79 MCP Human-in-the-Loop Permission Approval Banner
        if let Some((act_name, _)) = &self.pending_mcp_approval {
            let act_label = act_name.clone();
            let mut approve = false;
            let mut deny = false;
            egui::TopBottomPanel::top("mcp_approval_banner")
                .exact_height(32.0)
                .frame(
                    Frame::new()
                        .fill(p.surface)
                        .stroke(Stroke::new(1.2_f32, p.accent))
                        .inner_margin(Margin::symmetric(14, 4)),
                )
                .show(ctx, |ui| {
                    ui.horizontal_centered(|ui| {
                        ui.label(
                            RichText::new(format!("MCP Agent requests permission to run `{act_label}`"))
                                .strong()
                                .size(12.0)
                                .color(p.text),
                        );
                        if pill_chip(ui, "Approve", p, true).clicked() {
                            approve = true;
                        }
                        if pill_chip(ui, "Deny", p, false).clicked() {
                            deny = true;
                        }
                    });
                });
            if approve {
                if let Some((_, cmd)) = self.pending_mcp_approval.take() {
                    self.execute_remote_command(cmd, ctx);
                    self.update_mcp_snapshot();
                }
            } else if deny {
                if let Some((_, cmd)) = self.pending_mcp_approval.take() {
                    match cmd {
                        RemoteCommand::ClickTarget { reply, .. }
                        | RemoteCommand::TypeTarget { reply, .. }
                        | RemoteCommand::FillForm { reply, .. }
                        | RemoteCommand::EvalJs { reply, .. } => {
                            let _ = reply.send(McpToolReply::Error("Denied by user in Samarium approval banner".into()));
                        }
                        _ => {}
                    }
                }
            }
        }

        // #80 Live Agent Action Indicator (auto-clears after 4 seconds)
        if let Some((act_name, ts)) = self.agent_last_action.clone() {
            if ts.elapsed().as_secs() < 4 {
                egui::TopBottomPanel::top("live_mcp_agent_banner")
                    .exact_height(24.0)
                    .frame(
                        Frame::new()
                            .fill(Color32::from_rgb(6, 78, 59))
                            .inner_margin(Margin::symmetric(14, 2)),
                    )
                    .show(ctx, |ui| {
                        ui.horizontal_centered(|ui| {
                            ui.label(
                                RichText::new(format!("● AI Agent Active — {act_name}"))
                                    .strong()
                                    .size(11.0)
                                    .color(Color32::from_rgb(167, 243, 208)),
                            );
                        });
                    });
            } else {
                self.agent_last_action = None;
            }
        }

        // #210 Live Camera / Mic / Screen-Share Active Indicator + 1-Click Kill Switch
        if let Some((media_tid, kind)) = self.media_device_active.clone() {
            let mut kill_now = false;
            egui::TopBottomPanel::top("live_media_device_banner")
                .exact_height(30.0)
                .frame(
                    Frame::new()
                        .fill(Color32::from_rgb(127, 29, 29))
                        .stroke(Stroke::new(1.0_f32, Color32::from_rgb(239, 68, 68)))
                        .inner_margin(Margin::symmetric(14, 3)),
                )
                .show(ctx, |ui| {
                    ui.horizontal_centered(|ui| {
                        ui.label(
                            RichText::new(format!("● LIVE CAMERA / MIC / SCREEN ACTIVE ({kind})"))
                                .strong()
                                .size(11.5)
                                .color(Color32::WHITE),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if pill_chip(ui, "Kill Camera & Mic Now", p, true).clicked() {
                                kill_now = true;
                            }
                        });
                    });
                });
            if kill_now {
                self.webview_host.kill_media_devices(media_tid);
                self.media_device_active = None;
                self.show_toast("Killed all active camera/microphone/screen streams");
            }
        }

        // #35 Crash Recovery & "Reopen Last Session" Prompt
        if self.show_crash_recovery {
            let mut reopen_now = false;
            let mut dismiss = false;
            egui::TopBottomPanel::top("crash_recovery_banner")
                .exact_height(38.0)
                .frame(
                    Frame::new()
                        .fill(p.surface)
                        .stroke(Stroke::new(1.0_f32, p.border))
                        .inner_margin(Margin::symmetric(14, 6)),
                )
                .show(ctx, |ui| {
                    ui.horizontal_centered(|ui| {
                        ui.label(
                            RichText::new("●")
                                .size(10.0)
                                .color(p.accent),
                        );
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new("Samarium didn't shut down cleanly last time.")
                                .size(12.0)
                                .color(p.text),
                        );
                        ui.add_space(10.0);
                        if pill_chip(ui, "Reopen Last Session", p, true).clicked() {
                            reopen_now = true;
                        }
                        ui.add_space(4.0);
                        if pill_chip(ui, "Dismiss", p, false).clicked() {
                            dismiss = true;
                        }
                    });
                });
            if reopen_now {
                self.restore_session_or_newtab(ctx);
                self.show_crash_recovery = false;
                self.invalidate_webview_clip(400);
                self.show_toast("Restored previous session");
            } else if dismiss {
                self.show_crash_recovery = false;
                self.invalidate_webview_clip(400);
            }
        }

        // #155 Smart Clipboard URL Banner
        if let Some(clip_url) = self.clipboard_banner_url.clone() {
            let mut open_here = false;
            let mut open_bg = false;
            let mut open_split = false;
            let mut dismiss = false;
            egui::TopBottomPanel::top("smart_clipboard_banner")
                .exact_height(30.0)
                .frame(
                    Frame::new()
                        .fill(p.sidebar_bg)
                        .stroke(Stroke::new(1.0_f32, p.border))
                        .inner_margin(Margin::symmetric(14, 3)),
                )
                .show(ctx, |ui| {
                    ui.horizontal_centered(|ui| {
                        ui.label(
                            RichText::new(format!("Clipboard URL: {}", truncate(&clip_url, 68)))
                                .size(11.5)
                                .color(p.text),
                        );
                        if pill_chip(ui, "Open", p, true).clicked() {
                            open_here = true;
                        }
                        if pill_chip(ui, "New Tab", p, false).clicked() {
                            open_bg = true;
                        }
                        if pill_chip(ui, "Split", p, false).clicked() {
                            open_split = true;
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if icon_button(ui, "×", 12.0, p, false, "Dismiss").clicked() {
                                dismiss = true;
                            }
                        });
                    });
                });
            if open_here {
                self.clipboard_banner_url = None;
                self.navigate_active(&clip_url, ctx);
            } else if open_bg {
                self.clipboard_banner_url = None;
                self.open_new_tab(clip_url, false, ctx);
            } else if open_split {
                self.clipboard_banner_url = None;
                self.open_link_in_split(clip_url, false, ctx);
            } else if dismiss {
                self.clipboard_banner_url = None;
            }
        }

        // #145 Clickable Breadcrumb URL Segments Bar
        if self.show_breadcrumbs_bar {
            let cur_url = self.tabs[self.active_tab].url.clone();
            let crumbs = nav_tools::split_url_breadcrumbs(&cur_url);
            if !crumbs.is_empty() {
                let mut jump_to: Option<String> = None;
                let mut close_bar = false;
                egui::TopBottomPanel::top("url_breadcrumbs_bar")
                    .exact_height(28.0)
                    .frame(
                        Frame::new()
                            .fill(p.sidebar_bg)
                            .stroke(Stroke::new(1.0_f32, p.border))
                            .inner_margin(Margin::symmetric(14, 3)),
                    )
                    .show(ctx, |ui| {
                        ui.horizontal_centered(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            for (i, (lbl, target)) in crumbs.iter().enumerate() {
                                if i > 0 {
                                    ui.label(RichText::new("›").size(12.0).color(p.text_muted));
                                }
                                if pill_chip(ui, &truncate(lbl, 24), p, i + 1 == crumbs.len()).clicked() {
                                    jump_to = Some(target.clone());
                                }
                            }
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if icon_button(ui, "×", 11.5, p, false, "Hide Breadcrumbs").clicked() {
                                    close_bar = true;
                                }
                            });
                        });
                    });
                if let Some(u) = jump_to {
                    self.navigate_active(&u, ctx);
                }
                if close_bar {
                    self.show_breadcrumbs_bar = false;
                }
            }
        }
    }

    fn render_qr_modal(&mut self, ctx: &egui::Context) {
        if !self.show_qr_modal {
            return;
        }
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.show_qr_modal = false;
            return;
        }
        let p = self.palette();
        let url = self.tabs[self.active_tab].url.clone();
        let qr = nav_tools::encode_qr_code(&url);
        let mut close = false;
        let mut copy_clean = false;

        egui::Area::new(egui::Id::new("qr_code_modal"))
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                Frame::new()
                    .fill(p.surface)
                    .stroke(Stroke::new(1.5_f32, p.accent))
                    .corner_radius(CornerRadius::same(14))
                    .inner_margin(Margin::same(18))
                    .show(ui, |ui| {
                        ui.set_width(276.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("QR Code for Active URL").strong().size(14.0).color(p.text));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if icon_button(ui, "×", 13.0, p, false, "Close").clicked() {
                                    close = true;
                                }
                            });
                        });
                        ui.add_space(10.0);
                        let quiet = 4usize;
                        let total_mods = qr.size + quiet * 2;
                        let canvas_px = 236.0_f32;
                        let cell = canvas_px / (total_mods as f32);
                        let (qr_rect, _) = ui.allocate_exact_size(Vec2::splat(canvas_px), Sense::hover());
                        ui.painter().rect_filled(qr_rect, CornerRadius::same(8), Color32::WHITE);
                        for y in 0..qr.size {
                            for x in 0..qr.size {
                                if qr.get(x, y) {
                                    let r = Rect::from_min_size(
                                        Pos2::new(
                                            qr_rect.min.x + ((x + quiet) as f32) * cell,
                                            qr_rect.min.y + ((y + quiet) as f32) * cell,
                                        ),
                                        Vec2::splat(cell.ceil()),
                                    );
                                    ui.painter().rect_filled(r, CornerRadius::ZERO, Color32::BLACK);
                                }
                            }
                        }
                        ui.add_space(8.0);
                        ui.label(
                            RichText::new(truncate(&url, 42))
                                .size(11.0)
                                .color(p.text_muted),
                        );
                        ui.add_space(8.0);
                        if pill_chip(ui, "Copy Clean URL", p, true).clicked() {
                            copy_clean = true;
                        }
                    });
            });

        if copy_clean {
            self.copy_clean_active_url();
        }
        if close {
            self.show_qr_modal = false;
        }
    }

    fn render_page_context_menu(&mut self, ctx: &egui::Context) {
        let Some(menu) = self.page_context_menu.clone() else {
            return;
        };
        let p = self.palette();
        let screen = ctx.screen_rect();
        let menu_w = 216.0_f32;
        let clamped_pos = Pos2::new(
            menu.pos.x.clamp(8.0, (screen.max.x - menu_w - 12.0).max(8.0)),
            menu.pos.y.clamp(48.0, (screen.max.y - 340.0).max(48.0)),
        );
        let mut close_menu = false;
        let mut action: Option<&'static str> = None;

        let area_resp = egui::Area::new(egui::Id::new("page_context_menu_area"))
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
                        let mut items: Vec<(String, &'static str)> = vec![
                            ("Back".into(), "back"),
                            ("Forward".into(), "forward"),
                            ("Reload".into(), "reload"),
                        ];
                        if menu.href.is_some() {
                            items.push(("Open Link in Background Tab".into(), "link_bg"));
                            items.push(("Open Link in Split-Screen".into(), "link_split"));
                            items.push(("Copy Clean Link".into(), "link_copy"));
                        }
                        if !menu.selection.is_empty() {
                            items.push(("Copy Selection".into(), "sel_copy"));
                            items.push(("Search Selection".into(), "sel_search"));
                            items.push(("Ask AI about Selection".into(), "sel_ai"));
                        }
                        if menu.img_src.is_some() {
                            items.push(("Open Image in New Tab".into(), "img_open"));
                        }
                        items.push(("Copy Clean Page URL".into(), "copy_url"));
                        items.push(("QR Code for Page".into(), "qr"));
                        items.push(("Export Page as PDF".into(), "pdf"));
                        items.push(("Full-Page Screenshot".into(), "shot"));
                        items.push(("Inspect / DevTools (F12)".into(), "inspect"));

                        for (label, id) in items {
                            let (rect, resp) =
                                ui.allocate_exact_size(Vec2::new(menu_w - 4.0, 24.0), Sense::click());
                            if resp.hovered() {
                                ui.painter().rect_filled(rect, CornerRadius::same(6), p.surface_hover);
                                ctx.set_cursor_icon(CursorIcon::PointingHand);
                            }
                            ui.painter().text(
                                Pos2::new(rect.min.x + 10.0, rect.center().y),
                                egui::Align2::LEFT_CENTER,
                                label,
                                FontId::proportional(12.0),
                                p.text,
                            );
                            if resp.clicked() {
                                action = Some(id);
                                close_menu = true;
                            }
                        }
                    });
            });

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
            let is_priv = self
                .tabs
                .iter()
                .find(|t| t.id == menu.tab_id)
                .map(|t| t.is_private)
                .unwrap_or(false);
            match act {
                "back" => self.go_back(ctx),
                "forward" => self.go_forward(ctx),
                "reload" => self.reload_active(ctx),
                "link_bg" => {
                    if let Some(u) = menu.href {
                        self.open_background_tab(u, is_priv, ctx);
                    }
                }
                "link_split" => {
                    if let Some(u) = menu.href {
                        self.open_link_in_split(u, is_priv, ctx);
                    }
                }
                "link_copy" => {
                    if let Some(u) = menu.href {
                        let clean = strip_tracking_params(&u);
                        set_clipboard_text(&clean);
                        self.last_seen_clipboard = clean;
                        self.show_toast("Copied clean link");
                    }
                }
                "sel_copy" => {
                    set_clipboard_text(&menu.selection);
                    self.show_toast("Copied selected text");
                }
                "sel_search" => {
                    let target = resolve_input(&menu.selection, self.search_engine());
                    self.open_new_tab(target, is_priv, ctx);
                }
                "sel_ai" => {
                    self.right_panel.open = true;
                    self.right_panel.active_tab = RightPanelTab::Gemini;
                    self.right_panel.ai_prompt = format!("Explain this selection:\n\n{}", menu.selection);
                    self.show_toast("Sent selection to AI Sidebar");
                }
                "img_open" => {
                    if let Some(u) = menu.img_src {
                        self.open_background_tab(u, is_priv, ctx);
                    }
                }
                "copy_url" => self.copy_clean_active_url(),
                "qr" => self.show_qr_modal = true,
                "pdf" => self.export_active_to_pdf(),
                "shot" => self.take_full_page_screenshot(ctx),
                "inspect" => self.devtools.open = true,
                _ => {}
            }
        }

        if close_menu {
            self.page_context_menu = None;
        }
    }

    fn render_omnibox_context_menu(&mut self, ctx: &egui::Context) {
        let Some(pos) = self.omnibox_context_menu else {
            return;
        };
        let p = self.palette();
        let menu_w = 196.0_f32;
        let screen = ctx.screen_rect();
        let clamped_pos = Pos2::new(
            pos.x.clamp(8.0, (screen.max.x - menu_w - 12.0).max(8.0)),
            pos.y.clamp(44.0, (screen.max.y - 210.0).max(44.0)),
        );
        let clip_text = get_clipboard_text().unwrap_or_default();
        let clip_trimmed = clip_text.trim().to_string();
        let clip_is_url = clip_trimmed.starts_with("http://") || clip_trimmed.starts_with("https://");
        let mut close_menu = false;
        let mut action: Option<&'static str> = None;

        let area_resp = egui::Area::new(egui::Id::new("omnibox_context_menu_area"))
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
                        let paste_go_lbl = if clip_is_url {
                            "Paste & Go (Ctrl+Shift+V)"
                        } else {
                            "Paste & Search (Ctrl+Shift+V)"
                        };
                        let items = [
                            ("Copy Clean URL (Ctrl+Shift+C)", "copy_clean"),
                            ("Paste", "paste"),
                            (paste_go_lbl, "paste_go"),
                            ("Toggle URL Breadcrumbs", "breadcrumbs"),
                            ("QR Code for URL", "qr"),
                            ("Manage Search Engines", "search_mgr"),
                        ];
                        for (label, id) in items {
                            let (rect, resp) =
                                ui.allocate_exact_size(Vec2::new(menu_w - 4.0, 25.0), Sense::click());
                            if resp.hovered() {
                                ui.painter().rect_filled(rect, CornerRadius::same(6), p.surface_hover);
                                ctx.set_cursor_icon(CursorIcon::PointingHand);
                            }
                            ui.painter().text(
                                Pos2::new(rect.min.x + 10.0, rect.center().y),
                                egui::Align2::LEFT_CENTER,
                                label,
                                FontId::proportional(12.0),
                                p.text,
                            );
                            if resp.clicked() {
                                action = Some(id);
                                close_menu = true;
                            }
                        }
                    });
            });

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
                "copy_clean" => self.copy_clean_active_url(),
                "paste" => {
                    if !clip_trimmed.is_empty() {
                        self.address_input = clip_trimmed;
                        self.focus_address_bar = true;
                    }
                }
                "paste_go" => {
                    if !clip_trimmed.is_empty() {
                        self.navigate_active(&clip_trimmed, ctx);
                    }
                }
                "breadcrumbs" => self.show_breadcrumbs_bar = !self.show_breadcrumbs_bar,
                "qr" => self.show_qr_modal = true,
                "search_mgr" => self.open_new_tab("samarium://settings/search".into(), false, ctx),
                _ => {}
            }
        }
        if close_menu {
            self.omnibox_context_menu = None;
        }
    }

    fn render_dns_modal(&mut self, ctx: &egui::Context) {
        let Some(res) = self.dns_modal_result.clone() else {
            return;
        };
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.dns_modal_result = None;
            return;
        }
        let p = self.palette();
        let mut close = false;
        egui::Area::new(egui::Id::new("dns_lookup_modal"))
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                Frame::new()
                    .fill(p.surface)
                    .stroke(Stroke::new(1.5_f32, p.accent))
                    .corner_radius(CornerRadius::same(14))
                    .inner_margin(Margin::same(16))
                    .show(ui, |ui| {
                        ui.set_width(440.0);
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!("DNS / IP Lookup: {}", res.query))
                                    .strong()
                                    .size(14.5)
                                    .color(p.text),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if icon_button(ui, "×", 13.0, p, false, "Close").clicked() {
                                    close = true;
                                }
                            });
                        });
                        ui.label(
                            RichText::new(format!(
                                "Resolver: {}  •  {} ms",
                                res.doh_provider, res.elapsed_ms
                            ))
                            .size(11.5)
                            .color(p.text_muted),
                        );
                        ui.add_space(8.0);
                        if let Some(err) = &res.error {
                            ui.label(RichText::new(err).color(p.danger));
                        }
                        ui.label(
                            RichText::new(format!(
                                "IPv4: {}",
                                if res.ipv4_addrs.is_empty() {
                                    "None".to_string()
                                } else {
                                    res.ipv4_addrs.join(", ")
                                }
                            ))
                            .font(FontId::monospace(12.0))
                            .color(p.text),
                        );
                        if !res.ipv6_addrs.is_empty() {
                            ui.label(
                                RichText::new(format!("IPv6: {}", res.ipv6_addrs.join(", ")))
                                    .font(FontId::monospace(11.5))
                                    .color(p.text_muted),
                            );
                        }
                        if let Some(doh_ip) = &res.doh_ipv4 {
                            ui.label(
                                RichText::new(format!("DoH A Record: {doh_ip}"))
                                    .font(FontId::monospace(12.0))
                                    .color(p.success),
                            );
                        }
                    });
            });
        if close {
            self.dns_modal_result = None;
        }
    }

    fn render_redirect_popover(&mut self, ctx: &egui::Context) {
        if !self.show_redirect_popover {
            return;
        }
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.show_redirect_popover = false;
            return;
        }
        let p = self.palette();
        let chain = self.tabs[self.active_tab].redirect_chain.clone();
        let mut close = false;
        egui::Area::new(egui::Id::new("redirect_chain_popover"))
            .anchor(egui::Align2::CENTER_TOP, Vec2::new(0.0, 56.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                Frame::new()
                    .fill(p.surface)
                    .stroke(Stroke::new(1.2_f32, p.accent))
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(Margin::same(14))
                    .show(ui, |ui| {
                        ui.set_width(480.0);
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!("Redirect Chain ({} hops)", chain.len()))
                                    .strong()
                                    .size(13.5)
                                    .color(p.text),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if icon_button(ui, "×", 13.0, p, false, "Close").clicked() {
                                    close = true;
                                }
                            });
                        });
                        ui.add_space(6.0);
                        for (i, (status, url)) in chain.iter().enumerate() {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(format!("#{} [{}]", i + 1, status))
                                        .font(FontId::monospace(11.0))
                                        .color(p.accent),
                                );
                                ui.label(
                                    RichText::new(truncate(url, 64))
                                        .size(11.5)
                                        .color(p.text_muted),
                                );
                            });
                        }
                    });
            });
        if close {
            self.show_redirect_popover = false;
        }
    }

    fn render_quick_search_bar(&mut self, ctx: &egui::Context) {
        if !self.show_quick_search_bar {
            return;
        }
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.show_quick_search_bar = false;
            return;
        }
        let p = self.palette();
        let mut submit_q: Option<String> = None;
        let mut close = false;

        egui::Area::new(egui::Id::new("global_quick_search_modal"))
            .anchor(egui::Align2::CENTER_TOP, Vec2::new(0.0, 110.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                Frame::new()
                    .fill(p.surface)
                    .stroke(Stroke::new(1.6_f32, p.accent))
                    .corner_radius(CornerRadius::same(14))
                    .inner_margin(Margin::symmetric(16, 12))
                    .show(ui, |ui| {
                        ui.set_width(560.0);
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("Quick Search (Win+Alt+Space)")
                                    .strong()
                                    .size(12.0)
                                    .color(p.accent),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if icon_button(ui, "×", 12.5, p, false, "Close (Esc)").clicked() {
                                    close = true;
                                }
                            });
                        });
                        ui.add_space(6.0);
                        let resp = ui.add_sized(
                            Vec2::new(528.0, 32.0),
                            TextEdit::singleline(&mut self.quick_search_query)
                                .frame(false)
                                .font(FontId::proportional(16.0))
                                .hint_text("Search web, type URL, `yt ...`, `gh ...`, `ip`, or `cmp ...`"),
                        );
                        resp.request_focus();
                        if ui.input(|i| i.key_pressed(Key::Enter)) {
                            let q = std::mem::take(&mut self.quick_search_query);
                            if !q.trim().is_empty() {
                                submit_q = Some(q);
                            }
                        }
                    });
            });

        if let Some(q) = submit_q {
            self.show_quick_search_bar = false;
            self.open_new_tab("samarium://newtab".into(), false, ctx);
            self.navigate_active(&q, ctx);
        }
        if close {
            self.show_quick_search_bar = false;
        }
    }

    fn apply_active_tab_boosts(&self) {
        let Some(tab) = self.tabs.get(self.active_tab) else {
            return;
        };
        if !tab.use_webview2 || tab.url.starts_with("samarium://") {
            return;
        }
        let host = domain_from_url(&tab.url).to_ascii_lowercase();
        let mut combined_css = String::new();
        for b in &self.settings.site_boosts {
            if !b.enabled {
                continue;
            }
            let d = b.domain.trim().to_ascii_lowercase();
            if d == "*" || host == d || host.ends_with(&format!(".{d}")) {
                combined_css.push_str(&b.custom_css);
                combined_css.push('\n');
            }
        }
        self.webview_host.apply_site_boost_css(tab.id, &combined_css);
        self.webview_host
            .set_auto_dark_mode(tab.id, self.settings.auto_dark_mode);
    }

    fn trigger_instant_panic(&mut self, ctx: &egui::Context) {
        // #219 Instant Panic Button: mute all tabs, purge private/disposable tabs, open safe newtab, minimize
        let mut to_close = Vec::new();
        for t in &mut self.tabs {
            t.muted = true;
            self.webview_host.set_muted(t.id, true);
            if t.is_private || t.disposable {
                to_close.push(t.id);
            }
        }
        self.close_tabs_by_ids(&to_close);
        self.open_new_tab("samarium://newtab".into(), false, ctx);
        ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
        self.show_toast("Panic triggered: muted all tabs & cleared private/disposable tabs");
    }

    fn launch_tls_cert_inspector(&mut self, ctx: &egui::Context) {
        let host = domain_from_url(&self.tabs[self.active_tab].url);
        if host.is_empty() || self.tabs[self.active_tab].url.starts_with("samarium://") {
            self.show_toast("Open an HTTPS website to inspect its TLS certificate");
            return;
        }
        let tx = self.tx.clone();
        let egui_ctx = ctx.clone();
        self.show_toast(format!("Inspecting TLS certificate for {host}…"));
        std::thread::spawn(move || {
            let info = HttpClient::inspect_tls_certificate(&host);
            let _ = tx.send(WorkerEvent::TlsCertDone(info));
            egui_ctx.request_repaint();
        });
    }

    fn render_tls_cert_modal(&mut self, ctx: &egui::Context) {
        let Some(cert) = self.tls_cert_modal.clone() else {
            return;
        };
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.tls_cert_modal = None;
            return;
        }
        let p = self.palette();
        let mut close = false;
        egui::Area::new(egui::Id::new("tls_cert_inspector_modal"))
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                Frame::new()
                    .fill(p.surface)
                    .stroke(Stroke::new(1.5_f32, p.accent))
                    .corner_radius(CornerRadius::same(14))
                    .inner_margin(Margin::same(16))
                    .show(ui, |ui| {
                        ui.set_width(500.0);
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!("TLS Certificate: {}", cert.host))
                                    .strong()
                                    .size(14.5)
                                    .color(p.text),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if icon_button(ui, "×", 13.0, p, false, "Close").clicked() {
                                    close = true;
                                }
                            });
                        });
                        ui.add_space(8.0);
                        if let Some(err) = &cert.error {
                            ui.label(RichText::new(err).color(p.danger));
                        } else {
                            for (k, v) in [
                                ("Protocol", cert.protocol.as_str()),
                                ("Subject", cert.subject.as_str()),
                                ("Issuer", cert.issuer.as_str()),
                                ("Valid From", cert.valid_from.as_str()),
                                ("Valid Until", cert.valid_to.as_str()),
                                ("SHA-1 Thumbprint", cert.thumbprint.as_str()),
                            ] {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(RichText::new(format!("{k}:")).strong().size(12.0).color(p.accent));
                                    ui.label(RichText::new(v).font(FontId::monospace(11.5)).color(p.text));
                                });
                            }
                        }
                    });
            });
        if close {
            self.tls_cert_modal = None;
        }
    }

    fn archive_active_page(&mut self, as_mhtml: bool) {
        let tab = &self.tabs[self.active_tab];
        let safe: String = tab
            .title
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .take(36)
            .collect();
        let ext = if as_mhtml { "mhtml" } else { "md" };
        let fname = format!(
            "{}_{}.{ext}",
            if safe.is_empty() { "samarium_archive" } else { &safe },
            SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
        );
        let out = PathBuf::from(&self.settings.download_dir).join(&fname);
        let md = tab.extracted_markdown();
        let res = if as_mhtml {
            media_ai_tools::export_mhtml_archive(&tab.title, &tab.url, &md, &out)
        } else {
            media_ai_tools::export_markdown_bundle(&tab.title, &tab.url, &md, &out)
        };
        match res {
            Ok(bytes) => {
                if let Some(store) = &self.storage {
                    let _ = store.record_download(
                        &tab.url,
                        &fname,
                        &out.to_string_lossy(),
                        bytes as i64,
                        "Archived",
                    );
                }
                self.show_toast(format!("Archived offline bundle: {fname} ({} KB)", (bytes / 1024).max(1)));
            }
            Err(e) => self.show_toast(format!("Archive failed: {e}")),
        }
    }

    fn refresh_rss_feeds(&self, ctx: &egui::Context) {
        let urls = self.settings.rss_feeds.clone();
        let http = self.http.clone();
        let tx = self.tx.clone();
        let egui_ctx = ctx.clone();
        std::thread::spawn(move || {
            let mut all = Vec::new();
            for u in urls {
                if let Ok(doc) = http.fetch_text(&u) {
                    all.extend(media_ai_tools::parse_rss_or_atom(&doc.body));
                }
            }
            let _ = tx.send(WorkerEvent::FeedsLoaded(all));
            egui_ctx.request_repaint();
        });
    }

    fn render_media_hub(&mut self, ctx: &egui::Context) {
        if !self.show_media_hub {
            return;
        }
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.show_media_hub = false;
            return;
        }
        let p = self.palette();
        let mut close = false;
        let mut jump_tab: Option<usize> = None;
        let mut toggle_mute_tab: Option<usize> = None;
        let mut toggle_pip_tab: Option<usize> = None;
        let mut play_queue_idx: Option<usize> = None;
        let mut remove_queue_idx: Option<usize> = None;
        let mut add_current = false;

        egui::Area::new(egui::Id::new("global_media_hub_modal"))
            .anchor(egui::Align2::CENTER_TOP, Vec2::new(0.0, 72.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                Frame::new()
                    .fill(p.surface)
                    .stroke(Stroke::new(1.5_f32, p.accent))
                    .corner_radius(CornerRadius::same(14))
                    .inner_margin(Margin::same(16))
                    .show(ui, |ui| {
                        ui.set_width(500.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Global Media Control Hub & Queue").strong().size(14.5).color(p.text));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if icon_button(ui, "×", 13.0, p, false, "Close").clicked() {
                                    close = true;
                                }
                                if pill_chip(ui, "+ Queue Active Tab", p, true).clicked() {
                                    add_current = true;
                                }
                            });
                        });
                        ui.add_space(8.0);
                        ui.label(RichText::new("ACTIVE AUDIO / VIDEO TABS").size(10.5).strong().color(p.accent));
                        let mut any_media = false;
                        for (i, t) in self.tabs.iter().enumerate() {
                            if t.audio_playing || t.muted || t.url.contains("youtube.com") || t.url.contains("spotify.com") {
                                any_media = true;
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(truncate(&t.title, 34)).size(12.0).color(p.text));
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if pill_chip(ui, "Jump", p, false).clicked() {
                                            jump_tab = Some(i);
                                        }
                                        if pill_chip(ui, "PiP", p, false).clicked() {
                                            toggle_pip_tab = Some(i);
                                        }
                                        if pill_chip(ui, if t.muted { "Unmute" } else { "Mute" }, p, t.muted).clicked() {
                                            toggle_mute_tab = Some(i);
                                        }
                                    });
                                });
                            }
                        }
                        if !any_media {
                            ui.label(RichText::new("No active audio/video tabs detected.").size(11.5).color(p.text_muted));
                        }
                        ui.add_space(10.0);
                        ui.separator();
                        ui.add_space(6.0);
                        ui.label(RichText::new(format!("MEDIA QUEUE / PLAYLIST ({})", self.settings.media_queue.len())).size(10.5).strong().color(p.accent));
                        if self.settings.media_queue.is_empty() {
                            ui.label(RichText::new("Queue is empty — click '+ Queue Active Tab' to build a playlist.").size(11.5).color(p.text_muted));
                        } else {
                            for (i, item) in self.settings.media_queue.iter().enumerate() {
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(format!("{}. {}", i + 1, truncate(&item.title, 38))).size(12.0).color(p.text));
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if pill_chip(ui, "×", p, false).clicked() {
                                            remove_queue_idx = Some(i);
                                        }
                                        if pill_chip(ui, "Play", p, true).clicked() {
                                            play_queue_idx = Some(i);
                                        }
                                    });
                                });
                            }
                        }
                    });
            });

        if add_current {
            let tab = &self.tabs[self.active_tab];
            self.settings.media_queue.push(MediaQueueItem {
                title: tab.title.clone(),
                url: tab.url.clone(),
            });
            self.persist_settings(ctx);
        }
        if let Some(i) = jump_tab {
            self.select_tab(i, ctx);
            self.show_media_hub = false;
        }
        if let Some(i) = toggle_mute_tab {
            let m = !self.tabs[i].muted;
            self.tabs[i].muted = m;
            self.webview_host.set_muted(self.tabs[i].id, m);
        }
        if let Some(i) = toggle_pip_tab {
            self.webview_host.toggle_pip(self.tabs[i].id);
        }
        if let Some(i) = play_queue_idx {
            let item = self.settings.media_queue.remove(i);
            self.persist_settings(ctx);
            self.open_new_tab(item.url, false, ctx);
            self.show_media_hub = false;
        }
        if let Some(i) = remove_queue_idx {
            self.settings.media_queue.remove(i);
            self.persist_settings(ctx);
        }
        if close {
            self.show_media_hub = false;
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
                ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    ui.add_space(76.0);
                    ui.vertical_centered(|ui| {
                        // Brand header: real embedded Samarium logo + crisp wordmark (zero missing-glyph boxes)
                        let logo_sz = 40.0_f32;
                        let title_w = 248.0_f32;
                        ui.allocate_ui_with_layout(
                            Vec2::new(title_w, logo_sz + 4.0),
                            Layout::left_to_right(Align::Center),
                            |ui| {
                                ui.add_space(12.0);
                                if let Some(tex) = &self.app_logo_tex {
                                    let (lrect, _) = ui.allocate_exact_size(Vec2::splat(logo_sz), Sense::hover());
                                    ui.painter().image(
                                        tex.id(),
                                        lrect,
                                        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                                        Color32::WHITE,
                                    );
                                } else {
                                    let (lrect, _) = ui.allocate_exact_size(Vec2::splat(logo_sz), Sense::hover());
                                    ui.painter().rect_filled(lrect, CornerRadius::same(10), p.accent);
                                    ui.painter().text(
                                        lrect.center(),
                                        egui::Align2::CENTER_CENTER,
                                        "Sm",
                                        FontId::proportional(17.0),
                                        p.shell_bg,
                                    );
                                }
                                ui.add_space(12.0);
                                ui.label(RichText::new("SAMARIUM").size(34.0).strong().color(p.text));
                            },
                        );
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(format!(
                                "Pure Rust Engine  •  Boa JS  •  {} Shield Rules  •  {} Blocked",
                                self.adblocker.rule_count(),
                                self.total_blocked
                            ))
                            .size(12.5)
                            .color(p.text_muted),
                        );
                        ui.add_space(22.0);

                        let search_w = (ui.available_width() * 0.44).clamp(300.0, 500.0);
                        let engine_name = self.search_engine().name();
                        let search_id = ui.id().with("newtab_search");
                        let focused = ctx.memory(|m| m.has_focus(search_id));

                        Frame::new()
                            .fill(p.surface)
                            .stroke(Stroke::new(
                                if focused { 1.5_f32 } else { 1.0_f32 },
                                if focused { p.accent } else { p.border },
                            ))
                            .corner_radius(CornerRadius::same(12))
                            .inner_margin(Margin::symmetric(14, 7))
                            .show(ui, |ui| {
                                ui.allocate_ui_with_layout(
                                    Vec2::new(search_w, 26.0),
                                    Layout::left_to_right(Align::Center),
                                    |ui| {
                                        let (srect, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                                        paint_search_icon(ui.painter(), srect.center(), p.text_muted);
                                        ui.add_space(6.0);
                                        let resp = ui.add_sized(
                                            Vec2::new((search_w - 110.0).max(160.0), 24.0),
                                            TextEdit::singleline(&mut self.newtab_query)
                                                .id(search_id)
                                                .frame(false)
                                                .font(FontId::proportional(14.0))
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
                                    },
                                );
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

                        if self.settings.new_tab_mode == NewTabMode::Dashboard
                            || self.settings.newtab_show_clock
                            || self.settings.newtab_show_bookmarks
                            || self.settings.newtab_show_history
                        {
                            ui.add_space(24.0);
                            // #68 Custom New Tab Dashboard Widgets
                            let secs = SystemTime::now()
                                .duration_since(UNIX_EPOCH)
                                .map(|d| d.as_secs())
                                .unwrap_or(0);
                            let hh = (secs / 3600) % 24;
                            let mm = (secs / 60) % 60;
                            ui.horizontal(|ui| {
                                ui.add_space(((ui.available_width() - 620.0) * 0.5).max(8.0));
                                ui.spacing_mut().item_spacing.x = 12.0;
                                if self.settings.newtab_show_clock {
                                    Frame::new()
                                        .fill(p.surface)
                                        .stroke(Stroke::new(1.0_f32, p.border))
                                        .corner_radius(CornerRadius::same(10))
                                        .inner_margin(Margin::same(12))
                                        .show(ui, |ui| {
                                            ui.vertical(|ui| {
                                                ui.set_min_width(120.0);
                                                ui.label(RichText::new("UTC CLOCK").size(10.0).strong().color(p.accent));
                                                ui.label(RichText::new(format!("{hh:02}:{mm:02}")).size(20.0).strong().color(p.text));
                                            });
                                        });
                                }
                                if self.settings.newtab_show_shield {
                                    Frame::new()
                                        .fill(p.surface)
                                        .stroke(Stroke::new(1.0_f32, p.border))
                                        .corner_radius(CornerRadius::same(10))
                                        .inner_margin(Margin::same(12))
                                        .show(ui, |ui| {
                                            ui.vertical(|ui| {
                                                ui.set_min_width(140.0);
                                                ui.label(RichText::new("SHIELD TELEMETRY").size(10.0).strong().color(p.success));
                                                ui.label(RichText::new(format!("{} Blocked", self.total_blocked)).size(16.0).strong().color(p.text));
                                            });
                                        });
                                }
                                if self.settings.newtab_show_bookmarks {
                                    if let Some(store) = &self.storage {
                                        if let Ok(bookmarks) = store.list_bookmarks() {
                                            Frame::new()
                                                .fill(p.surface)
                                                .stroke(Stroke::new(1.0_f32, p.border))
                                                .corner_radius(CornerRadius::same(10))
                                                .inner_margin(Margin::same(12))
                                                .show(ui, |ui| {
                                                    ui.vertical(|ui| {
                                                        ui.set_min_width(170.0);
                                                        ui.label(RichText::new("BOOKMARKS").size(10.0).strong().color(p.accent));
                                                        if bookmarks.is_empty() {
                                                            ui.label(RichText::new("No bookmarks yet").size(12.0).color(p.text_muted));
                                                        }
                                                        for bm in bookmarks.iter().take(4) {
                                                            if ui.link(truncate(&bm.title, 22)).clicked() {
                                                                nav = Some(bm.url.clone());
                                                            }
                                                        }
                                                    });
                                                });
                                        }
                                    }
                                }
                            });
                            ui.add_space(10.0);
                            let mut w_chg = false;
                            ui.horizontal(|ui| {
                                ui.add_space(((ui.available_width() - 420.0) * 0.5).max(8.0));
                                w_chg |= ui.checkbox(&mut self.settings.newtab_show_clock, "Clock").changed();
                                w_chg |= ui.checkbox(&mut self.settings.newtab_show_shield, "Shield").changed();
                                w_chg |= ui.checkbox(&mut self.settings.newtab_show_bookmarks, "Bookmarks").changed();
                                w_chg |= ui.checkbox(&mut self.settings.newtab_show_history, "History").changed();
                            });
                            if w_chg {
                                self.persist_settings(ctx);
                            }
                        }
                    });
                });
            }
            "samarium://downloads" => {
                ScrollArea::vertical().show(ui, |ui| {
                    Frame::new().inner_margin(Margin::same(32)).show(ui, |ui| {
                        ui.set_max_width(860.0);
                        ui.label(RichText::new("Download Manager").size(22.0).strong().color(p.text));
                        ui.add_space(10.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.add(
                                TextEdit::singleline(&mut self.download_url_input)
                                    .hint_text("Enter direct file URL to download…")
                                    .desired_width(380.0),
                            );
                            if pill_chip(ui, "↓ Download", p, true).clicked()
                                && !self.download_url_input.trim().is_empty()
                            {
                                let url = std::mem::take(&mut self.download_url_input);
                                self.start_download(url, false, ctx);
                                self.show_toast("Download started…");
                            }
                            if pill_chip(ui, "Resume Partial", p, false).clicked()
                                && !self.download_url_input.trim().is_empty()
                            {
                                let url = std::mem::take(&mut self.download_url_input);
                                self.start_download(url, true, ctx);
                                self.show_toast("Resuming HTTP Range download…");
                            }
                            if pill_chip(ui, "Clear List", p, false).clicked() {
                                if let Some(store) = &self.storage {
                                    let _ = store.clear_downloads();
                                }
                            }
                        });
                        ui.add_space(8.0);
                        let mut dl_settings_changed = false;
                        ui.horizontal_wrapped(|ui| {
                            dl_settings_changed |= ui.checkbox(&mut self.settings.auto_categorize_downloads, "Auto-categorize into subfolders (Images/Documents/Archives/Installers)").changed();
                            dl_settings_changed |= ui.checkbox(&mut self.settings.preserve_motw, "Preserve Windows MOTW Zone.Identifier").changed();
                            dl_settings_changed |= ui.checkbox(&mut self.settings.download_sound_enabled, "Completion sound").changed();
                        });
                        if dl_settings_changed {
                            self.persist_settings(ctx);
                        }
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Expected SHA-256 (optional):").size(12.0).color(p.text_muted));
                            ui.add(
                                TextEdit::singleline(&mut self.sha256_expected)
                                    .hint_text("Paste expected 64-char SHA-256 hash to verify…")
                                    .desired_width(420.0),
                            );
                        });
                        ui.add_space(10.0);

                        // #188 Live Active Downloads Sparkline & ETA
                        for ad in &self.active_downloads {
                            if ad.completed {
                                continue;
                            }
                            Frame::new()
                                .fill(p.surface)
                                .stroke(Stroke::new(1.0_f32, p.accent))
                                .corner_radius(CornerRadius::same(10))
                                .inner_margin(Margin::same(12))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(RichText::new(&ad.filename).strong());
                                        ui.label(RichText::new(format!("{:.1} KB/s • {}", ad.current_kbps(), ad.eta_label())).color(p.accent));
                                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                            storage_tools::paint_sparkline(
                                                ui,
                                                &ad.speed_samples_kbps,
                                                Vec2::new(180.0, 26.0),
                                                p.success,
                                                p,
                                            );
                                        });
                                    });
                                });
                            ui.add_space(6.0);
                        }

                        ui.separator();
                        ui.add_space(8.0);
                        let mut resume_url: Option<String> = None;
                        let mut verify_req: Option<(i64, String)> = None;
                        let mut copy_path_req: Option<String> = None;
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
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label(RichText::new(&dl.filename).strong());
                                            ui.label(RichText::new(format!("{} KB", (dl.bytes_received / 1024).max(1))).color(p.text_muted));
                                            ui.label(RichText::new(&dl.status).color(p.success));
                                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                                if pill_chip(ui, "Copy Path", p, false).clicked() {
                                                    copy_path_req = Some(dl.save_path.clone());
                                                }
                                                if pill_chip(ui, "Reveal in Explorer", p, false).clicked() {
                                                    storage_tools::reveal_in_explorer(&dl.save_path);
                                                }
                                                if pill_chip(ui, "Verify SHA-256", p, false).clicked() {
                                                    verify_req = Some((dl.id, dl.save_path.clone()));
                                                }
                                                if dl.status != "Completed" && pill_chip(ui, "Resume", p, true).clicked() {
                                                    resume_url = Some(dl.url.clone());
                                                }
                                            });
                                        });
                                        ui.label(RichText::new(&dl.save_path).size(11.5).color(p.text_muted));
                                        if let Some(hash) = self.sha256_results.get(&dl.id) {
                                            let exp = self.sha256_expected.trim();
                                            let (badge, col) = if exp.is_empty() {
                                                (format!("SHA-256: {hash}"), p.text_muted)
                                            } else if hash.eq_ignore_ascii_case(exp) {
                                                (format!("MATCH [OK]  SHA-256: {hash}"), p.success)
                                            } else {
                                                (format!("MISMATCH [×]  SHA-256: {hash}"), p.danger)
                                            };
                                            ui.label(RichText::new(badge).font(FontId::monospace(10.5)).color(col));
                                        }
                                    });
                                ui.add_space(6.0);
                            }
                        }
                        if let Some(u) = resume_url {
                            self.start_download(u, true, ctx);
                        }
                        if let Some((dl_id, path)) = verify_req {
                            match storage_tools::compute_file_sha256(PathBuf::from(&path).as_path()) {
                                Ok(hash) => {
                                    self.sha256_results.insert(dl_id, hash);
                                }
                                Err(e) => self.show_toast(format!("SHA-256 failed: {e}")),
                            }
                        }
                        if let Some(cp) = copy_path_req {
                            set_clipboard_text(&cp);
                            self.show_toast("Copied file path to clipboard");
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
                        ui.set_max_width(880.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new("Browsing History").size(22.0).strong().color(p.text));
                            ui.add_space(12.0);
                            ui.add(
                                TextEdit::singleline(&mut self.history_search)
                                    .hint_text("Search history…")
                                    .desired_width(240.0),
                            );
                            // #181 Grouped History Timeline switcher
                            for (mode, lbl) in [
                                (storage_tools::HistoryGroupMode::Timeline, "Timeline"),
                                (storage_tools::HistoryGroupMode::Domain, "By Domain"),
                                (storage_tools::HistoryGroupMode::Hour, "By Hour"),
                                (storage_tools::HistoryGroupMode::Session, "By Session"),
                            ] {
                                if pill_chip(ui, lbl, p, self.history_group_mode == mode).clicked() {
                                    self.history_group_mode = mode;
                                }
                            }
                        });
                        ui.add_space(10.0);

                        // #183 Pause History Timer & #184 Selective Delete + #198 Auto-Purge
                        Frame::new()
                            .fill(p.surface)
                            .stroke(Stroke::new(1.0_f32, p.border))
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(Margin::same(12))
                            .show(ui, |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    let paused = self.is_history_paused();
                                    ui.label(
                                        RichText::new(if paused { "History PAUSED" } else { "Pause History:" })
                                            .strong()
                                            .color(if paused { p.danger } else { p.text }),
                                    );
                                    if paused {
                                        if pill_chip(ui, "Resume Recording", p, true).clicked() {
                                            self.history_paused_until = None;
                                            self.history_paused_until_restart = false;
                                        }
                                    } else {
                                        if pill_chip(ui, "15 min", p, false).clicked() {
                                            self.history_paused_until = Some(Instant::now() + std::time::Duration::from_secs(15 * 60));
                                            self.show_toast("History paused for 15 minutes");
                                        }
                                        if pill_chip(ui, "1 hour", p, false).clicked() {
                                            self.history_paused_until = Some(Instant::now() + std::time::Duration::from_secs(60 * 60));
                                            self.show_toast("History paused for 1 hour");
                                        }
                                        if pill_chip(ui, "Until Restart", p, false).clicked() {
                                            self.history_paused_until_restart = true;
                                            self.show_toast("History paused until restart");
                                        }
                                    }
                                    ui.separator();
                                    ui.label(RichText::new("Auto-Purge (days, 0=off):").size(11.5).color(p.text_muted));
                                    let mut days = self.settings.history_retention_days;
                                    if ui.add(egui::Slider::new(&mut days, 0..=365)).changed() {
                                        self.settings.history_retention_days = days;
                                        self.persist_settings(ctx);
                                        if days > 0 {
                                            if let Some(store) = &self.storage {
                                                let _ = store.purge_history_older_than_days(days);
                                            }
                                        }
                                    }
                                });
                                ui.add_space(6.0);
                                let mut del_toast: Option<String> = None;
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(RichText::new("Selective Delete:").size(11.5).color(p.text_muted));
                                    let now_s = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
                                    if pill_chip(ui, "Last Hour", p, false).clicked() {
                                        if let Some(s) = &self.storage {
                                            let n = s.delete_history_since(now_s - 3600).unwrap_or(0);
                                            del_toast = Some(format!("Deleted {n} entries from last hour"));
                                        }
                                    }
                                    if pill_chip(ui, "Last 24h", p, false).clicked() {
                                        if let Some(s) = &self.storage {
                                            let n = s.delete_history_since(now_s - 86_400).unwrap_or(0);
                                            del_toast = Some(format!("Deleted {n} entries from last 24h"));
                                        }
                                    }
                                    if pill_chip(ui, "Last 7d", p, false).clicked() {
                                        if let Some(s) = &self.storage {
                                            let n = s.delete_history_since(now_s - 7 * 86_400).unwrap_or(0);
                                            del_toast = Some(format!("Deleted {n} entries from last 7 days"));
                                        }
                                    }
                                    ui.add(TextEdit::singleline(&mut self.delete_domain_input).hint_text("domain.com").desired_width(140.0));
                                    if pill_chip(ui, "Delete Domain", p, false).clicked() && !self.delete_domain_input.trim().is_empty() {
                                        let dom = std::mem::take(&mut self.delete_domain_input);
                                        if let Some(s) = &self.storage {
                                            let n = s.delete_history_by_domain(&dom).unwrap_or(0);
                                            del_toast = Some(format!("Deleted {n} history entries for {dom}"));
                                        }
                                    }
                                    if pill_chip(ui, "Clear All", p, false).clicked() {
                                        if let Some(store) = &self.storage {
                                            let _ = store.clear_history();
                                            del_toast = Some("Cleared all browsing history".into());
                                        }
                                    }
                                });
                                if let Some(msg) = del_toast {
                                    self.show_toast(msg);
                                }
                            });

                        // #182 History Activity Calendar Heatmap (84 days / 12 weeks)
                        if let Some(store) = &self.storage {
                            if let Ok(daily) = store.history_daily_counts(84) {
                                ui.add_space(10.0);
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new("12-Week Activity Heatmap").size(11.5).strong().color(p.text_muted));
                                    ui.add_space(12.0);
                                    storage_tools::paint_history_heatmap(ui, &daily, p);
                                });
                            }
                        }

                        ui.add_space(10.0);
                        ui.separator();
                        ui.add_space(8.0);
                        if let Some(store) = &self.storage {
                            let entries = if self.history_search.trim().is_empty() {
                                store.recent_history(150).unwrap_or_default()
                            } else {
                                store.search_history(&self.history_search, 150).unwrap_or_default()
                            };
                            if entries.is_empty() {
                                ui.label(RichText::new("No history entries yet.").color(p.text_muted));
                            }
                            let mut open_split_url: Option<String> = None;
                            match self.history_group_mode {
                                storage_tools::HistoryGroupMode::Domain => {
                                    let mut groups: std::collections::BTreeMap<String, Vec<browser_storage::HistoryEntry>> =
                                        std::collections::BTreeMap::new();
                                    for e in entries {
                                        groups.entry(domain_from_url(&e.url)).or_default().push(e);
                                    }
                                    for (dom, items) in groups {
                                        ui.label(RichText::new(format!("{dom} ({})", items.len())).strong().size(13.0).color(p.accent));
                                        for entry in items.iter().take(12) {
                                            ui.horizontal(|ui| {
                                                ui.add_space(10.0);
                                                if ui.link(RichText::new(&entry.title).size(12.5)).clicked() {
                                                    nav = Some(entry.url.clone());
                                                }
                                                if pill_chip(ui, "Split", p, false).clicked() {
                                                    open_split_url = Some(entry.url.clone());
                                                }
                                            });
                                        }
                                        ui.add_space(6.0);
                                    }
                                }
                                storage_tools::HistoryGroupMode::Hour | storage_tools::HistoryGroupMode::Session => {
                                    let bucket_secs = if self.history_group_mode == storage_tools::HistoryGroupMode::Hour {
                                        3600
                                    } else {
                                        1800
                                    };
                                    let mut last_bucket: Option<i64> = None;
                                    for entry in entries {
                                        let b = entry.visited_at / bucket_secs;
                                        if last_bucket != Some(b) {
                                            last_bucket = Some(b);
                                            let lbl = if self.history_group_mode == storage_tools::HistoryGroupMode::Hour {
                                                format!("Hour Bucket #{b}")
                                            } else {
                                                format!("Session Window #{b}")
                                            };
                                            ui.add_space(6.0);
                                            ui.label(RichText::new(lbl).strong().size(12.0).color(p.accent));
                                        }
                                        ui.horizontal(|ui| {
                                            ui.add_space(10.0);
                                            if ui.link(RichText::new(&entry.title).size(12.5)).clicked() {
                                                nav = Some(entry.url.clone());
                                            }
                                            ui.label(RichText::new(truncate(&entry.url, 56)).color(p.text_muted).size(11.5));
                                            if pill_chip(ui, "Split", p, false).clicked() {
                                                open_split_url = Some(entry.url.clone());
                                            }
                                        });
                                    }
                                }
                                storage_tools::HistoryGroupMode::Timeline => {
                                    for entry in entries {
                                        ui.horizontal(|ui| {
                                            let link_resp = ui.link(RichText::new(&entry.title).size(13.5));
                                            if link_resp.clicked() {
                                                nav = Some(entry.url.clone());
                                            }
                                            if link_resp.middle_clicked() {
                                                open_split_url = Some(entry.url.clone());
                                            }
                                            ui.label(RichText::new(&entry.url).color(p.text_muted).size(12.0));
                                            if pill_chip(ui, "Split", p, false).clicked() {
                                                open_split_url = Some(entry.url.clone());
                                            }
                                        });
                                        ui.add_space(4.0);
                                    }
                                }
                            }
                            if let Some(u) = open_split_url {
                                self.open_link_in_split(u, false, ctx);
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
                        let mut open_split_url: Option<String> = None;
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
                                    if pill_chip(ui, "Split", p, false).clicked() {
                                        open_split_url = Some(bm.url.clone());
                                    }
                                    if pill_chip(ui, "Remove", p, false).clicked() {
                                        remove_url = Some(bm.url.clone());
                                    }
                                });
                                ui.add_space(4.0);
                            }
                        }
                        if let Some(u) = open_split_url {
                            self.open_link_in_split(u, false, ctx);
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
                                "Samarium Shell RAM: {:.1} MB  •  Open Tabs: {}  •  Live WebView2 Instances: {}  •  Disk Cache: {} items  •  Total Ads Blocked: {}",
                                ram_mb,
                                self.tabs.len(),
                                self.webview_host.live_count(),
                                self.http.disk_cache_count(),
                                self.total_blocked
                            ))
                            .size(12.5)
                            .color(p.text_muted),
                        );
                        ui.add_space(10.0);
                        // #41 #42 #44 #46 Opera GX-Style Limiters + Live RAM Sparkline + Disk HTTP Cache
                        Frame::new()
                            .fill(p.surface)
                            .stroke(Stroke::new(1.0_f32, p.border))
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(Margin::same(12))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new("Live RAM Sparkline (MB)").strong().size(12.0).color(p.accent));
                                    storage_tools::paint_sparkline(
                                        ui,
                                        &self.ram_history_mb,
                                        Vec2::new(260.0, 32.0),
                                        p.accent,
                                        p,
                                    );
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if pill_chip(ui, "Clear Disk Cache", p, false).clicked() {
                                            let n = self.http.clear_disk_cache();
                                            self.show_toast(format!("Cleared {n} disk HTTP cache entries"));
                                        }
                                    });
                                });
                                ui.add_space(8.0);
                                let mut lim_changed = false;
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(RichText::new("Hard RAM Limit (MB, 0=Off):").size(11.5).color(p.text));
                                    lim_changed |= ui.add(egui::Slider::new(&mut self.settings.ram_limit_mb, 0..=4096)).changed();
                                    ui.label(RichText::new("CPU Cap (%, 0=Off):").size(11.5).color(p.text));
                                    lim_changed |= ui.add(egui::Slider::new(&mut self.settings.cpu_limit_percent, 0..=100)).changed();
                                });
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(RichText::new("Network Throttle (KB/s, 0=Off):").size(11.5).color(p.text));
                                    lim_changed |= ui.add(egui::Slider::new(&mut self.settings.bandwidth_limit_kbps, 0..=10000)).changed();
                                    lim_changed |= ui.checkbox(&mut self.settings.disk_cache_enabled, "Persistent Disk HTTP Cache").changed();
                                });
                                if lim_changed {
                                    self.persist_settings(ctx);
                                }
                            });
                        ui.add_space(12.0);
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
                                                    if tab.audio_playing { "  •  ♪ Audio" } else { "" }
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
            "samarium://feeds" => {
                // #81 Built-In RSS / Atom Feed Reader
                ScrollArea::vertical().show(ui, |ui| {
                    Frame::new().inner_margin(Margin::same(32)).show(ui, |ui| {
                        ui.set_max_width(860.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("RSS / Atom Feed Reader").size(22.0).strong().color(p.text));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if pill_chip(ui, "↻ Refresh All Feeds", p, true).clicked() {
                                    self.refresh_rss_feeds(ctx);
                                }
                            });
                        });
                        ui.add_space(10.0);
                        let mut feeds_changed = false;
                        ui.horizontal(|ui| {
                            ui.add(
                                TextEdit::singleline(&mut self.new_feed_url_input)
                                    .hint_text("Add RSS or Atom feed URL (e.g. https://blog.rust-lang.org/feed.xml)…")
                                    .desired_width(440.0),
                            );
                            if pill_chip(ui, "+ Subscribe", p, true).clicked()
                                && !self.new_feed_url_input.trim().is_empty()
                            {
                                let u = std::mem::take(&mut self.new_feed_url_input).trim().to_string();
                                if !self.settings.rss_feeds.contains(&u) {
                                    self.settings.rss_feeds.push(u);
                                    feeds_changed = true;
                                }
                            }
                        });
                        let mut rm_feed: Option<usize> = None;
                        ui.horizontal_wrapped(|ui| {
                            for (i, f) in self.settings.rss_feeds.iter().enumerate() {
                                if pill_chip(ui, &format!("{} ×", truncate(&domain_from_url(f), 22)), p, false).clicked() {
                                    rm_feed = Some(i);
                                }
                            }
                        });
                        if let Some(i) = rm_feed {
                            self.settings.rss_feeds.remove(i);
                            feeds_changed = true;
                        }
                        if feeds_changed {
                            self.persist_settings(ctx);
                            self.refresh_rss_feeds(ctx);
                        }
                        ui.add_space(10.0);
                        ui.separator();
                        ui.add_space(8.0);
                        if self.rss_articles.is_empty() {
                            ui.label(RichText::new("Click 'Refresh All Feeds' to load latest articles.").color(p.text_muted));
                        } else {
                            let mut open_split: Option<String> = None;
                            for art in &self.rss_articles {
                                Frame::new()
                                    .fill(p.surface)
                                    .stroke(Stroke::new(1.0_f32, p.border))
                                    .corner_radius(CornerRadius::same(8))
                                    .inner_margin(Margin::same(10))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            if ui.link(RichText::new(&art.title).strong().size(13.5)).clicked() {
                                                nav = Some(art.link.clone());
                                            }
                                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                                if pill_chip(ui, "Split", p, false).clicked() {
                                                    open_split = Some(art.link.clone());
                                                }
                                            });
                                        });
                                        if !art.published.is_empty() {
                                            ui.label(RichText::new(&art.published).size(10.5).color(p.accent));
                                        }
                                        if !art.summary.is_empty() {
                                            ui.label(RichText::new(&art.summary).size(12.0).color(p.text_muted));
                                        }
                                    });
                                ui.add_space(5.0);
                            }
                            if let Some(u) = open_split {
                                self.open_link_in_split(u, false, ctx);
                            }
                        }
                    });
                });
            }
            "samarium://themes" => {
                // #61 Zen/Arc Boosts Live Site Restyler + #62 Element Zapper + #63 Community Marketplace + #64 Auto-Dark Mode
                ScrollArea::vertical().show(ui, |ui| {
                    Frame::new().inner_margin(Margin::same(32)).show(ui, |ui| {
                        ui.set_max_width(860.0);
                        ui.label(RichText::new("Boosts & Community Themes Marketplace").size(22.0).strong().color(p.text));
                        ui.label(
                            RichText::new("Live per-site CSS restyling, uBlock-style Element Zapper, Auto-Dark Mode, and encrypted Google Drive sync.")
                                .size(12.5)
                                .color(p.text_muted),
                        );
                        ui.add_space(12.0);
                        let mut changed = false;
                        Frame::new()
                            .fill(p.surface)
                            .stroke(Stroke::new(1.0_f32, p.border))
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(Margin::same(14))
                            .show(ui, |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    if ui.checkbox(&mut self.settings.auto_dark_mode, "Auto-Dark Mode for Any Website (Dynamic CSS Inverter)").changed() {
                                        changed = true;
                                    }
                                    if pill_chip(ui, "Apply Active Boosts Now", p, true).clicked() {
                                        self.apply_active_tab_boosts();
                                        self.show_toast("Applied Boosts & Auto-Dark CSS");
                                    }
                                    if pill_chip(ui, "Launch Element Zapper", p, false).clicked() {
                                        let tid = self.tabs[self.active_tab].id;
                                        self.webview_host.start_element_zapper(tid);
                                    }
                                });
                            });
                        ui.add_space(12.0);
                        // #63 Curated Community Boosts Marketplace
                        ui.label(RichText::new("COMMUNITY BOOSTS CATALOG").size(11.5).strong().color(p.accent));
                        ui.add_space(6.0);
                        for cat in SiteBoost::community_catalog() {
                            let installed = self.settings.site_boosts.iter().any(|b| b.id == cat.id);
                            Frame::new()
                                .fill(p.surface)
                                .stroke(Stroke::new(1.0_f32, p.border))
                                .corner_radius(CornerRadius::same(8))
                                .inner_margin(Margin::symmetric(12, 8))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.vertical(|ui| {
                                            ui.label(RichText::new(&cat.name).strong().size(13.0).color(p.text));
                                            ui.label(RichText::new(format!("Target: {} • {}", cat.domain, truncate(&cat.custom_css, 68))).size(11.0).color(p.text_muted));
                                        });
                                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                            if installed {
                                                ui.label(RichText::new("Installed").size(11.5).color(p.success));
                                            } else if pill_chip(ui, "+ Install Boost", p, true).clicked() {
                                                let mut b = cat.clone();
                                                b.enabled = true;
                                                self.settings.site_boosts.push(b);
                                                changed = true;
                                            }
                                        });
                                    });
                                });
                            ui.add_space(5.0);
                        }
                        ui.add_space(12.0);
                        // #61 Custom Boost Creator
                        ui.label(RichText::new("CREATE CUSTOM SITE BOOST").size(11.5).strong().color(p.accent));
                        ui.add_space(6.0);
                        Frame::new()
                            .fill(p.surface)
                            .stroke(Stroke::new(1.0_f32, p.border))
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(Margin::same(12))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.add(TextEdit::singleline(&mut self.new_boost_name).hint_text("Boost name").desired_width(180.0));
                                    ui.add(TextEdit::singleline(&mut self.new_boost_domain).hint_text("Domain (e.g. github.com or *)").desired_width(220.0));
                                });
                                ui.add_space(6.0);
                                ui.add_sized(
                                    Vec2::new(780.0, 68.0),
                                    TextEdit::multiline(&mut self.new_boost_css).font(FontId::monospace(12.0)),
                                );
                                ui.add_space(6.0);
                                if pill_chip(ui, "Save & Enable Boost", p, true).clicked()
                                    && !self.new_boost_domain.trim().is_empty()
                                {
                                    let id = format!(
                                        "boost_{}",
                                        SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(1)
                                    );
                                    let name = if self.new_boost_name.trim().is_empty() {
                                        format!("Boost {}", self.new_boost_domain.trim())
                                    } else {
                                        self.new_boost_name.trim().to_string()
                                    };
                                    self.settings.site_boosts.push(SiteBoost {
                                        id,
                                        name,
                                        domain: self.new_boost_domain.trim().to_ascii_lowercase(),
                                        custom_css: self.new_boost_css.clone(),
                                        font_family: String::new(),
                                        enabled: true,
                                    });
                                    self.new_boost_name.clear();
                                    self.new_boost_domain.clear();
                                    changed = true;
                                }
                            });
                        ui.add_space(10.0);
                        let mut rm_boost: Option<usize> = None;
                        for (i, b) in self.settings.site_boosts.iter_mut().enumerate() {
                            ui.horizontal(|ui| {
                                changed |= ui.checkbox(&mut b.enabled, format!("{} [{}]", b.name, b.domain)).changed();
                                if pill_chip(ui, "Remove", p, false).clicked() {
                                    rm_boost = Some(i);
                                }
                            });
                        }
                        if let Some(i) = rm_boost {
                            self.settings.site_boosts.remove(i);
                            changed = true;
                        }
                        if changed {
                            self.persist_settings(ctx);
                            self.apply_active_tab_boosts();
                        }
                    });
                });
            }
            "samarium://privacy" => {
                // #201 Built-In Fingerprint Audit & Security Controls Dashboard
                ScrollArea::vertical().show(ui, |ui| {
                    Frame::new().inner_margin(Margin::same(32)).show(ui, |ui| {
                        ui.set_max_width(880.0);
                        let (score, checks) = privacy_tools::privacy_audit_score(&self.settings);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Privacy & Fingerprint Audit Dashboard").size(22.0).strong().color(p.text));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(
                                    RichText::new(format!("Shield Score: {score}%"))
                                        .strong()
                                        .size(16.0)
                                        .color(if score >= 80 { p.success } else { p.accent }),
                                );
                            });
                        });
                        ui.label(
                            RichText::new("Third-Party Storage Partitioning: ACTIVE (--enable-features=ThirdPartyStoragePartitioning)")
                                .size(12.0)
                                .color(p.success),
                        );
                        ui.add_space(12.0);

                        // Audit Checklist Grid
                        Frame::new()
                            .fill(p.surface)
                            .stroke(Stroke::new(1.0_f32, p.border))
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(Margin::same(14))
                            .show(ui, |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    for (name, ok) in checks {
                                        let badge = if ok { format!("[ON] {name}") } else { format!("[OFF] {name}") };
                                        let col = if ok { p.success } else { p.text_muted };
                                        ui.label(RichText::new(badge).size(11.5).color(col));
                                        ui.add_space(8.0);
                                    }
                                });
                            });
                        ui.add_space(12.0);

                        // Hardening Toggles (#51, #53, #54, #57, #58, #202, #203, #206, #208, #209, #211, #219)
                        let mut priv_changed = false;
                        let mut apply_wv = false;
                        Frame::new()
                            .fill(p.surface)
                            .stroke(Stroke::new(1.0_f32, p.border))
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(Margin::same(14))
                            .show(ui, |ui| {
                                ui.label(RichText::new("ACTIVE SHIELDS & SPOOFING").strong().size(11.5).color(p.accent));
                                ui.add_space(6.0);
                                priv_changed |= ui.checkbox(&mut self.settings.anti_fingerprinting_enabled, "Stealth Anti-Fingerprinting Shield (Canvas / Audio / Hardware)").changed();
                                priv_changed |= ui.checkbox(&mut self.settings.fp_randomized_mode, "Randomized Per-Session Fingerprint Mode (unchecked = Deterministic per profile)").changed();
                                priv_changed |= ui.checkbox(&mut self.settings.block_webrtc_leak, "WebRTC IP Leak Guard (force relay-only ICE candidates)").changed();
                                priv_changed |= ui.checkbox(&mut self.settings.spoof_sec_ch_ua, "User-Agent Client Hints (Sec-CH-UA) Consistency Spoofer").changed();
                                priv_changed |= ui.checkbox(&mut self.settings.block_battery_api, "Battery Status API Blocker").changed();
                                priv_changed |= ui.checkbox(&mut self.settings.clipboard_permission_prompt, "Clipboard Read/Write Permission Prompt").changed();
                                priv_changed |= ui.checkbox(&mut self.settings.clear_site_data_on_close, "Auto-Delete Cookies & Site Data on Tab Close").changed();
                                priv_changed |= ui.checkbox(&mut self.settings.tor_proxy_enabled, "Tor / Onion SOCKS5 Quick-Toggle (127.0.0.1:9050)").changed();
                                priv_changed |= ui.checkbox(&mut self.settings.windows_hello_lock_enabled, "Windows Hello / Biometric Lock for Vault & Private Mode").changed();
                                priv_changed |= ui.checkbox(&mut self.settings.panic_button_enabled, "Instant Panic Button (Ctrl+Shift+P)").changed();
                                ui.add_space(6.0);
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(RichText::new("Autoplay Policy:").strong());
                                    priv_changed |= ui.selectable_value(&mut self.settings.autoplay_policy, AutoplayPolicy::Allow, "Allow").changed();
                                    priv_changed |= ui.selectable_value(&mut self.settings.autoplay_policy, AutoplayPolicy::BlockAudio, "Block Audio").changed();
                                    priv_changed |= ui.selectable_value(&mut self.settings.autoplay_policy, AutoplayPolicy::BlockAll, "Block All").changed();
                                });
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(RichText::new("Referrer Policy:").strong());
                                    for rp in ["no-referrer", "strict-origin-when-cross-origin", "origin", "same-origin"] {
                                        if pill_chip(ui, rp, p, self.settings.referrer_policy == rp).clicked() {
                                            self.settings.referrer_policy = rp.to_string();
                                            priv_changed = true;
                                        }
                                    }
                                });
                                ui.add_space(6.0);
                                ui.horizontal_wrapped(|ui| {
                                    priv_changed |= ui.checkbox(&mut self.settings.spoof_geo_enabled, "Geolocation Spoofing:").changed();
                                    ui.label("Lat:");
                                    priv_changed |= ui.add(egui::DragValue::new(&mut self.settings.spoof_geo_lat).speed(0.05)).changed();
                                    ui.label("Lon:");
                                    priv_changed |= ui.add(egui::DragValue::new(&mut self.settings.spoof_geo_lon).speed(0.05)).changed();
                                    if pill_chip(ui, "Apply to WebView2 Now", p, true).clicked() {
                                        apply_wv = true;
                                    }
                                    if pill_chip(ui, "Verify Windows Hello", p, false).clicked() {
                                        match privacy_tools::verify_windows_hello("Unlock Samarium Vault") {
                                            Ok(true) => {
                                                self.vault_unlocked = true;
                                                self.show_toast("Windows Hello verified!");
                                            }
                                            Ok(false) => self.show_toast("Windows Hello verification cancelled"),
                                            Err(e) => self.show_toast(e),
                                        }
                                    }
                                });
                            });

                        ui.add_space(10.0);
                        // #220 Burn After Closing + #224 Custom Local Hosts Rules
                        Frame::new()
                            .fill(p.surface)
                            .stroke(Stroke::new(1.0_f32, p.border))
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(Margin::same(14))
                            .show(ui, |ui| {
                                ui.label(RichText::new("EPHEMERAL 'BURN AFTER CLOSING' & CUSTOM HOSTS RULES").strong().size(11.5).color(p.accent));
                                ui.add_space(6.0);
                                ui.horizontal(|ui| {
                                    ui.add(TextEdit::singleline(&mut self.new_burn_domain_input).hint_text("Burn domain (e.g. bank.com)").desired_width(220.0));
                                    if pill_chip(ui, "+ Burn Rule", p, false).clicked() && !self.new_burn_domain_input.trim().is_empty() {
                                        let d = std::mem::take(&mut self.new_burn_domain_input).trim().to_ascii_lowercase();
                                        if !self.settings.burn_after_close_domains.contains(&d) {
                                            self.settings.burn_after_close_domains.push(d);
                                            priv_changed = true;
                                        }
                                    }
                                });
                                let mut rm_burn: Option<usize> = None;
                                ui.horizontal_wrapped(|ui| {
                                    for (i, d) in self.settings.burn_after_close_domains.iter().enumerate() {
                                        if pill_chip(ui, &format!("{d} ×"), p, false).clicked() {
                                            rm_burn = Some(i);
                                        }
                                    }
                                });
                                if let Some(i) = rm_burn {
                                    self.settings.burn_after_close_domains.remove(i);
                                    priv_changed = true;
                                }
                                ui.add_space(6.0);
                                ui.horizontal(|ui| {
                                    ui.add(TextEdit::singleline(&mut self.new_host_domain_input).hint_text("dev.local").desired_width(160.0));
                                    ui.add(TextEdit::singleline(&mut self.new_host_ip_input).hint_text("127.0.0.1").desired_width(130.0));
                                    if pill_chip(ui, "+ Hosts Override", p, false).clicked()
                                        && !self.new_host_domain_input.trim().is_empty()
                                        && !self.new_host_ip_input.trim().is_empty()
                                    {
                                        self.settings.custom_hosts_rules.push(HostOverrideRule {
                                            domain: std::mem::take(&mut self.new_host_domain_input).trim().to_string(),
                                            target_ip: std::mem::take(&mut self.new_host_ip_input).trim().to_string(),
                                        });
                                        priv_changed = true;
                                    }
                                });
                                let mut rm_host: Option<usize> = None;
                                ui.horizontal_wrapped(|ui| {
                                    for (i, h) in self.settings.custom_hosts_rules.iter().enumerate() {
                                        if pill_chip(ui, &format!("{} -> {} ×", h.domain, h.target_ip), p, false).clicked() {
                                            rm_host = Some(i);
                                        }
                                    }
                                });
                                if let Some(i) = rm_host {
                                    self.settings.custom_hosts_rules.remove(i);
                                    priv_changed = true;
                                }
                            });

                        ui.add_space(10.0);
                        // #222 Proxy Tester + #60 Password Generator & HIBP Breach Check + #215 Cookie Jar
                        Frame::new()
                            .fill(p.surface)
                            .stroke(Stroke::new(1.0_f32, p.border))
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(Margin::same(14))
                            .show(ui, |ui| {
                                ui.label(RichText::new("PROXY TESTER, PASSWORD BREACH CHECK & COOKIE JAR").strong().size(11.5).color(p.accent));
                                ui.add_space(6.0);
                                ui.horizontal_wrapped(|ui| {
                                    if pill_chip(ui, "Test Proxy & Latency", p, true).clicked() {
                                        let proxy = if self.settings.tor_proxy_enabled {
                                            "socks5h://127.0.0.1:9050".to_string()
                                        } else {
                                            self.settings.profile_proxy.clone()
                                        };
                                        let tx = self.tx.clone();
                                        let egui_ctx = ctx.clone();
                                        std::thread::spawn(move || {
                                            let res = HttpClient::test_proxy_connectivity(&proxy);
                                            let _ = tx.send(WorkerEvent::ProxyTestDone(res));
                                            egui_ctx.request_repaint();
                                        });
                                    }
                                    if let Some(pr) = &self.proxy_test_result {
                                        ui.label(
                                            RichText::new(format!(
                                                "{}: {} ({} ms) {}",
                                                pr.proxy_url,
                                                if pr.reachable { "OK" } else { "FAILED" },
                                                pr.latency_ms,
                                                pr.detail
                                            ))
                                            .size(11.5)
                                            .color(if pr.reachable { p.success } else { p.danger }),
                                        );
                                    }
                                });
                                ui.add_space(8.0);
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(RichText::new("Generated Password:").size(12.0).color(p.text_muted));
                                    ui.label(RichText::new(&self.generated_password).font(FontId::monospace(12.5)).color(p.text));
                                    if pill_chip(ui, "Regenerate", p, false).clicked() {
                                        self.generated_password = privacy_tools::generate_strong_password(18, true);
                                    }
                                    if pill_chip(ui, "Copy", p, false).clicked() {
                                        set_clipboard_text(&self.generated_password);
                                        self.show_toast("Copied generated password");
                                    }
                                });
                                ui.add_space(6.0);
                                ui.horizontal_wrapped(|ui| {
                                    ui.add(
                                        TextEdit::singleline(&mut self.breach_password_input)
                                            .password(true)
                                            .hint_text("Check password via HIBP k-Anonymity…")
                                            .desired_width(240.0),
                                    );
                                    if pill_chip(ui, "Check Breach (k-Anonymity)", p, false).clicked()
                                        && !self.breach_password_input.is_empty()
                                    {
                                        let pw = self.breach_password_input.clone();
                                        let http = self.http.clone();
                                        let tx = self.tx.clone();
                                        let egui_ctx = ctx.clone();
                                        std::thread::spawn(move || {
                                            let res = privacy_tools::check_password_breach_hibp(&http, &pw);
                                            let _ = tx.send(WorkerEvent::BreachCheckDone(res));
                                            egui_ctx.request_repaint();
                                        });
                                    }
                                    if let Some(msg) = &self.breach_result_msg {
                                        ui.label(RichText::new(msg).size(11.5).color(p.text));
                                    }
                                });
                                ui.add_space(8.0);
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(format!("Cookie Jar ({} entries)", self.cookie_jar_entries.len())).strong().size(12.0));
                                    if pill_chip(ui, "Refresh Active Tab Cookies", p, false).clicked() {
                                        let tid = self.tabs[self.active_tab].id;
                                        self.webview_host.request_cookie_jar(tid);
                                    }
                                });
                                let mut del_cookie: Option<String> = None;
                                for (k, v) in self.cookie_jar_entries.iter().take(12) {
                                    ui.horizontal(|ui| {
                                        ui.label(RichText::new(format!("{k} = {}", truncate(v, 44))).font(FontId::monospace(11.0)).color(p.text_muted));
                                        if pill_chip(ui, "Delete", p, false).clicked() {
                                            del_cookie = Some(k.clone());
                                        }
                                    });
                                }
                                if let Some(ck) = del_cookie {
                                    let tid = self.tabs[self.active_tab].id;
                                    self.webview_host.delete_cookie(tid, &ck);
                                }
                            });

                        if priv_changed {
                            self.persist_settings(ctx);
                        }
                        ui.add_space(10.0);
                        // #242 WebAuthn/Passkey Status + #244 Multiple Autofill Identities + #247 Password Health + #248 Change History + #249 Auto-Lock
                        Frame::new()
                            .fill(p.surface)
                            .stroke(Stroke::new(1.0_f32, p.border))
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(Margin::same(14))
                            .show(ui, |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(RichText::new("VAULT HEALTH, PASSKEYS & AUTOFILL IDENTITIES").strong().size(11.5).color(p.accent));
                                    ui.label(RichText::new("• WebAuthn / Passkeys: Supported (Windows Hello)").size(11.5).color(p.success));
                                    ui.label(
                                        RichText::new(if self.vault_unlocked { "• Vault: Unlocked" } else { "• Vault: Locked" })
                                            .size(11.5)
                                            .color(if self.vault_unlocked { p.success } else { p.danger }),
                                    );
                                });
                                ui.add_space(6.0);
                                let mut lock_changed = false;
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new("Vault Auto-Lock on Idle/Minimize (min, 0=Off):").size(11.5).color(p.text_muted));
                                    lock_changed |= ui.add(egui::Slider::new(&mut self.settings.vault_auto_lock_minutes, 0..=60)).changed();
                                });
                                if let Some(store) = &self.storage {
                                    let entries = store.list_vault_entries().unwrap_or_default();
                                    let health = privacy_tools::analyze_vault_health(&entries);
                                    ui.label(
                                        RichText::new(format!(
                                            "Password Health Score: {}%  •  Total: {}  •  Strong: {}  •  Weak: {}  •  Reused: {}",
                                            health.health_score, health.total, health.strong_count, health.weak_count, health.reused_count
                                        ))
                                        .size(12.0)
                                        .color(if health.health_score >= 80 { p.success } else { p.danger }),
                                    );
                                    let hist = store.list_vault_history(5).unwrap_or_default();
                                    if !hist.is_empty() {
                                        ui.label(RichText::new(format!("Password Change History: {} recorded rotation(s)", hist.len())).size(11.0).color(p.text_muted));
                                    }
                                }
                                ui.add_space(6.0);
                                ui.label(RichText::new("Multiple Autofill Identities:").strong().size(12.0));
                                ui.horizontal_wrapped(|ui| {
                                    ui.add(TextEdit::singleline(&mut self.new_id_label).hint_text("Label (Work/Personal)").desired_width(120.0));
                                    ui.add(TextEdit::singleline(&mut self.new_id_name).hint_text("Full Name").desired_width(130.0));
                                    ui.add(TextEdit::singleline(&mut self.new_id_email).hint_text("Email").desired_width(150.0));
                                    ui.add(TextEdit::singleline(&mut self.new_id_phone).hint_text("Phone").desired_width(110.0));
                                    ui.add(TextEdit::singleline(&mut self.new_id_addr).hint_text("Address").desired_width(150.0));
                                    if pill_chip(ui, "+ Add Identity", p, true).clicked() && !self.new_id_label.trim().is_empty() {
                                        let id = format!("id_{}", self.settings.autofill_identities.len() + 1);
                                        self.settings.autofill_identities.push(AutofillIdentity {
                                            id,
                                            label: std::mem::take(&mut self.new_id_label).trim().to_string(),
                                            full_name: std::mem::take(&mut self.new_id_name).trim().to_string(),
                                            email: std::mem::take(&mut self.new_id_email).trim().to_string(),
                                            phone: std::mem::take(&mut self.new_id_phone).trim().to_string(),
                                            address: std::mem::take(&mut self.new_id_addr).trim().to_string(),
                                        });
                                        lock_changed = true;
                                    }
                                });
                                let mut fill_id_idx: Option<usize> = None;
                                let mut rm_id_idx: Option<usize> = None;
                                for (i, ident) in self.settings.autofill_identities.iter().enumerate() {
                                    ui.horizontal(|ui| {
                                        ui.label(RichText::new(format!("{} — {} ({})", ident.label, ident.full_name, ident.email)).size(11.5).color(p.text));
                                        if pill_chip(ui, "Fill Active Tab", p, false).clicked() {
                                            fill_id_idx = Some(i);
                                        }
                                        if pill_chip(ui, "×", p, false).clicked() {
                                            rm_id_idx = Some(i);
                                        }
                                    });
                                }
                                if let Some(i) = fill_id_idx {
                                    let ident = self.settings.autofill_identities[i].clone();
                                    let tid = self.tabs[self.active_tab].id;
                                    self.webview_host.autofill_identity(tid, &ident.full_name, &ident.email, &ident.phone, &ident.address);
                                    self.show_toast(format!("Autofilled identity \"{}\"", ident.label));
                                }
                                if let Some(i) = rm_id_idx {
                                    self.settings.autofill_identities.remove(i);
                                    lock_changed = true;
                                }
                                if lock_changed {
                                    self.persist_settings(ctx);
                                }
                            });
                        if apply_wv {
                            let persona = persona_from_settings(&self.settings, parse_cli_cdp_port());
                            self.webview_host.switch_persona(persona);
                            self.show_toast("Applied privacy shields to WebView2");
                        }
                    });
                });
            }
            "samarium://settings/search" => {
                // #141 Custom Search Engine Manager (`samarium://settings/search`)
                ScrollArea::vertical().show(ui, |ui| {
                    Frame::new().inner_margin(Margin::same(32)).show(ui, |ui| {
                        ui.set_max_width(760.0);
                        ui.label(RichText::new("Custom Search Engine Manager").size(22.0).strong().color(p.text));
                        ui.label(
                            RichText::new("Type `<keyword> <query>` in the omnibox (e.g. `yt rust`, `gh wry`, `cmp rust` for 3-way compare).")
                                .size(12.5)
                                .color(p.text_muted),
                        );
                        ui.add_space(14.0);
                        let mut changed = false;
                        Frame::new()
                            .fill(p.surface)
                            .stroke(Stroke::new(1.0_f32, p.border))
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(Margin::same(14))
                            .show(ui, |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    ui.add(TextEdit::singleline(&mut self.new_engine_name).hint_text("Name (e.g. MDN)").desired_width(140.0));
                                    ui.add(TextEdit::singleline(&mut self.new_engine_kw).hint_text("Keyword (mdn)").desired_width(100.0));
                                    ui.add(TextEdit::singleline(&mut self.new_engine_url).hint_text("https://.../?q=%s").desired_width(300.0));
                                    if pill_chip(ui, "+ Add Engine", p, true).clicked()
                                        && !self.new_engine_kw.trim().is_empty()
                                        && self.new_engine_url.contains("%s")
                                    {
                                        let name = if self.new_engine_name.trim().is_empty() {
                                            self.new_engine_kw.trim().to_string()
                                        } else {
                                            self.new_engine_name.trim().to_string()
                                        };
                                        self.settings.custom_search_engines.push(CustomSearchEngine {
                                            name,
                                            keyword: self.new_engine_kw.trim().to_ascii_lowercase(),
                                            url_template: self.new_engine_url.trim().to_string(),
                                        });
                                        self.new_engine_name.clear();
                                        self.new_engine_kw.clear();
                                        self.new_engine_url.clear();
                                        changed = true;
                                    }
                                });
                            });
                        ui.add_space(12.0);
                        let mut remove_idx: Option<usize> = None;
                        for (i, eng) in self.settings.custom_search_engines.iter().enumerate() {
                            Frame::new()
                                .fill(p.surface)
                                .stroke(Stroke::new(1.0_f32, p.border))
                                .corner_radius(CornerRadius::same(8))
                                .inner_margin(Margin::symmetric(12, 8))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(RichText::new(format!(" {} ", eng.keyword)).font(FontId::monospace(12.0)).color(p.accent));
                                        ui.label(RichText::new(&eng.name).strong().size(13.0).color(p.text));
                                        ui.label(RichText::new(&eng.url_template).size(11.5).color(p.text_muted));
                                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                            if pill_chip(ui, "Remove", p, false).clicked() {
                                                remove_idx = Some(i);
                                            }
                                        });
                                    });
                                });
                            ui.add_space(5.0);
                        }
                        if let Some(rm) = remove_idx {
                            self.settings.custom_search_engines.remove(rm);
                            changed = true;
                        }
                        if changed {
                            self.persist_settings(ctx);
                            self.show_toast("Updated custom search engines");
                        }
                    });
                });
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

                            section_card(ui, "WINDOWS 11 DESKTOP INTEGRATION", "System tray keep-alive, Taskbar Jump List, Explorer context menu, and gestures.", &mut |ui| {
                                changed |= ui.checkbox(&mut self.settings.tray_keep_alive, "Enable System Tray icon & background keep-alive").changed();
                                ui.add_space(5.0);
                                changed |= ui.checkbox(&mut self.settings.mouse_gestures_enabled, "Enable Native Mouse Gestures (Right-button drag)").changed();
                                ui.add_space(5.0);
                                changed |= ui.checkbox(&mut self.settings.rocker_gestures_enabled, "Enable Rocker Gestures (R+L = Back, L+R = Forward)").changed();
                                ui.add_space(5.0);
                                changed |= ui.checkbox(&mut self.settings.smart_clipboard_banner, "Show Smart Clipboard URL Banner when a link is copied").changed();
                                ui.add_space(5.0);
                                changed |= ui.checkbox(&mut self.settings.custom_context_menu, "Use Samarium Custom Right-Click Page Context Menu (hold Shift for native menu)").changed();
                                ui.add_space(10.0);
                                ui.horizontal_wrapped(|ui| {
                                    if pill_chip(ui, "Hide to System Tray", p, false).clicked() {
                                        if let Some(hwnd) = self.main_hwnd {
                                            win32_desktop::hide_window_to_tray(hwnd);
                                        }
                                    }
                                    if pill_chip(ui, "Install Taskbar Jump List Tasks", p, false).clicked() {
                                        match win32_desktop::install_taskbar_jumplist_tasks() {
                                            Ok(n) => copied_toast = Some(format!("Created {n} Taskbar Jump List shortcuts")),
                                            Err(e) => copied_toast = Some(format!("Jump List error: {e}")),
                                        }
                                    }
                                    if pill_chip(ui, "Register Explorer 'Open with Samarium'", p, true).clicked() {
                                        match win32_desktop::register_explorer_context_menu(true) {
                                            Ok(()) => copied_toast = Some("Registered Explorer 'Open with Samarium' menu".into()),
                                            Err(e) => copied_toast = Some(format!("Registry error: {e}")),
                                        }
                                    }
                                    if pill_chip(ui, "Remove Explorer Menu", p, false).clicked() {
                                        let _ = win32_desktop::register_explorer_context_menu(false);
                                        copied_toast = Some("Removed Explorer 'Open with Samarium' menu".into());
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
                                ui.add_space(8.0);
                                changed |= ui.checkbox(&mut self.settings.sync_windows_theme, "Live sync with Windows Light/Dark System Theme").changed();
                                ui.add_space(6.0);
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new("Window Opacity (Dev Overlay Mode):").strong());
                                    let op_changed = ui
                                        .add(egui::Slider::new(&mut self.settings.window_opacity_percent, 35..=100).suffix("%"))
                                        .changed();
                                    if op_changed {
                                        changed = true;
                                        if let Some(hwnd) = self.main_hwnd {
                                            win32_desktop::set_window_opacity(hwnd, self.settings.window_opacity_percent);
                                        }
                                    }
                                });
                            });

                            section_card(ui, "TABS, SIDEBAR & TOOLBAR", "Control tab layout, sliding rail animations, and top-bar elements.", &mut |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(RichText::new("Tab Bar Position:").strong());
                                    changed |= ui.selectable_value(&mut self.settings.tab_position, TabPosition::Left, "Left Sidebar").changed();
                                    changed |= ui.selectable_value(&mut self.settings.tab_position, TabPosition::Right, "Right Sidebar").changed();
                                    changed |= ui.selectable_value(&mut self.settings.tab_position, TabPosition::Top, "Top Bar").changed();
                                    changed |= ui.selectable_value(&mut self.settings.tab_position, TabPosition::Bottom, "Bottom Bar").changed();
                                });
                                ui.add_space(8.0);
                                changed |= ui.checkbox(&mut self.settings.sidebar_auto_collapse, "Compact 52px favicon sidebar (auto-expands on hover without resizing websites)").changed();
                                ui.add_space(6.0);
                                changed |= ui.checkbox(&mut self.settings.show_address_bar, "Always show unified Address Bar (Ctrl+Shift+B)").changed();
                                ui.add_space(6.0);
                                changed |= ui.checkbox(&mut self.settings.show_extensions_bar, "Show Extensions Bar to the right of the search bar").changed();
                                ui.add_space(6.0);
                                changed |= ui.checkbox(&mut self.settings.auto_tab_grouping, "Auto-group same-domain tabs into collapsible Tab Islands").changed();
                                ui.add_space(6.0);
                                ui.label(RichText::new("Toolbar Layout Customizer:").strong().size(12.0));
                                ui.horizontal_wrapped(|ui| {
                                    changed |= ui.checkbox(&mut self.settings.toolbar_show_bookmarks, "Bookmark Star").changed();
                                    changed |= ui.checkbox(&mut self.settings.toolbar_show_downloads, "Downloads").changed();
                                    changed |= ui.checkbox(&mut self.settings.toolbar_show_ai, "AI Chip").changed();
                                    changed |= ui.checkbox(&mut self.settings.toolbar_show_settings, "Settings Gear").changed();
                                    changed |= ui.checkbox(&mut self.settings.auto_dark_mode, "Auto-Dark Websites").changed();
                                });
                            });

                            section_card(ui, "WORKSPACES: ACCENT THEME, ICON & AUTO-ROUTING", "Customize each workspace's icon, accent color, optional theme override, and domain rules.", &mut |ui| {
                                let icons = ["●", "★", "▲", "♥", "⚙", "♪", "+", "»"];
                                let swatches: [[u8; 3]; 6] = [
                                    [99, 102, 241],
                                    [16, 185, 129],
                                    [14, 165, 233],
                                    [249, 115, 22],
                                    [236, 72, 153],
                                    [168, 85, 247],
                                ];
                                let mut ws_modified = false;
                                for ws in &mut self.workspaces {
                                    ui.horizontal_wrapped(|ui| {
                                        if pill_chip(ui, if ws.icon.is_empty() { "●" } else { &ws.icon }, p, false).clicked() {
                                            let cur = icons.iter().position(|&ic| ic == ws.icon).unwrap_or(0);
                                            ws.icon = icons[(cur + 1) % icons.len()].to_string();
                                            ws_modified = true;
                                        }
                                        ui.label(RichText::new(&ws.name).strong().color(p.text));
                                        for rgb in swatches {
                                            let col = Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
                                            let (r, resp) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::click());
                                            ui.painter().circle_filled(r.center(), 6.5, col);
                                            if ws.color_rgb == rgb {
                                                ui.painter().circle_stroke(r.center(), 7.5, Stroke::new(1.5_f32, p.text));
                                            }
                                            if resp.clicked() {
                                                ws.color_rgb = rgb;
                                                ws_modified = true;
                                            }
                                        }
                                        let cur_label = ws.theme_override.map(|t| t.name()).unwrap_or("Inherit Theme");
                                        if pill_chip(ui, cur_label, p, ws.theme_override.is_some()).clicked() {
                                            let all = ThemePreset::all();
                                            ws.theme_override = match ws.theme_override {
                                                None => Some(all[0]),
                                                Some(cur) => {
                                                    let idx = all.iter().position(|&t| t == cur).unwrap_or(0);
                                                    if idx + 1 < all.len() { Some(all[idx + 1]) } else { None }
                                                }
                                            };
                                            ws_modified = true;
                                        }
                                    });
                                    ui.add_space(4.0);
                                }
                                if ws_modified {
                                    changed = true;
                                }

                                ui.add_space(8.0);
                                ui.separator();
                                ui.add_space(8.0);

                                // #104 Domain Auto-Pin Rules
                                ui.label(RichText::new("Domain Auto-Pin Rules").strong().size(12.5).color(p.text));
                                ui.horizontal(|ui| {
                                    ui.add(
                                        TextEdit::singleline(&mut self.new_auto_pin_input)
                                            .desired_width(220.0)
                                            .hint_text("e.g. mail.google.com"),
                                    );
                                    if pill_chip(ui, "+ Auto-Pin", p, false).clicked()
                                        && !self.new_auto_pin_input.trim().is_empty()
                                    {
                                        let d = std::mem::take(&mut self.new_auto_pin_input)
                                            .trim()
                                            .to_ascii_lowercase();
                                        if !self.settings.auto_pin_domains.contains(&d) {
                                            self.settings.auto_pin_domains.push(d);
                                            changed = true;
                                        }
                                    }
                                });
                                let mut remove_pin: Option<usize> = None;
                                ui.horizontal_wrapped(|ui| {
                                    for (i, d) in self.settings.auto_pin_domains.iter().enumerate() {
                                        if pill_chip(ui, &format!("{d} ×"), p, false).clicked() {
                                            remove_pin = Some(i);
                                        }
                                    }
                                });
                                if let Some(i) = remove_pin {
                                    self.settings.auto_pin_domains.remove(i);
                                    changed = true;
                                }

                                ui.add_space(8.0);
                                // #108 Workspace Auto-Routing Rules
                                ui.label(RichText::new("Workspace Auto-Routing Rules").strong().size(12.5).color(p.text));
                                ui.horizontal_wrapped(|ui| {
                                    ui.add(
                                        TextEdit::singleline(&mut self.new_route_domain_input)
                                            .desired_width(180.0)
                                            .hint_text("e.g. linear.app"),
                                    );
                                    for ws in &self.workspaces {
                                        let sel = self.new_route_ws_id == ws.id;
                                        if pill_chip(ui, &ws.name, p, sel).clicked() {
                                            self.new_route_ws_id = ws.id.clone();
                                        }
                                    }
                                    if pill_chip(ui, "+ Route Rule", p, true).clicked()
                                        && !self.new_route_domain_input.trim().is_empty()
                                    {
                                        let dom = std::mem::take(&mut self.new_route_domain_input)
                                            .trim()
                                            .to_ascii_lowercase();
                                        let ws_id = if self.workspaces.iter().any(|w| w.id == self.new_route_ws_id) {
                                            self.new_route_ws_id.clone()
                                        } else {
                                            self.active_workspace_id.clone()
                                        };
                                        self.settings.workspace_routing_rules.push(WorkspaceRouteRule {
                                            domain: dom,
                                            workspace_id: ws_id,
                                        });
                                        changed = true;
                                    }
                                });
                                let mut remove_route: Option<usize> = None;
                                ui.horizontal_wrapped(|ui| {
                                    for (i, r) in self.settings.workspace_routing_rules.iter().enumerate() {
                                        let ws_lbl = self
                                            .workspaces
                                            .iter()
                                            .find(|w| w.id == r.workspace_id)
                                            .map(|w| w.name.as_str())
                                            .unwrap_or(&r.workspace_id);
                                        if pill_chip(ui, &format!("{} -> {} ×", r.domain, ws_lbl), p, false).clicked() {
                                            remove_route = Some(i);
                                        }
                                    }
                                });
                                if let Some(i) = remove_route {
                                    self.settings.workspace_routing_rules.remove(i);
                                    changed = true;
                                }
                            });

                            section_card(ui, "ZOOM & TYPOGRAPHY", "Dynamic per-inch screen (PPI) text scaling, UI zoom, default page zoom, and scrolling feel.", &mut |ui| {
                                changed |= ui.checkbox(
                                    &mut self.settings.auto_ppi_scaling,
                                    format!(
                                        "Dynamic Per-Inch Screen Text Scaling (Detected: ~{:.0} PPI • Active UI Scale: {:.0}%)",
                                        self.detected_screen_ppi,
                                        self.last_applied_ui_zoom * 100.0
                                    ),
                                ).changed();
                                ui.add_space(6.0);
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new("UI & Text Scale Multiplier:").strong());
                                    changed |= ui.add(egui::Slider::new(&mut self.settings.ui_scale_percent, 80..=150).suffix("%")).changed();
                                });
                                ui.add_space(6.0);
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
                                ui.add_space(10.0);
                                ui.label(RichText::new("Tab Hibernation Exclusion List (never suspend these domains):").strong().size(12.0).color(p.text));
                                ui.horizontal(|ui| {
                                    ui.add(
                                        TextEdit::singleline(&mut self.new_hib_exclude_input)
                                            .desired_width(220.0)
                                            .hint_text("e.g. music.youtube.com"),
                                    );
                                    if pill_chip(ui, "+ Exclude", p, false).clicked()
                                        && !self.new_hib_exclude_input.trim().is_empty()
                                    {
                                        let dom = std::mem::take(&mut self.new_hib_exclude_input)
                                            .trim()
                                            .to_ascii_lowercase();
                                        if !self.settings.hibernation_exclude_domains.contains(&dom) {
                                            self.settings.hibernation_exclude_domains.push(dom);
                                            changed = true;
                                        }
                                    }
                                });
                                let mut remove_excl: Option<usize> = None;
                                ui.horizontal_wrapped(|ui| {
                                    for (i, d) in self.settings.hibernation_exclude_domains.iter().enumerate() {
                                        if pill_chip(ui, &format!("{d} ×"), p, false).clicked() {
                                            remove_excl = Some(i);
                                        }
                                    }
                                });
                                if let Some(i) = remove_excl {
                                    self.settings.hibernation_exclude_domains.remove(i);
                                    changed = true;
                                }
                            });

                            section_card(ui, "GRAPHICS, CROSS-PLATFORM & ENGINE BACKENDS", "Hardware GPU, native wry WebView engine, cosmic-text shaping, CLI reader, and optional Servo backend.", &mut |ui| {
                                ui.label(RichText::new(format!("GPU Backend: {}", servo_backend::platform_gpu_backend_name())).size(12.5).color(p.text));
                                ui.label(RichText::new(format!("Native WebView Engine (wry): {}", servo_backend::platform_webview_engine_name())).size(12.0).color(p.text_muted));
                                ui.label(RichText::new(format!(
                                    "Pure-Rust Engine: html5ever (WHATWG HTML5) • cssparser (W3C CSS3 + var() + @media) • Taffy Flex/Grid • resvg SVG • cosmic-text: {}",
                                    if servo_backend::is_cosmic_text_compiled() { "enabled" } else { "opt-in (--features cosmic-text)" }
                                )).size(11.5).color(p.text_muted));
                                ui.label(RichText::new("Headless CLI Reader: samarium.exe --fetch <URL> --dump markdown|text|ax|html").size(11.5).color(p.text_muted));
                                ui.add_space(6.0);
                                ui.horizontal(|ui| {
                                    let mut want_servo = self.servo_backend.enabled;
                                    if ui.checkbox(&mut want_servo, "Use Optional Servo Engine Backend (--features servo)").changed() {
                                        if let Err(msg) = self.servo_backend.set_enabled(want_servo) {
                                            self.show_toast(msg);
                                        }
                                    }
                                    ui.label(
                                        RichText::new(if servo_backend::is_servo_compiled() { "● Compiled" } else { "○ Feature Flag Off" })
                                            .size(11.5)
                                            .color(if servo_backend::is_servo_compiled() { p.success } else { p.text_muted }),
                                    );
                                });
                                ui.label(RichText::new(&self.servo_backend.status_message).size(11.0).color(p.text_muted));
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
                                ui.add_space(6.0);
                                changed |= ui.checkbox(
                                    &mut self.settings.mcp_no_screenshots,
                                    "Text-Only MCP Mode (hide samarium_screenshot tool to save image tokens — defaults to snapshot/markdown)",
                                ).changed();
                                ui.add_space(4.0);
                                changed |= ui.checkbox(
                                    &mut self.settings.mcp_require_approval,
                                    "Require Human-in-the-Loop Approval Banner before sensitive MCP actions (click, type, eval_js, open)",
                                ).changed();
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
                                let slim_cmd = format!("codex mcp add samarium -- \"{exe_path}\" --mcp-stdio --slim --no-screenshots");
                                let json_cfg = format!(
                                    "{{\n  \"mcpServers\": {{\n    \"samarium\": {{\n      \"command\": \"{}\",\n      \"args\": [\"--mcp-stdio\", \"--no-screenshots\"]\n    }}\n  }}\n}}",
                                    exe_path.replace('\\', "\\\\")
                                );
                                for (label, cmd) in [
                                    ("Copy Claude Code (HTTP)", claude_cmd),
                                    ("Copy Codex CLI (Stdio — 20 Tools)", codex_cmd),
                                    ("Copy Slim Text-Only MCP (8 Core Tools, No Screenshots)", slim_cmd),
                                    ("Copy Cursor / Claude Desktop JSON (Text-Only)", json_cfg),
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

                            section_card(ui, "IMPORT FROM CHROME / BRAVE / EDGE", "1-click import of bookmarks & history from installed Chromium browsers or HTML/JSON exports.", &mut |ui| {
                                let detected = detect_installed_browsers();
                                if detected.is_empty() {
                                    ui.label(RichText::new("No local Chrome/Brave/Edge profiles auto-detected.").size(12.0).color(p.text_muted));
                                } else {
                                    for br in detected {
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label(RichText::new(&br.name).strong().color(p.text));
                                            if let Some(bm_path) = &br.bookmarks_path {
                                                if pill_chip(ui, "Import Bookmarks", p, true).clicked() {
                                                    if let (Some(store), Ok(txt)) = (&self.storage, std::fs::read_to_string(bm_path)) {
                                                        match import_chromium_bookmarks_json(store, &txt) {
                                                            Ok(n) => copied_toast = Some(format!("Imported {n} bookmarks from {}", br.name)),
                                                            Err(e) => copied_toast = Some(format!("Import error: {e}")),
                                                        }
                                                    }
                                                }
                                            }
                                            if let Some(h_path) = &br.history_path {
                                                if pill_chip(ui, "Import History", p, false).clicked() {
                                                    if let Some(store) = &self.storage {
                                                        match import_chromium_history_db(store, h_path, 500) {
                                                            Ok(n) => copied_toast = Some(format!("Imported {n} history items from {}", br.name)),
                                                            Err(e) => copied_toast = Some(format!("History import error: {e}")),
                                                        }
                                                    }
                                                }
                                            }
                                        });
                                        ui.add_space(4.0);
                                    }
                                }
                                ui.add_space(6.0);
                                ui.horizontal(|ui| {
                                    ui.add(
                                        TextEdit::singleline(&mut self.import_file_path)
                                            .desired_width(340.0)
                                            .hint_text("Path to bookmarks.html or Chromium Bookmarks JSON…"),
                                    );
                                    if pill_chip(ui, "Import File", p, false).clicked() && !self.import_file_path.trim().is_empty() {
                                        let path_str = self.import_file_path.trim().to_string();
                                        if let (Some(store), Ok(txt)) = (&self.storage, std::fs::read_to_string(&path_str)) {
                                            let res = if txt.trim_start().starts_with('{') {
                                                import_chromium_bookmarks_json(store, &txt)
                                            } else {
                                                import_netscape_bookmarks_html(store, &txt)
                                            };
                                            match res {
                                                Ok(n) => copied_toast = Some(format!("Imported {n} bookmarks from file")),
                                                Err(e) => copied_toast = Some(format!("Import failed: {e}")),
                                            }
                                        } else {
                                            copied_toast = Some("Could not read import file path".into());
                                        }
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
            self.persist_session();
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
        // One-time Windows 11 native desktop initialization (#121, #122, #124, #130, #138)
        if !self.win32_initialized {
            if let Some(hwnd) = self.main_hwnd {
                self.win32_initialized = true;
                win32_desktop::install_snap_layout_hook(hwnd);
                if !self.is_detached_window {
                    if let Some(wp) = &self.settings.window_placement {
                        win32_desktop::restore_window_placement(hwnd, wp);
                    }
                }
                if self.settings.window_opacity_percent < 100 {
                    win32_desktop::set_window_opacity(hwnd, self.settings.window_opacity_percent);
                }
                if self.settings.tray_keep_alive {
                    win32_desktop::set_tray_icon(hwnd, true);
                }
                self.last_window_dpi = win32_desktop::get_window_dpi(hwnd);
            }
        }
        // #138 Dynamic Per-Monitor DPI & Physical Per-Inch (PPI) Text Scaling
        if let Some(hwnd) = self.main_hwnd {
            let cur_dpi = win32_desktop::get_window_dpi(hwnd);
            let native_ppp = ctx.native_pixels_per_point().unwrap_or(1.0);
            let (target_zoom, ppi) = win32_desktop::compute_dynamic_ui_scale(
                hwnd,
                native_ppp,
                self.settings.auto_ppi_scaling,
                self.settings.ui_scale_percent,
            );
            self.detected_screen_ppi = ppi;
            if cur_dpi != self.last_window_dpi || (target_zoom - self.last_applied_ui_zoom).abs() > 0.005 {
                self.last_window_dpi = cur_dpi;
                self.last_applied_ui_zoom = target_zoom;
                ctx.set_zoom_factor(target_zoom);
                self.invalidate_webview_clip(400);
                ctx.request_repaint();
            }
            // #123 Global Win+Alt+Space Quick-Search Bar trigger
            let qs_cooldown_ok = self
                .last_quick_search_trigger
                .map(|t| t.elapsed().as_millis() >= 450)
                .unwrap_or(true);
            if qs_cooldown_ok && win32_desktop::poll_global_quick_search_chord() {
                self.last_quick_search_trigger = Some(Instant::now());
                win32_desktop::bring_window_to_front(hwnd);
                self.show_quick_search_bar = true;
                self.quick_search_query.clear();
                reclaim_keyboard_focus(hwnd);
            }
            if win32_desktop::take_tray_restore_request() {
                ctx.request_repaint();
            }
        }
        // #249 Vault Auto-Lock on Idle / Minimize
        let user_interacted = ctx.input(|i| {
            i.pointer.any_pressed() || !i.events.is_empty()
        });
        if user_interacted {
            self.last_user_activity = Instant::now();
        }
        let is_minimized = ctx.input(|i| i.viewport().minimized.unwrap_or(false));
        if self.vault_unlocked
            && self.settings.vault_auto_lock_minutes > 0
            && (is_minimized
                || self.last_user_activity.elapsed().as_secs()
                    >= (self.settings.vault_auto_lock_minutes as u64) * 60)
        {
            self.vault_unlocked = false;
        }
        // #41 Hard RAM Limiter & #46 Task Manager RAM Sparkline Sampling (every 1.5s)
        if self.last_perf_sample.elapsed().as_millis() >= 1500 {
            self.last_perf_sample = Instant::now();
            let cur_ram = get_process_memory_mb();
            self.ram_history_mb.push(cur_ram as f32);
            if self.ram_history_mb.len() > 48 {
                self.ram_history_mb.remove(0);
            }
            if self.settings.ram_limit_mb > 0 && cur_ram > self.settings.ram_limit_mb as f64 {
                self.hibernate_inactive_tabs();
            }
        }
        // #137 Live Windows Light/Dark System Theme Sync (polled every 2s)
        if self.settings.sync_windows_theme && self.last_theme_poll.elapsed().as_secs() >= 2 {
            self.last_theme_poll = Instant::now();
            if let Some(is_dark) = win32_desktop::is_windows_dark_theme() {
                let wanted = if is_dark {
                    ThemePreset::SamariumDark
                } else {
                    ThemePreset::SamariumLight
                };
                if self.settings.theme != wanted {
                    self.settings.theme = wanted;
                    apply_theme(ctx, wanted);
                }
            }
        }
        // #131 Drag-and-Drop Files / `.url` Shortcuts onto Window
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        for f in dropped {
            if let Some(path) = f.path {
                if let Some(u) = win32_desktop::resolve_dropped_path_to_url(&path) {
                    self.open_new_tab(u, false, ctx);
                }
            }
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
        self.frame_webview_slots.clear();
        self.poll_worker_and_mcp(ctx);
        self.ensure_favicons(ctx);
        self.handle_shortcuts(ctx);
        self.handle_mouse_gestures(ctx);
        self.handle_frameless_resize(ctx);
        self.render_stealth_top_bar(ctx);
        // Render left/right sidebar rail BEFORE top utility banners so banners never slide under the 52px rail
        self.render_left_sidebar(ctx);
        self.render_top_utility_banners(ctx);
        self.render_sidebar_web_panel(ctx);
        self.render_pip_controls_bar(ctx);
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
            &self.settings.ai_prompt_templates,
        ) {
            match action {
                RightPanelAction::SwitchAiProvider(prov) => {
                    self.settings.ai_provider = prov;
                    self.persist_settings(ctx);
                    self.show_toast(format!("Switched AI to {}", prov.name()));
                }
                RightPanelAction::AddPromptSkill { name, prompt } => {
                    self.settings.ai_prompt_templates.push(AiPromptTemplate { name: name.clone(), prompt });
                    self.persist_settings(ctx);
                    self.show_toast(format!("Saved AI Prompt Skill: {name}"));
                }
                RightPanelAction::JumpVideoTimestamp(secs) => {
                    let tid = self.tabs[self.active_tab].id;
                    self.webview_host.seek_video_to(tid, secs);
                    self.show_toast(format!("Jumped video to {:02}:{:02}", secs / 60, secs % 60));
                }
                RightPanelAction::SummarizeYoutubeTranscript => {
                    let prompt = "Summarize this YouTube video with key chapters and exact MM:SS timestamps so I can jump to each section.".to_string();
                    self.right_panel.ai_messages.push(AiMessage {
                        role: "You".into(),
                        text: "Summarize YouTube Transcript & Chapters".into(),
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
                    let tab = &self.tabs[self.active_tab];
                    let context_block = format!(
                        "YouTube Video Title: {}\nURL: {}\n\n{}",
                        tab.title,
                        tab.url,
                        tab.extracted_markdown()
                    );
                    let tx = self.tx.clone();
                    let egui_ctx = ctx.clone();
                    std::thread::spawn(move || {
                        let res = ask_ai(prov_kind, &key, &model, &base_url, &context_block, &prompt)
                            .map_err(|e| e.to_string());
                        let _ = tx.send(WorkerEvent::GeminiReply(res));
                        egui_ctx.request_repaint();
                    });
                }
                RightPanelAction::AskAi {
                    prompt,
                    all_tabs,
                    cited_mode,
                } => {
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
                    let context_block = if cited_mode {
                        let sources: Vec<(String, String, String)> = if all_tabs {
                            self.tabs
                                .iter()
                                .filter(|t| t.workspace_id == self.active_workspace_id)
                                .map(|t| (t.title.clone(), t.url.clone(), t.extracted_markdown()))
                                .collect()
                        } else {
                            let t = &self.tabs[self.active_tab];
                            vec![(t.title.clone(), t.url.clone(), t.extracted_markdown())]
                        };
                        media_ai_tools::build_cited_research_context(&sources)
                    } else if all_tabs {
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
        self.render_mru_switcher(ctx);
        self.render_sessions_modal(ctx);
        self.render_qr_modal(ctx);
        self.render_page_context_menu(ctx);
        self.render_omnibox_context_menu(ctx);
        self.render_dns_modal(ctx);
        self.render_redirect_popover(ctx);
        self.render_quick_search_bar(ctx);
        self.render_tls_cert_modal(ctx);
        self.render_media_hub(ctx);
        self.render_toast(ctx);

        // Sync all native WebView2 child surfaces (1..=4 split panes + optional sidebar web panel)
        let overlay_open = self.show_command_palette
            || self.show_mru_switcher
            || self.show_sessions_modal
            || self.show_qr_modal
            || self.show_quick_search_bar
            || self.show_media_hub
            || self.tls_cert_modal.is_some()
            || self.page_context_menu.is_some()
            || self.omnibox_context_menu.is_some()
            || self.dns_modal_result.is_some()
            || self.show_redirect_popover
            || self.show_site_popover
            || self.show_extensions_popover
            || self.show_mcp_popover
            || self.show_downloads_popover
            || self.show_screenshot_popover
            || self.show_suggestions
            || self.tab_context_menu.is_some();

        if !overlay_open && !self.frame_webview_slots.is_empty() {
            // Convert egui zoomed coordinates back to OS logical coordinates so WebView2 aligns
            // pixel-for-pixel at any dynamic PPI / UI zoom_factor!
            let ui_zoom = ctx.zoom_factor().max(0.5);
            let slots: Vec<WebViewSlot<'_>> = self
                .frame_webview_slots
                .iter()
                .map(|(tid, url, rect, zoom, container)| WebViewSlot {
                    tab_id: *tid,
                    url: url.as_str(),
                    rect: Rect::from_min_max(
                        Pos2::new(rect.min.x * ui_zoom, rect.min.y * ui_zoom),
                        Pos2::new(rect.max.x * ui_zoom, rect.max.y * ui_zoom),
                    ),
                    zoom_percent: *zoom,
                    container: container.as_deref(),
                })
                .collect();
            let (errors, views_changed) = self.webview_host.sync_visible_views(&slots, frame);
            for (failed_tid, err) in errors {
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == failed_tid) {
                    tab.use_webview2 = false;
                }
                self.show_toast(err);
            }
            if views_changed {
                self.invalidate_webview_clip(900);
            }
            let force_reclip = views_changed
                || self
                    .force_reclip_until
                    .is_some_and(|until| Instant::now() < until);
            if !force_reclip {
                self.force_reclip_until = None;
            } else {
                // Keep pumping frames while WebView2 spawns async child HWNDs so clipping & sidebar never freeze
                ctx.request_repaint_after(std::time::Duration::from_millis(33));
            }
            if let Some(hwnd) = self.main_hwnd {
                if views_changed && self.sidebar_hovered {
                    // Prevent a newly created/activated WebView2 from stealing focus & mouse while clicking sidebar tabs
                    reclaim_keyboard_focus(hwnd);
                }
                let extra_logical = if self.settings.sidebar_auto_collapse
                    && matches!(self.settings.tab_position, TabPosition::Left | TabPosition::Right)
                {
                    (self.sidebar_anim_w - 52.0).max(0.0)
                } else {
                    0.0
                };
                let clip_px = (extra_logical * ctx.pixels_per_point()).round() as i32;
                match self.settings.tab_position {
                    TabPosition::Left => {
                        if force_reclip || clip_px != self.last_wv_clip_px {
                            clip_child_webviews_left(hwnd, clip_px);
                            self.last_wv_clip_px = clip_px;
                            self.last_wv_clip_right_px = 0;
                        }
                    }
                    TabPosition::Right => {
                        if force_reclip || clip_px != self.last_wv_clip_right_px {
                            clip_child_webviews_right(hwnd, clip_px);
                            self.last_wv_clip_right_px = clip_px;
                            self.last_wv_clip_px = 0;
                        }
                    }
                    TabPosition::Top | TabPosition::Bottom => {
                        if force_reclip || self.last_wv_clip_px != 0 || self.last_wv_clip_right_px != 0 {
                            clip_child_webviews_left(hwnd, 0);
                            self.last_wv_clip_px = 0;
                            self.last_wv_clip_right_px = 0;
                        }
                    }
                }
            }
        } else {
            self.webview_host.hide_all();
            if self.last_wv_clip_px != 0 || self.last_wv_clip_right_px != 0 {
                if let Some(hwnd) = self.main_hwnd {
                    clip_child_webviews_left(hwnd, 0);
                }
                self.last_wv_clip_px = 0;
                self.last_wv_clip_right_px = 0;
            }
        }
    }

    fn on_exit(&mut self) {
        if let Some(hwnd) = self.main_hwnd {
            if !self.is_detached_window {
                if let Some(wp) = win32_desktop::capture_window_placement(hwnd) {
                    self.settings.window_placement = Some(wp);
                    if let Some(store) = &self.storage {
                        let _ = store.save_settings(&self.settings);
                    }
                }
            }
            win32_desktop::set_tray_icon(hwnd, false);
        }
        self.persist_session();
        if !self.is_detached_window {
            nav_tools::clear_crash_sentinel();
        }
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

fn parse_cli_launch_args() -> (bool, Option<String>, Option<String>) {
    let args: Vec<String> = std::env::args().collect();
    let detached = args.iter().any(|a| a == "--detached");
    let mut url: Option<String> = None;
    let mut container: Option<String> = None;
    for (i, a) in args.iter().enumerate() {
        if let Some(v) = a.strip_prefix("--url=") {
            url = Some(v.to_string());
        } else if a == "--url" {
            if let Some(next) = args.get(i + 1) {
                url = Some(next.clone());
            }
        } else if let Some(v) = a.strip_prefix("--container=") {
            container = Some(v.to_string());
        } else if a == "--container" {
            if let Some(next) = args.get(i + 1) {
                container = Some(next.clone());
            }
        } else if i > 0 && !a.starts_with("--") && url.is_none() {
            // #131 Support dropping files/URLs directly onto Samarium taskbar icon or exe
            let prev = args.get(i - 1).map(String::as_str).unwrap_or("");
            if !matches!(prev, "--url" | "--container" | "--cdp-port") {
                if a.starts_with("http://") || a.starts_with("https://") || a.starts_with("samarium://") {
                    url = Some(a.clone());
                } else {
                    let p = PathBuf::from(a);
                    if p.exists() {
                        url = win32_desktop::resolve_dropped_path_to_url(&p);
                    }
                }
            }
        }
    }
    (detached, url, container)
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
    let proxy = if settings.tor_proxy_enabled {
        "socks5://127.0.0.1:9050".to_string()
    } else {
        settings.profile_proxy.clone()
    };
    let autoplay_mode = match settings.autoplay_policy {
        AutoplayPolicy::Allow => "allow".to_string(),
        AutoplayPolicy::BlockAudio => "block_audio".to_string(),
        AutoplayPolicy::BlockAll => "block_all".to_string(),
    };
    PersonaConfig {
        profile_name: settings.active_profile.clone(),
        proxy,
        timezone: settings.profile_timezone.clone(),
        anti_fingerprinting: settings.anti_fingerprinting_enabled,
        fingerprint_seed: settings.fingerprint_seed,
        fp_randomized: settings.fp_randomized_mode,
        cdp_port: if cli_cdp_port > 0 {
            cli_cdp_port
        } else {
            settings.cdp_remote_debugging_port
        },
        block_webrtc_leak: settings.block_webrtc_leak,
        spoof_sec_ch_ua: settings.spoof_sec_ch_ua,
        block_battery_api: settings.block_battery_api,
        clipboard_prompt: settings.clipboard_permission_prompt,
        autoplay_mode,
        spoof_geo_enabled: settings.spoof_geo_enabled,
        spoof_geo_lat: settings.spoof_geo_lat,
        spoof_geo_lon: settings.spoof_geo_lon,
        custom_hosts: settings
            .custom_hosts_rules
            .iter()
            .map(|r| (r.domain.clone(), r.target_ip.clone()))
            .collect(),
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
