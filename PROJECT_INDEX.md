# Samarium Browser — Project Index

Quick reference map of every file, crate, subsystem, and runtime path in **Samarium Browser** (`g:\My Drive\Browser`).

## Repository Layout
```text
g:\My Drive\Browser\
├── AGENTS.md                       # Primary AI agent instructions & rules
├── GEMINI.md                       # Antigravity / Gemini workspace instructions
├── PROJECT_INDEX.md                # This file — complete codebase map
├── README.md                       # Public GitHub homepage (with centered logo)
├── WORKLOG.md                      # Chronological technical engineering changelog
├── Cargo.toml                      # 10-crate workspace definition & release profile
├── .agents/skills/                 # Auto-discovered workspace skills
│   ├── aether-build-release/       # Build, package, tag & GitHub Release runbook
│   ├── aether-ui-development/      # 3A Stealth Carbon UI & WebView2 rules
│   ├── aether-mcp-integration/     # Universal MCP HTTP & --mcp-stdio guide
│   └── aether-engine-debugging/    # Custom Rust engine & WebView2 debugging
├── assets/
│   ├── samarium.png                # Official 1024x1024 transparent app logo (embedded + README)
│   └── samarium.ico                # Multi-size Windows icon (embedded via build.rs)
├── installer/
│   ├── samarium.iss                # Inno Setup 6 Windows installer script
│   ├── Install-Samarium.ps1        # Native PowerShell installer (%LOCALAPPDATA%\Samarium)
│   └── Uninstall-Samarium.ps1      # Clean uninstaller
├── dist/                           # Preserved versioned release archives (0.3.0 .. latest)
└── crates/                         # 10-crate pure-Rust workspace
```

## Crate-by-Crate Map

| Crate | Entry File | Key Responsibilities & Symbols |
| :--- | :--- | :--- |
| `browser-app` | `crates/browser-app/src/main.rs` | Main `SamariumApp`, `--mcp-stdio` entry, `render_stealth_top_bar` (omnibox + inline autocomplete + Extensions bar + clickable MCP badge), `render_unified_sidebar` (locked-height tabs + `l_track_pos` train-track dock + clamped tooltips), `render_extensions_popover`, `render_mcp_popover`, `render_command_palette`. |
| `browser-app` | `crates/browser-app/src/webview_host.rs` | `WebViewHost` (`wry 0.50`), shared `WebContext`, low-RAM Chromium flags, max 2 live WebViews, 30s auto-eviction, `show_for_tab`, `hide_all`. |
| `browser-app` | `crates/browser-app/src/win32_utils.rs` | Native Win32 helpers: `reclaim_keyboard_focus` (`SetFocus`), `start_window_drag` (`WM_NCLBUTTONDOWN`), `clip_child_webviews_left` (`SetWindowRgn`), `trim_working_set`, `Win+Arrow` snap support. |
| `browser-app` | `crates/browser-app/src/theme.rs` | `ThemePreset` & `Palette` (Precision Carbon dark + 4 other themes), lightweight Windows font setup (`segoeui.ttf` + `consola.ttf`). |
| `browser-app` | `crates/browser-app/src/panels.rs` | Right productivity drawer (Gemini AI chat/summarize, Side Notes & Web Clipper, Bitwarden Vault) and DevTools drawer (`F12`: DOM, JS REPL, Network, JSON Formatter, Viewport Resizer). |
| `browser-app` | `crates/browser-app/build.rs` | Embeds `assets/samarium.ico` into `samarium.exe` via `winresource`. |
| `browser-ai` | `crates/browser-ai/src/lib.rs` | `ask_gemini` (IPv4 Gemini REST client), `start_control_server` (`127.0.0.1:47777`), `handle_mcp_jsonrpc_opt` (Streamable HTTP MCP), `run_mcp_stdio_bridge` (`--mcp-stdio`), `mcp_tools_list` (7 tools). |
| `browser-plugins` | `crates/browser-plugins/src/lib.rs` | `PluginHost`, `PluginManifest` (`inject_css`, `inject_js`, `match_urls`, `enabled`), auto-seeds `Page Word Counter` & `Dark Reader Lite`. |
| `browser-storage` | `crates/browser-storage/src/lib.rs` | `Storage` (SQLite), `BrowserSettings`, history, bookmarks, profiles, notes, user scripts, downloads, Bitwarden CSV vault. |
| `browser-storage` | `crates/browser-storage/src/sync.rs` | SHA-256 + AES-256-GCM encrypted Google Drive sync (`G:\My Drive\SamariumSync\samarium_sync.enc`, with legacy `AetherSync` auto-migration & decryption fallback). |
| `engine-net` | `crates/engine-net/src/lib.rs` | `HttpClient` (`native-tls` + IPv4 bind + 90s cache), `fetch_search_suggestions` (Brave/Google OpenSearch), `adblock.rs`. |
| `engine-html` | `crates/engine-html/src/lib.rs` | Arena-allocated HTML5 DOM parser with UTF-8 safe raw-text scanning (`&[u8]`). |
| `engine-css` | `crates/engine-css/src/lib.rs` | CSS selector cascade, `OnceLock`-cached UA stylesheet, computed styles. |
| `engine-layout` | `crates/engine-layout/src/lib.rs` | Block/inline/flex layout, images, interactive `<form>`/`<input>`/`<button>`. |
| `engine-js` | `crates/engine-js/src/lib.rs` | `JsRuntime` (`boa_engine 0.20`), DOM/console/CSS bindings, `matches_url_pattern`. |
| `engine-render` | `crates/engine-render/src/lib.rs` | `egui`/`wgpu` GPU page painter with interactive form inputs and hit-testing. |

## Runtime & Build Paths
- **Cargo target dir (local SSD):** `C:\Users\Farid\AppData\Local\aether-target\`
- **Installed binary:** `%LOCALAPPDATA%\Samarium\samarium.exe`
- **SQLite databases & plugins:** `%APPDATA%\Samarium\SamariumBrowser\data\` (auto-migrated from `AetherBrowser`)
- **Encrypted Google Drive sync:** `G:\My Drive\SamariumSync\samarium_sync.enc`
- **Screenshots:** `%USERPROFILE%\Pictures\Samarium\`
- **Local MCP Server:** `http://127.0.0.1:47777` (`/health`, `/mcp`, `/tabs`, `/page/text`, `/page/links`, `/open`, `/navigate`, `/eval`, `/close`, `/screenshot`)
- **GitHub Repository:** `https://github.com/FaridBairamli/samarium-browser`
