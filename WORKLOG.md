# Aether Browser — Engineering Worklog

A chronological log of everything built, fixed, tested, and verified for **Aether** (pure-Rust desktop browser for Windows).

---

## Session 1 — Phase 1 (v0.1 MVP) & Phase 2 (Power-User + Privacy)

### [2026-12-16 19:55] Phase 1: Workspace & Core Custom Engine
* **What:** Scaffolded a 7-crate Rust workspace (`engine-net`, `engine-html`, `engine-css`, `engine-layout`, `engine-render`, `browser-storage`, `browser-app`) with a custom HTML5 arena DOM parser, CSS specificity/cascade engine, block/inline/flex layout engine, GPU `wgpu` renderer, SQLite storage, and frameless Windows shell.
* **Where:** `Cargo.toml`, `crates/engine-net/`, `crates/engine-html/`, `crates/engine-css/`, `crates/engine-layout/`, `crates/engine-render/`, `crates/browser-storage/`, `crates/browser-app/`.
* **Why:** Establish a 100% pure-Rust, low-RAM custom web engine and Windows desktop browser foundation.

### [2026-12-17 00:24] Build Cache Relocation (Google Drive Lock Fix)
* **What:** Added `.cargo/config.toml` redirecting Cargo `target-dir` to `C:/Users/Farid/AppData/Local/aether-target`.
* **Where:** `.cargo/config.toml`.
* **Why:** Google Drive's virtual filesystem (`G:\My Drive`) returned `Access is denied (os error 5)` when Cargo hardlinked `.exe` files and slowed full builds to 19 minutes; moving `target-dir` to local SSD cut full builds to ~51 seconds.

### [2026-12-17 00:27] DirectX 12 GPU Backend Fix
* **What:** Enabled `wgpu` `dx12` feature and pinned `wgpu` to `Backends::DX12` on Windows.
* **Where:** `crates/browser-app/Cargo.toml`, `crates/browser-app/src/main.rs`.
* **Why:** Default Vulkan adapter enumeration crashed with `STATUS_ACCESS_VIOLATION (0xc0000005)` due to a Windows Vulkan ICD layer; native DirectX 12 eliminated the crash cleanly.

### [2026-12-17 00:34] Windows Native TLS, IPv4 Binding & UI Overhaul
* **What:** Switched `reqwest` to `native-tls` (Windows Schannel + system proxy + HTTP/2), bound `HttpClient` to IPv4 (`0.0.0.0`), and overhauled the UI with native Windows `Segoe UI` / `Cascadia Mono` fonts, Arc/Zen-style rounded viewport, borderless icon pills, and quick-launch cards.
* **Where:** `Cargo.toml`, `crates/engine-net/src/lib.rs`, `crates/browser-app/src/main.rs`.
* **Why:** Resolved IPv6 blackholing timeouts on `google.com` and upgraded the visual polish from basic egui defaults to a modern Windows 11 desktop aesthetic.

### [2026-12-17 00:41] UTF-8 Raw Text Slicing Fix
* **What:** Replaced `&str` byte-offset slicing in `starts_with_ignore_ascii_case` and `consume_raw_text` with raw `&[u8]` comparisons and added a UTF-8 regression test.
* **Where:** `crates/engine-html/src/lib.rs`.
* **Why:** Multi-byte UTF-8 characters (`·`, `ı`, `ə`) inside `<script>`/`<style>` tags on real sites (Google, Wikipedia) caused worker thread panics.

### [2026-12-17 00:48] Phase 2: Workspaces, Split-Screen, Hibernation, Privacy & Themes
* **What:** Implemented native Ad/Tracker Blocker (`engine-net/src/adblock.rs`), DoH selector, Workspaces, Pinned Tabs, Tab Hibernation, Split-Screen tiled panes, Private/Incognito tabs, Per-Site Permissions popover, `Ctrl+K` Command Palette, Vim-style navigation, 5 Theme Presets (`theme.rs`), `<center>` alignment, and inline link spacing.
* **Where:** `crates/engine-net/`, `crates/browser-storage/`, `crates/engine-css/`, `crates/engine-layout/`, `crates/browser-app/src/theme.rs`, `crates/browser-app/src/main.rs`.
* **Why:** Deliver power-user productivity, RAM savings, and built-in privacy protections. Visually verified via live `1340x850` window capture (8/8 unit tests passing).

---

## Session 2 — Overnight Autonomous Run (Phase 3 & Phase 4)

### [2026-12-17 00:54] Interactive HTML Forms, Inputs & Buttons
* **What:** Added `InputBox` and `ButtonBox` display commands, `<form action="...">` ancestor lookup, live `egui::TextEdit` inputs (including password masking and Enter-to-submit), clickable submit buttons, and GET query URL serialization.
* **Where:** `crates/engine-layout/src/lib.rs`, `crates/engine-render/src/lib.rs`.
* **Why:** Visual audit of `google.com` showed the search input box and buttons weren't rendering; adding interactive forms lets users type and submit searches/forms directly inside the custom Rust engine.

### [2026-12-17 00:56] Phase 3: Embedded JavaScript Engine (`boa_engine`) & User Scripts
* **What:** Created `engine-js` crate powered by `boa_engine 0.20` with `console.log/warn/error`, `document.title/URL/bodyText/setTitle/injectCSS`, `window.location/navigate`, `aether.version`, and URL pattern matching (`matches_url_pattern`). Added 2 unit tests.
* **Where:** `Cargo.toml`, `crates/engine-js/Cargo.toml`, `crates/engine-js/src/lib.rs`.
* **Why:** Enable pure-Rust JavaScript execution for DevTools REPL, custom User Scripts, and plugins without embedding V8/Chromium.

### [2026-12-17 00:56] Phase 3 & 4 Storage: Profiles, Notes, Downloads, Bitwarden CSV Vault & AES-256-GCM Google Drive Sync
* **What:** Extended `browser-storage` with isolated multi-profile SQLite databases (`aether.db`, `aether_<profile>.db`), Side Notes / Web Clipper table, Custom User Scripts table, Downloads table, Bitwarden CSV importer + local vault table, and SHA-256 + AES-256-GCM encrypted sync bundle export/import (`G:\My Drive\AetherSync\aether_sync.enc`). Added round-trip encryption & CSV import unit test.
* **Where:** `crates/browser-storage/Cargo.toml`, `crates/browser-storage/src/lib.rs`, `crates/browser-storage/src/sync.rs`.
* **Why:** Provide secure, private, local-first data persistence with encrypted cross-device Google Drive sync and Bitwarden vault migration.

### [2026-12-17 00:57] Phase 4: Gemini AI Client & Antigravity Local MCP/HTTP Control Server
* **What:** Created `browser-ai` crate with IPv4-bound Gemini REST API client (`generativelanguage.googleapis.com`) and a lightweight local HTTP + MCP JSON-RPC 2.0 server (`127.0.0.1:47777`) exposing 7 MCP tools (`aether_list_tabs`, `aether_open_tab`, `aether_navigate`, `aether_get_page_content`, `aether_get_page_links`, `aether_eval_js`, `aether_close_tab`). Added MCP JSON-RPC unit test.
* **Where:** `crates/browser-ai/Cargo.toml`, `crates/browser-ai/src/lib.rs`.
* **Why:** Allow built-in Gemini page analysis in the sidebar and native remote browser control from Antigravity.

### [2026-12-17 00:57] Phase 4: Custom Plugin System
* **What:** Created `browser-plugins` crate loading JSON manifest plugins (`inject_css`, `inject_js`, `match_urls`, `permissions`, `enabled`) from `%APPDATA%\AetherBrowser\plugins\`, auto-seeding 2 starter plugins (`Page Word Counter` and `Dark Reader Lite`). Added unit test.
* **Where:** `crates/browser-plugins/Cargo.toml`, `crates/browser-plugins/src/lib.rs`.
* **Why:** Provide a lightweight, extensible custom plugin architecture in pure Rust.

### [2026-12-17 01:02] Full Phase 3 & 4 UI Integration in `browser-app`
* **What:** Created `panels.rs` and integrated DevTools drawer (`F12`: DOM Tree, JS Console REPL, Network Log, JSON Formatter, Responsive Viewport Resizer), Right Productivity drawer (Gemini AI chat/summarize, Side Notes & 1-click Web Clipper, Bitwarden Vault), Reader Mode (`Alt+R`), Window Screenshot tool (`Ctrl+Shift+S` -> `Pictures\Aether\`), Download Manager (`aether://downloads`), Plugins & User Scripts manager (`aether://plugins`), Profile Switcher, Google Drive Sync UI, live MCP indicator, and toast notifications.
* **Where:** `crates/browser-app/Cargo.toml`, `crates/browser-app/src/panels.rs`, `crates/browser-app/src/main.rs`.
* **Why:** Unify all Phase 3 and Phase 4 features into a clean, fast, keyboard-first desktop experience.

### [2026-12-17 01:05] Optimized Release Build & Windows Installer Package
* **What:** Built optimized release binary (`27.11 MB` standalone `aether.exe`), packaged `dist/Aether-0.3.0-win64/`, created Inno Setup script (`installer/aether.iss`), native PowerShell installer/uninstaller (`installer/Install-Aether.ps1`, `installer/Uninstall-Aether.ps1`), and `README.md`.
* **Where:** `installer/aether.iss`, `installer/Install-Aether.ps1`, `installer/Uninstall-Aether.ps1`, `dist/Aether-0.3.0-win64/`, `README.md`.
* **Why:** Deliver a ready-to-install Windows desktop distribution with Start Menu/Desktop shortcuts and Add/Remove Programs registration.

### [2026-12-17 01:07] Live Verification, Visual Audit & Bug Fixes
* **What:**
  1. Live-tested `http://127.0.0.1:47777` against the running release binary—caught a multi-packet TCP / `Expect: 100-continue` HTTP body-reading issue on `POST /mcp` and fixed `handle_connection` in `crates/browser-ai/src/lib.rs` to loop-read `Content-Length` bytes and send `100 Continue`.
  2. Visually inspected `1360x860` screenshot of live release `aether.exe` on `https://www.google.com/`—verified centered logo, interactive search input, buttons, MCP badge, Profile pill, and Gemini button; spotted missing color emoji glyph for `🧩` in bottom dock and replaced it with crisp `❖`.
  3. Re-ran `cargo test --workspace` (12/12 passing, 0 warnings), rebuilt release, updated `dist/Aether-0.3.0-win64/aether.exe`, and verified `GET /health`, `POST /mcp` (`tools/list` = 7 tools), and `tools/call` (`aether_list_tabs`) live against `PID 2452`.
* **Where:** `crates/browser-ai/src/lib.rs`, `crates/browser-app/src/main.rs`, `dist/Aether-0.3.0-win64/aether.exe`.
* **Why:** Ensure every subsystem is genuinely tested end-to-end and visually polished before completion.

### [2026-12-17 01:12] Live Omnibox Search Suggestions
* **What:** Added `fetch_search_suggestions` (OpenSearch JSON for Brave & Google Suggest) in `engine-net` and a debounced (180ms) floating omnibox dropdown below the address bar blending local History matches + live search suggestions with keyboard (`↑`/`↓`/`Enter`/`Esc`) and click navigation.
* **Where:** `crates/engine-net/Cargo.toml`, `crates/engine-net/src/lib.rs`, `crates/browser-app/src/main.rs`.
* **Why:** User requested live related search suggestions when typing in the address bar.

### [2026-12-17 01:28] WebView2 Dual-Mode (`🦀 Rust` ↔ `⚡ WebView2`)
* **What:** Integrated `wry 0.50` native Windows Edge WebView2 child surfaces (`crates/browser-app/src/webview_host.rs`) with a 1-click `🦀 Rust` ↔ `⚡ WebView2` toggle pill in the address bar, automatic WebView2 activation for heavy SPA/video domains (`youtube.com`, `gmail.com`, `discord.com`, `figma.com`, `github.com`, etc.), overlay-aware auto-hiding (so `Ctrl+K`, Omnibox Suggestions, and Popovers stay visible on top), and clean WebView2 cleanup on tab close/hibernate.
* **Where:** `Cargo.toml`, `crates/browser-storage/src/lib.rs`, `crates/browser-app/Cargo.toml`, `crates/browser-app/src/webview_host.rs`, `crates/browser-app/src/main.rs`.
* **Why:** Enable full YouTube video playback and complex modern web apps inside Aether while preserving our ultra-light pure-Rust custom engine for everyday sites. Visually verified live on `https://www.youtube.com` (`PID 2868`, `1360x860`).

### [2026-12-17 01:46] Performance Optimization Pass
* **What:**
  1. Added `[profile.release]` (`opt-level = 3`, `lto = "thin"`, `codegen-units = 1`, `strip = "symbols"`, `panic = "abort"`), shrinking the standalone release `aether.exe` by **34.5%** (`27.11 MB` → **`17.75 MB`**) even with `wry` WebView2 included.
  2. Cached the parsed User-Agent stylesheet once via `std::sync::OnceLock<Stylesheet>` in `engine-css` (eliminates re-parsing UA CSS on every navigation).
  3. Added a 90-second, 64-entry bounded in-memory HTTP text cache (`fetch_text_cached`), `tcp_nodelay(true)`, and 8-connection keep-alive pooling in `engine-net`.
  4. Parallelized external CSS fetching (all 4 concurrent via `std::thread::scope`) and background image loading (4 concurrent workers) in `browser-app`.
  5. Disabled DX12 validation layer overhead (`InstanceFlags::empty()`) and added a live `⚡ <ms>` page load speed indicator in the titlebar.
* **Where:** `Cargo.toml`, `crates/engine-css/src/lib.rs`, `crates/engine-net/src/lib.rs`, `crates/browser-app/src/main.rs`, `dist/Aether-0.3.0-win64/aether.exe`.
* **Why:** Reduce binary footprint, speed up cold start and multi-resource page loads, and make back/forward + stylesheet reuse instant. Verified: 12/12 unit tests passing, 0 warnings, `OPT_EXE_MB=17.75`, `PID=14760`, `MCP=ok`.

### [2026-12-17 09:22] Default WebView2, Compact Hover-Expand Sidebar & Fixed Context Menu
* **What:**
  1. Set **⚡ WebView2** as the default rendering engine (`default_engine_webview2: true`), while keeping the 1-click `⚡ WebView2` ↔ `🦀 Rust` toggle pill in the address bar and Settings.
  2. Added **Compact Favicon Rail (`56px`) with Hover-to-Expand (`238px`)** for the left tab sidebar (`sidebar_auto_collapse: true`), plus a lock-open toggle (`◧`) in the titlebar.
  3. Replaced egui's clipped tab context menu with a custom `164px` menu (`render_tab_context_menu`) clamped cleanly inside the `238px` sidebar so it never gets cut off by the WebView2 HWND.
* **Where:** `crates/browser-storage/src/lib.rs`, `crates/browser-app/src/main.rs`, `dist/Aether-0.3.0-win64/aether.exe`.
* **Why:** User requested WebView2 as default, compact favicon-only left sidebar expanding on hover, and fixing the clipped right-click tab context menu. Visually verified live (`PID 8700`, `1360x860`).

### [2026-12-17 09:31] RAM Footprint Reduction Pass
* **What:**
  1. Configured `wgpu` DX12 with `PowerPreference::LowPower`, `MemoryHints::MemoryUsage`, and `downlevel_webgl2_defaults`, and dropped the heavy `2.4 MB` `seguisym.ttf` font atlas (keeping lightweight `segoeui.ttf` + `consola.ttf`). Result: `aether.exe` main process RAM dropped from `~171–258 MB` down to **`128.3 MB`**.
  2. Upgraded `WebViewHost` to share a single `WebContext`, pass Chromium low-memory flags (`--process-per-site --renderer-process-limit=2 --enable-low-end-device-mode --disable-background-networking --disable-gpu-shader-disk-cache --js-flags=--max-old-space-size=256`), cap live WebView2 instances at 2, and auto-evict inactive WebView2 tabs after 30 seconds.
  3. Added a 1-click **`🧹 Free RAM`** button in the titlebar that hibernates inactive tabs, destroys background WebView2 processes, and trims Aether's Windows working set (`SetProcessWorkingSetSize`).
* **Where:** `crates/browser-app/src/webview_host.rs`, `crates/browser-app/src/theme.rs`, `crates/browser-app/src/main.rs`, `dist/Aether-0.3.0-win64/aether.exe`.
* **Why:** User reported `833 MB` total Task Manager usage (mostly from multiple background WebView2 renderers + DX12 staging pools). Verified live (`PID 4564`, `AETHER_RAM_MB=128.3`).

### [2026-12-17 10:10] UI Redesign: 3A Stealth Single-Bar Carbon
* **What:**
  1. Overhauled `AetherDark` in `theme.rs` to exact **Stealth Carbon** (`#09090B` pitch-black shell, `#141417` omnibox/tiles, `#27272A` 1px zinc hairlines, `#F4F4F5` monochrome highlight, `#10B981` emerald MCP dot).
  2. Merged the titlebar and address bar into a single **44px unified Stealth Top Bar** (`render_stealth_top_bar`) featuring the `Æ Aether` monogram, minimalist `‹ ›` chevrons, centered omnibox pill with inline `● MCP`, `<ms>`, `WebView2 / Rust`, and `◆ Gemini` micro-chips, and minimalist Windows controls.
  3. Redesigned the `52px` compact left rail with `34x34` rounded-square icon tiles, a razor-thin `2px` bright white active indicator bar, and stacked `+`, `⚙`, `👤` bottom icons (preserving hover-to-expand to `234px`).
* **Where:** `crates/browser-app/src/theme.rs`, `crates/browser-app/src/main.rs`, `dist/Aether-0.3.0-win64/aether.exe`.
* **Why:** User selected Nano Banana 3 mockup **3A (Stealth Single-Bar Carbon)**. Visually verified live on `https://github.com/FaridBairamli/aether-browser` (`PID 9704`, `1360x860`) and pushed to GitHub.

### [2026-12-17 10:34] Vector Window Controls, Real Website Favicons & URL Bar Select-All Fix
* **What:**
  1. Replaced Unicode font glyphs in `window_control_btn` (`crates/browser-app/src/theme.rs`) with pure `egui::Painter` vector lines & rectangles (`WinControlKind::Minimize`, `Maximize(bool)`, `Close`), eliminating missing-glyph `□` boxes.
  2. Added an async per-domain favicon fetcher & GPU texture cache (`favicons` + `ensure_favicons` in `crates/browser-app/src/main.rs`) fetching crisp 64px site favicons (`google.com/s2/favicons` with `/favicon.ico` fallback) and rendering real website logos in both the compact `52px` rail and expanded `234px` sidebar.
  3. Removed the full-bar `titlebar_drag` overlay that was intercepting URL bar clicks, replaced it with non-overlapping left/right drag spacers, and added auto-select-all (`CCursorRange` `0..len`, like `Ctrl+A`) when clicking/focusing the URL bar.
* **Where:** `crates/browser-app/src/theme.rs`, `crates/browser-app/src/main.rs`, `dist/Aether-0.3.0-win64/aether.exe`.
* **Why:** User reported missing close/maximize glyphs, monogram letters instead of real site favicons, and intermittent URL bar clicks. Visually verified live (`PID 6384`, `1360x860`).

### [2026-12-17 10:44] Win32 Focus Reclamation, Native Drag/Snap & Animated Zero-Reflow Sliding Sidebar
* **What:**
  1. Added `crates/browser-app/src/win32_utils.rs` providing native Win32 `SetFocus`, `WM_NCLBUTTONDOWN(HTCAPTION)` titlebar dragging (enabling native Aero Snap on screen edges), `MonitorFromWindow` + `SetWindowPos` snapping for `Win + Left/Right/Up/Down`, and `EnumChildWindows` + `CreateRectRgn` + `SetWindowRgn` left-edge clipping for child WebView2 HWNDs.
  2. Reclaimed Win32 keyboard focus from child WebView2 whenever clicking in Aether's chrome or focusing the URL bar / `Ctrl+K`, fixing inability to type in the omnibox after interacting with a WebView2 page.
  3. Made the `52px` left favicon rail stay fixed in layout (zero website resize/reflow) while rendering the expanded `234px` sidebar as a smooth `160ms` animated sliding overlay (`egui::Area`), smoothly clipping WebView2's left edge underneath without reflowing the page.
* **Where:** `crates/browser-app/Cargo.toml`, `crates/browser-app/src/win32_utils.rs`, `crates/browser-app/src/main.rs`, `dist/Aether-0.3.0-win64/aether.exe`.
* **Why:** User reported inability to drag/snap the frameless window, inability to type in the URL bar after focusing WebView2, and wanted a smooth animated sliding overlay sidebar that doesn't resize the webpage. Verified live (`PID 12728`, `MCP=ok`).

### [2026-12-17 11:06] Release v0.4.0 — Official Aether App Icon & Vector UI Icons
* **What:**
  1. Processed user's Stealth Rust-Forged Wing logo into a transparent 256×256 squircle PNG (`assets/aether.png`) and multi-size Windows icon (`assets/aether.ico` — 16/32/48/256px).
  2. Embedded `assets/aether.ico` directly into `aether.exe` via `crates/browser-app/build.rs` (`winresource`), loaded `assets/aether.png` into `ViewportBuilder::with_icon(...)` for the Windows taskbar/window icon, and rendered the real Aether logo in the top-left titlebar.
  3. Replaced missing-glyph `□` boxes in the omnibox suggestions dropdown and Gemini chip with pure `egui::Painter` vector shapes (`paint_search_icon`, `paint_clock_icon`, `gemini_chip` 4-point sparkle).
  4. Bumped workspace & installer version to **`0.4.0`**, preserved `dist/Aether-0.3.0-win64/`, packaged `dist/Aether-0.4.0-win64/` (`17.92 MB` exe) and `dist/Aether-0.4.0-win64.zip` (`8.09 MB`), tagged `v0.3.0` + `v0.4.0`, and published GitHub Release `v0.4.0`.
* **Where:** `assets/aether.png`, `assets/aether.ico`, `Cargo.toml`, `crates/browser-app/Cargo.toml`, `crates/browser-app/build.rs`, `crates/browser-app/src/theme.rs`, `crates/browser-app/src/panels.rs`, `crates/browser-app/src/main.rs`, `installer/aether.iss`, `installer/Install-Aether.ps1`.
* **Why:** User provided the official Aether logo, reported `□` missing-glyph boxes in search suggestions & Gemini chip, and requested versioned releases preserving older versions. Visually verified live (`PID 12352`, `1360x860`).

### [2026-12-17 11:20] Sidebar Layout Ergonomics (New Tab Below Tabs, Workspaces at Bottom)
* **What:**
  1. Moved the `+ New Tab (Ctrl+T)` button directly below the last open tab inside the scrollable tab list.
  2. Moved the Workspaces strip (`Personal`, `Work`, `+`) to the bottom of the expanded sidebar, right above the bottom quick dock.
  3. Replaced the 3 missing-glyph `□` icons in the bottom dock (`❖`, `✎`, `⬒`) with crisp Segoe-safe icons (`↓`, `P`, `N`, `≡`), and added real favicon rendering to Pinned Tabs as well.
* **Where:** `crates/browser-app/src/main.rs`, `dist/Aether-0.4.0-win64/aether.exe`.
* **Why:** User annotated a sidebar layout sketch requesting `+ New Tab` below open tabs and `Personal`/`Work` workspaces docked at the bottom.

---

## 2026-12-17 — v0.4.1: Inline URL Autocomplete & Omnibox Selection Fix

- **What:**
  1. **Inline URL Autocomplete (History & Bookmarks):** Added `inline_autocomplete: Option<(String, String)>` and `rebuild_omnibox_state()` in `crates/browser-app/src/main.rs`. Typing a prefix (e.g., `yo`) now renders the muted ghost completion suffix (`utube.com`) directly inline inside the address bar. Pressing `Enter` navigates directly to the previewed URL (`https://www.youtube.com`); pressing `Tab` accepts the completion into the input box.
  2. **Unified Omnibox Dropdown & Arrow-Key Selection Fix:** Introduced a single-source-of-truth `OmniboxItem` list (`self.omnibox_items`) combining top 3 matching history/bookmark entries with deduplicated live search suggestions. Fixed the bug where pressing `ArrowDown`/`ArrowUp` and `Enter` navigated to the uncompleted typed query or mismatched index instead of the highlighted suggestion.
  3. **Dynamic Version Reporting & Semantic Versioning (`v0.4.1`):** Bumped workspace version (`Cargo.toml`), Inno Setup (`installer/aether.iss`), and PowerShell installer (`installer/Install-Aether.ps1`) to `0.4.1`. Replaced hardcoded `"0.3.0"` strings in `crates/browser-ai/src/lib.rs` (`/health` and MCP `initialize`) with `env!("CARGO_PKG_VERSION")` so future bumps (`v0.4.1`, `v0.4.2`, `v0.5`) stay automatically in sync.
  4. **Versioned Release Archive:** Packaged `dist/Aether-0.4.1-win64/` and `dist/Aether-0.4.1-win64.zip` (`8.1 MB`) while preserving previous `0.3.0` and `0.4.0` releases.
- **Where:** `Cargo.toml`, `crates/browser-app/src/main.rs`, `crates/browser-ai/src/lib.rs`, `installer/aether.iss`, `installer/Install-Aether.ps1`, `dist/Aether-0.4.1-win64.zip`.
- **Why:** Provide Chrome/Arc-grade instant URL prediction from browsing history/bookmarks, ensure keyboard-driven suggestion selection always searches or opens the exact highlighted item, and maintain clean semantic versioning with full release history.
- **Verification:** `cargo test --workspace` (12/12 unit tests passing, 0 warnings), `cargo build --release -p browser-app` (47.79s), live app `/health` confirmed `{"browser":"Aether","mcp_endpoint":"/mcp","status":"ok","version":"0.4.1"}`.

---

## 2026-12-17 — v0.4.2: Locked-Height Tab Animations, Train-Track Bottom Dock & Pro GitHub README

- **What:**
  1. **Unified Locked-Height Tab Sidebar:** Merged the collapsed 52px rail and expanded 234px overlay into a single continuous `render_unified_sidebar()` widget tree driven by cubic-eased `anim_t` (`240ms`). Removed the `TABS` / `Sleep` header row and locked every tab tile to an identical `34px` height, `5px` spacing, and fixed favicon X/Y anchor (`x = +26px`) so hovering the left bar stretches tab cards cleanly rightward with zero vertical shift.
  2. **L-Curve "Train Track" Bottom Dock Animation:** Added `l_track_pos(s, x0, y0, r)` parameterizing a smooth vertical-to-horizontal 90° quarter-circle path (`r = 14px`). The 3 bottom rail icons (`+`, `⚙`, `👤`) glide sequentially along the exact same curved track from a vertical stack into a horizontal bottom dock (`+` → `⚙` → `👤`) while History (`🕒`), Bookmarks (`★`), Downloads (`↓`), and the Workspaces strip fade in alongside.
  3. **Professional GitHub README & Logo:** Redesigned `README.md` with the centered `assets/aether.png` logo, status badges, structured feature matrix, 10-crate architecture table, keyboard shortcuts table, and MCP integration guide.
  4. **Versioned Release (`v0.4.2`):** Bumped `Cargo.toml`, `installer/aether.iss`, and `installer/Install-Aether.ps1` to `0.4.2` and packaged `dist/Aether-0.4.2-win64.zip` while preserving `0.3.0`, `0.4.0`, and `0.4.1`.
- **Where:** `crates/browser-app/src/main.rs`, `README.md`, `Cargo.toml`, `installer/aether.iss`, `installer/Install-Aether.ps1`, `dist/Aether-0.4.2-win64.zip`.
- **Why:** Eliminate vertical tab jump on sidebar hover, give the bottom dock a fluid sequential L-curve railway transition, and present the GitHub repository professionally with the official logo.

---

## 2026-12-17 — v0.4.3: Universal MCP (Claude Code, Codex, Cursor, etc.) & Extensions Bar

- **What:**
  1. **Universal MCP Server (Streamable HTTP + Stdio Bridge):** Upgraded `crates/browser-ai/src/lib.rs` with full MCP spec compliance (`OPTIONS /mcp` CORS preflight, `GET /mcp` discovery, `Mcp-Session-Id` header, dynamic `protocolVersion` negotiation, silent `202 Accepted` handling for `notifications/*`, plus `ping`, `resources/list`, and `prompts/list`). Added `run_mcp_stdio_bridge(47777)` and wired `aether.exe --mcp-stdio` in `crates/browser-app/src/main.rs` so Claude Code, OpenAI Codex CLI, Cursor, Windsurf, Claude Desktop, Gemini CLI, and Antigravity can all connect over HTTP or stdio.
  2. **In-App Universal MCP Setup Popover:** Made the green `● MCP` badge inside the address bar clickable, opening a popover with 1-click Copy buttons for Claude Code, Codex CLI, and Cursor/Claude Desktop JSON configs.
  3. **Extensions Bar (Right of Search Bar):** Added a sleek Extensions Bar directly to the right of the omnibox pill showing compact colored badges for active extensions (click to toggle) plus a pure-vector Extensions menu button opening a live toggle popover + direct link to `aether://plugins`.
  4. **Docs & Release (`v0.4.3`):** Updated `README.md` with Universal MCP setup commands, bumped versions to `0.4.3`, and packaged `dist/Aether-0.4.3-win64.zip` while preserving `0.3.0`, `0.4.0`, `0.4.1`, and `0.4.2`.
- **Where:** `crates/browser-ai/src/lib.rs`, `crates/browser-app/src/main.rs`, `README.md`, `Cargo.toml`, `installer/aether.iss`, `installer/Install-Aether.ps1`, `dist/Aether-0.4.3-win64.zip`.
- **Why:** Let users connect any MCP-capable AI coding agent (Claude Code, Codex, Cursor, etc.) to Aether seamlessly and provide fast 1-click access to extensions right beside the search bar.

---

## 2026-12-17 — v0.4.4: Sidebar Spacing & Clamped Tooltips + AI Project Index & Skills

- **What:**
  1. **Workspaces Strip Elevation:** Raised the `Personal` / `Work` / `+` workspace strip (`dock_y - 74..dock_y - 34`) with clean vertical breathing room above the bottom dock pill and adjusted `tab_area_h` (`height - 144`) so workspace buttons never overlap the dock or tabs.
  2. **Sidebar-Clamped Bottom Dock Tooltips:** Replaced egui's unclipped `.on_hover_text()` on bottom dock icons with custom-painted tooltip pills clamped strictly within `[drawer_rect.min.x + 8, drawer_rect.max.x - 8]` directly above the hovered icon so WebView2 never cuts off tooltip text (e.g., `Bookmarks (Ctrl+B)`).
  3. **Project Index, Rules & Workspace Skills:** Added `AGENTS.md`, `GEMINI.md`, `PROJECT_INDEX.md`, and 4 auto-discovered workspace skills in `.agents/skills/` (`aether-build-release`, `aether-ui-development`, `aether-mcp-integration`, `aether-engine-debugging`) so any new conversation or AI coding agent immediately understands the entire project.
  4. **Versioned Release (`v0.4.4`):** Bumped workspace/installer/README versions to `0.4.4` and packaged `dist/Aether-0.4.4-win64.zip` while preserving `0.3.0`–`0.4.3`.
- **Where:** `crates/browser-app/src/main.rs`, `AGENTS.md`, `GEMINI.md`, `PROJECT_INDEX.md`, `.agents/skills/*/SKILL.md`, `Cargo.toml`, `README.md`, `installer/aether.iss`, `installer/Install-Aether.ps1`.
- **Why:** Eliminate bottom-dock overlap and WebView2 tooltip clipping, and make the repository self-documenting for instant onboarding in future AI sessions.

---

## 2026-12-17 — v0.4.5: 3-Layer WebView2 Ad & Tracker Blocker (160+ Domains, Cosmetic CSS & YouTube Auto-Skip)

- **What:**
  1. **Expanded Ad & Tracker Blocklist (`engine-net`):** Expanded `DEFAULT_BLOCKED_DOMAINS` in `crates/engine-net/src/adblock.rs` from ~45 to **160+ high-signal EasyList / EasyPrivacy / uBlock domains** (Google Ads/DoubleClick, Amazon Ads, Meta/TikTok/Snap/LinkedIn/Reddit trackers, Taboola, Outbrain, MGID, Revcontent, PropellerAds, PopAds, Adsterra, ExoClick, Criteo, PubMatic, Rubicon, OpenX, Ezoic, Mediavine, anti-adblock scripts) plus 22 ad URL path patterns.
  2. **3-Layer WebView2 AdBlock Shield (`webview_host.rs`):** Added real adblocking to WebView2 tabs (the default engine):
     - **Layer 1 (Rust Navigation & Popup Blocker):** `with_navigation_handler` and `with_new_window_req_handler` block ad redirects and pop-under windows before they open.
     - **Layer 2 (`document_start` JS Request Shield):** Intercepts `fetch`, `XMLHttpRequest`, `navigator.sendBeacon`, `window.open`, and dynamic `<script>`/`<iframe>`/`<img>` insertions against the 160+ domain/path blocklist before requests fire.
     - **Layer 3 (Cosmetic CSS + MutationObserver + YouTube Ad Auto-Skipper):** Hides AdSense/GPT/Taboola/Outbrain/banner/YouTube ad containers, removes static ad iframes, and auto-clicks skip / fast-forwards YouTube video ads.
  3. **Live Toggle Sync:** Wired `WebViewHost::new(settings.adblock_enabled)` and `webview_host.set_adblock_enabled(...)` in `persist_settings()` so toggling AdBlock in Settings or Command Palette updates all live WebView2 tabs immediately.
  4. **Versioned Release (`v0.4.5`):** Bumped versions to `0.4.5` and packaged `dist/Aether-0.4.5-win64.zip` while preserving `0.3.0`–`0.4.4`.
- **Where:** `crates/engine-net/src/adblock.rs`, `crates/browser-app/src/webview_host.rs`, `crates/browser-app/src/main.rs`, `Cargo.toml`, `README.md`, `installer/aether.iss`, `installer/Install-Aether.ps1`.
- **Why:** Previously `AdBlocker` only ran inside the custom pure-Rust engine, leaving WebView2 pages unprotected against ads, popups, and trackers.

---

## 2026-12-17 — Docs: Refreshed README & GitHub Repository About Metadata

- **What:** Refreshed `README.md` to highlight all features through `v0.4.5` (3-layer WebView2 + Rust AdBlocker, Extensions Bar, Universal MCP for Claude Code/Codex/Cursor/Antigravity, locked-height sidebar + train-track dock animations, and `PROJECT_INDEX.md` link), pushed to GitHub, and updated the GitHub repository About description and topics.
- **Where:** `README.md`, GitHub repository metadata (`FaridBairamli/aether-browser`).
- **Why:** Keep the public GitHub landing page, README, and repository metadata accurate and up to date with `v0.4.5`.

---

## 2026-12-17 — v0.4.6: Downloads & Settings Icons Moved Right of Search Bar

- **What:**
  1. **Top-Bar Downloads & Settings Pill:** Added a matching carbon pill directly to the right of the search bar & Extensions Bar containing **Downloads (`↓`)** (`aether://downloads`) and **Settings (`⚙`)** (`aether://settings`) with active highlight states and tooltips.
  2. **Streamlined Sidebar Bottom Dock:** Removed `⚙` and `↓` from the left sidebar bottom dock and balanced the remaining 4 icons (`+`, `★`, `👤`, `🕒`) along the L-curve train-track animation (`step = 42px`).
  3. **Versioned Release (`v0.4.6`):** Bumped workspace, installer, and README versions to `0.4.6` and packaged `dist/Aether-0.4.6-win64.zip` while preserving `0.3.0`–`0.4.5`.
- **Where:** `crates/browser-app/src/main.rs`, `Cargo.toml`, `README.md`, `installer/aether.iss`, `installer/Install-Aether.ps1`.
- **Why:** Place Downloads and Settings in immediate reach right beside the search bar and keep the sliding sidebar bottom dock uncluttered.

---

## 2026-12-17 — v0.5.0: Professional 7-Tab Settings Hub & Full Browser Configuration Suite

- **What:**
  1. **Expanded `BrowserSettings` (`browser-storage`):** Added standard modern browser preferences with backward-compatible serde defaults: `startup_mode` (`RestoreSession` / `NewTab` / `CustomHomepage`), `homepage_url`, `search_suggestions_enabled`, `download_dir`, `ask_where_to_save`, `preferred_language`, `show_extensions_bar`, `default_zoom_percent` (75–150%), `default_font_size` (12–20px), `smooth_scrolling`, `send_do_not_track`, and `https_only_mode`.
  2. **Tabbed Professional Settings Hub (`aether://settings`):** Replaced the single-column settings page with a 2-column, 7-category tabbed hub (`General`, `Appearance`, `Privacy & Security`, `Performance`, `AI & MCP`, `Sync & Profiles`, `Shortcuts & About`) featuring a live settings search bar, crisp 3A Stealth Carbon cards, working **Clear Browsing History** / **Clear Downloads** / **Free RAM Now** / **Copy Claude Code, Codex & Cursor MCP** / **Reset to Defaults** controls, and live wiring into downloads, search suggestions, and Extensions Bar visibility.
  3. **Milestone Release (`v0.5.0`):** Bumped workspace, installer, and README versions to `0.5.0` and packaged `dist/Aether-0.5.0-win64.zip` while preserving `0.3.0`–`0.4.6`.
- **Where:** `crates/browser-storage/src/lib.rs`, `crates/browser-app/src/main.rs`, `Cargo.toml`, `README.md`, `installer/aether.iss`, `installer/Install-Aether.ps1`.
- **Why:** Deliver a clean, categorized, professional browser settings experience covering every standard preference users expect in a desktop browser.

---

## 2026-12-17 — v0.5.1: High-Contrast Selection Text & Visible Widget Borders Fix

- **What:**
  1. **Luminance-Aware Selection Contrast (`theme.rs`):** Set `visuals.selection.stroke` dynamically from `p.accent` luminance (`#0C0C0F` near-black on bright accents like Carbon White/Catppuccin/Nord; pure white on dark accents), fixing low-contrast white-on-white text in selected `selectable_value` pills across Settings and internal pages.
  2. **Visible Input & Checkbox Borders (`theme.rs`):** Set `visuals.extreme_bg_color = p.sidebar_bg` and crisp `1px` `p.border` strokes on inactive/hovered/active widgets so checkboxes, sliders, and text inputs stand out cleanly against `p.surface` cards.
  3. **Versioned Release (`v0.5.1`):** Bumped workspace, installer, and README versions to `0.5.1` and packaged `dist/Aether-0.5.1-win64.zip` while preserving `0.3.0`–`0.5.0`.
- **Where:** `crates/browser-app/src/theme.rs`, `Cargo.toml`, `README.md`, `installer/aether.iss`, `installer/Install-Aether.ps1`.
- **Why:** Selected option pills in `aether://settings` rendered pale cyan text on a white accent fill, and unchecked checkboxes blended into the card background.

---

## 2026-12-18 — v1.0.0: Major Feature Release (19 New Features + Multi-AI + Visual MCP)

- **What:**
  1. **Tab Drag-and-Drop Reordering & Tab Groups (#1):** Live drag-to-reorder tabs in the left sidebar + right-click group assignment (`[Research]`).
  2. **Closed Tab History (#2):** `Ctrl+Shift+T` reopens recently closed tabs (up to 25-tab stack).
  3. **In-Page Find Bar (#3):** `Ctrl+F` top bar with live match counter (`window.__aetherFind`), Next/Prev, and `Esc` while keeping WebView2 visible.
  4. **Live Audio Indicator & 1-Click Mute (#4):** WebView2 IPC detects active playing `<video>`/`<audio>` and shows a clickable `🔊`/`🔇` toggle on the tab row and context menu.
  5. **Picture-in-Picture (#5):** Right-click tab → `Picture-in-Picture` invokes native video PiP.
  6. **Downloads Quick Popover (#6):** Clicking `↓` beside the search bar opens recent downloads with 1-click **Open** & **Folder** (`explorer /select,`).
  7. **Bitwarden Vault 1-Click Autofill (#8):** Matching saved logins show a **`Fill`** chip in the address bar that injects username & password into WebView2 login forms with SPA `input`/`change` events.
  8. **Per-Site Page Zoom (#9):** `Ctrl+`/`Ctrl-`/`Ctrl+0` saves per-domain zoom levels with an inline zoom reset chip in the address bar.
  9. **Tab Preview Hover Cards & Duplicate Tab (#10):** Sidebar-clamped hover preview card + Duplicate Tab in context menu.
  10. **Live Blocked-Ad Counter, Site Allowlist & Custom Rules (#11):** Real-time WebView2 IPC blocked count (`🛡 N`), 1-click "Pause AdBlock on site", and custom block domains in Settings.
  11. **Auto-Reject Cookie Consent Banners (#12):** Built-in `document_start` consent-banner rejector for OneTrust, Cookiebot, Didomi, Quantcast, Google, and generic reject buttons.
  12. **URL Tracking Parameter Stripper (#13):** `strip_tracking_params()` in `engine-net` removes `utm_*`, `fbclid`, `gclid`, `si`, `ref_*`, etc. on navigation (with unit test).
  13. **Screenshot Modes (#14):** `Ctrl+Shift+S` opens a 3-mode capture popover: Save Window PNG, Copy Window to Clipboard, and Open Screenshots Folder.
  14. **Task Manager (`aether://tasks`, `Shift+Esc`) (#15):** Displays live Aether shell RAM (`K32GetProcessMemoryInfo`), live WebView2 count, per-tab status/blocked ads, and 1-click Hibernate/Close.
  15. **Visual MCP Tools (#16):** Added `aether_screenshot`, `aether_click`, `aether_type`, and `aether_scroll` (11 total MCP tools across HTTP & `--mcp-stdio`).
  16. **Multi-AI Assistant + Multi-Tab Workspace Research (#18):** Switch between **Gemini, Claude, ChatGPT, Kimi, and Custom OpenAI-compatible** providers directly in the AI sidebar or Settings, with an "All Workspace Tabs" research toggle.
  17. **Built-in 1-Click Extension Store (#19):** 5 ready-to-install extensions in the Extensions popover (*Page Word Counter*, *Dark Reader Lite*, *SponsorBlock Lite*, *Focus Reading Width*, *Clean JSON & Code Contrast*).
  18. **Built-in GitHub Auto-Updater (#20):** Checks GitHub Releases on startup and surfaces an `↑ vX.Y.Z` update pill in the top bar.
- **Where:** `Cargo.toml`, `README.md`, `crates/engine-net/`, `crates/browser-storage/`, `crates/browser-plugins/`, `crates/browser-ai/`, `crates/browser-app/`.
- **Why:** Deliver the complete **Aether Browser v1.0.0** flagship desktop release.

---

## 2026-12-18 — v1.0.1: Live Visual QA Bug Fixes

- **What:** Fixed 4 real UI bugs caught during live click & screenshot QA of `v1.0.0`:
  1. Replaced missing-glyph `◆` (`□` box) with Segoe-safe `★` (Settings Appearance tab) and `⚙` (internal page address bar icon).
  2. Replaced white-on-white `aether://` sidebar tab badges in `theme.rs::site_badge` with distinct color-coded badges (`⚙` indigo Settings, `T` emerald Tasks, `P` amber Plugins, `🕒` sky History, `★` violet Bookmarks, `↓` cyan Downloads, `A` slate New Tab).
  3. Reordered `render_left_sidebar` before `render_find_bar` so `Ctrl+F`'s `"Find:"` label is never covered by the `52px` left rail.
  4. Added `.auto_shrink([false, false])` to `aether://tasks` `ScrollArea` to eliminate the mid-screen vertical scrollbar/border line on wide monitors.
- **Where:** `crates/browser-app/src/theme.rs`, `crates/browser-app/src/main.rs`, `Cargo.toml`, `README.md`, `installer/aether.iss`, `installer/Install-Aether.ps1`.
- **Why:** Polish every visual detail caught by real end-to-end screenshot inspection.

---

## Session — Rebrand to Samarium Browser (`Sm`, #62)

### [2026-12-18 12:35] Rebrand Aether → Samarium, Transparent Crystal Logo & Auto-Migration
* **What:** Rebranded the desktop browser, binary (`samarium.exe`), internal URL scheme (`samarium://`), themes (`SamariumDark`/`SamariumLight`), MCP server & tools (`samarium_*`), installers (`samarium.iss`, `Install-Samarium.ps1`, `Uninstall-Samarium.ps1`), docs (`README.md`, `PROJECT_INDEX.md`, `AGENTS.md`, `GEMINI.md`), and workspace skills from **Aether** to **Samarium**. Generated transparent cutout hexagon logo assets (`assets/samarium.png` 1024×1024 RGBA and multi-res `assets/samarium.ico` 16–256px).
* **Where:** `assets/samarium.{png,ico}`, `crates/browser-app/`, `crates/browser-ai/`, `crates/browser-storage/`, `crates/browser-plugins/`, `crates/engine-net/`, `crates/engine-html/`, `crates/engine-js/`, `installer/`, `.agents/skills/`, `README.md`, `PROJECT_INDEX.md`, `AGENTS.md`, `GEMINI.md`.
* **Why:** Avoid name collision with existing browsers named Aether. Added `migrate_legacy_aether_data()` in `browser-storage` (automatically copies `%APPDATA%\Aether\AetherBrowser` → `%APPDATA%\Samarium\SamariumBrowser` while skipping ephemeral caches, migrates `aether*.db` → `samarium*.db`, copies `G:\My Drive\AetherSync\aether_sync.enc` → `G:\My Drive\SamariumSync\samarium_sync.enc`, and preserves backward-compatible decryption, serde theme aliases, `aether://` URL rewriting, and `aether_*` MCP tool aliases). Also updated `aether-build-release/SKILL.md` so pushing to GitHub only happens on explicit user `"push"` command.
* **Verification:** Static cross-crate audit confirmed zero unintended `aether` references in Rust sources; live `cargo test` / `cargo build --release` pending Rust toolchain availability on this machine.

### [2026-12-18 15:16] Brave `adblock-rust` Integration, Minimize Button Fix & Live QA Pass
* **What:**
  1. Integrated Brave's external **`adblock` (`adblock-rust` v0.13.7)** engine into `crates/engine-net/src/adblock.rs` using EasyList/EasyPrivacy-syntax third-party rules + core CDN exception rules (`ytimg.com`, `ggpht.com`, `googlevideo.com`, `cdninstagram.com`, `fbcdn.net`, `githubassets.com`) and removed `yastatic.net` / `connect.facebook.net` from default blocking.
  2. Removed destructive substring cosmetic CSS selectors (`[id*="ad-container"]`, `[class*="ad-wrapper"]`, `[class*="ad-banner"]`, etc.) from `crates/browser-app/src/webview_host.rs` that had matched YouTube's `#masthead-container` and hidden YouTube's top search bar.
  3. Fixed top-bar right-side width reservation in `crates/browser-app/src/main.rs` (`right_reserved`) and added breathing space before the `— □ ×` Windows controls so the **Minimize (`—`)** button never crowds the utility pill and stays evenly spaced with Maximize and Close.
  4. Fixed two additional bugs caught during live interactive mouse/keyboard QA: (a) `open_new_tab` now respects `default_engine_webview2` instead of falling back to the basic Rust engine; (b) `show_suggestions` omnibox autocomplete dropdown now dismisses cleanly on `Esc`, `Ctrl+K` Command Palette, tab switches, and internal `samarium://` pages.
  5. Created the dedicated `.agents/skills/samarium-qa-tester/SKILL.md` QA Tester skill.
* **Where:** `crates/engine-net/Cargo.toml`, `crates/engine-net/src/adblock.rs`, `crates/browser-app/src/webview_host.rs`, `crates/browser-app/src/main.rs`, `.agents/skills/samarium-qa-tester/SKILL.md`.
* **Verification:** `cargo test --workspace` (13/13 passed, 0 warnings), `cargo build --release -p browser-app` (0 warnings), installed to `%LOCALAPPDATA%\Samarium`, and visually verified via live mouse/keyboard + `PrintWindow` captures across YouTube (top search bar intact), GitHub (`WebView2`), Sidebar Hover, Omnibox Autocomplete, Command Palette (`Ctrl+K`), Settings, and Task Manager (`166.2 MB` shell RAM).

### [2026-12-18 15:45] Release v1.1.0 — Samarium Browser Official Release
* **What:** Bumped workspace, Inno Setup script, PowerShell installer, and README badge to `v1.1.0`, packaged `dist/Samarium-1.1.0-win64/` and `dist/Samarium-1.1.0-win64.zip` (9.38 MB, preserving all older `dist/Aether-*` archives), tagged `v1.1.0`, pushed to GitHub, and published the `v1.1.0` GitHub Release.
* **Where:** `Cargo.toml`, `installer/samarium.iss`, `installer/Install-Samarium.ps1`, `README.md`, `dist/Samarium-1.1.0-win64*`, `WORKLOG.md`.
* **Verification:** `cargo test --workspace` (13/13 passed, 0 warnings), `cargo build --release -p browser-app` (0 warnings), live `/health` returned `{"browser":"Samarium","mcp_endpoint":"/mcp","status":"ok","version":"1.1.0"}`.

### [2026-12-19 01:54] Repository Polish & Open-Source Presentation
* **What:** Added root MIT `LICENSE` (matching `Cargo.toml`), `CONTRIBUTING.md`, GitHub Issue templates (`.github/ISSUE_TEMPLATE/bug_report.md`, `feature_request.md`), and a custom 1280×640 Precision Carbon hero banner (`assets/banner.png`). Upgraded `README.md` with the hero banner, MIT badge, *Why Samarium?* comparison table, Mermaid 10-crate architecture diagram, collapsible MCP config blocks, and Contributing/License footer. Fixed live GitHub About Website URL from `aether-browser/releases/latest` to `samarium-browser/releases/latest` and uploaded the social preview banner.
* **Where:** `LICENSE`, `CONTRIBUTING.md`, `.github/ISSUE_TEMPLATE/`, `assets/banner.png`, `README.md`, `WORKLOG.md`, and live GitHub repository settings.
* **Why:** Give `samarium-browser` a distinct, professional open-source presentation on GitHub with accurate rebranded links and complete community metadata.


### [2026-12-21 11:55] Professional Windows Setup `.exe`, WebView2 Color/Overlay/Viewport Fixes, WebView2 Extensions & Brave-Style Top Bar
* **What:**
  1. **Professional Inno Setup 6 Windows Installer (`Samarium-Setup-1.1.0.exe`):** Installed Inno Setup `6.7.3` and upgraded `installer/samarium.iss` with `samarium.ico` branding, MIT `LICENSE` page, `1.1.0.0` Windows file version metadata, `lzma2/ultra64` compression, clean running-process shutdown, Apps & Features uninstaller registration, and per-user Windows Default Apps registry integration (`HKCU\Software\Clients\StartMenuInternet\SamariumBrowser` for `http`, `https`, `.html`, `.htm`) requiring no Administrator privileges.
  2. **WebView2 Color Banding Fix:** Removed `--enable-low-end-device-mode` from `LOW_RAM_ARGS` in `crates/browser-app/src/webview_host.rs` (keeping `--process-per-site --renderer-process-limit=2 --disable-background-networking --disable-gpu-shader-disk-cache --js-flags=--max-old-space-size=256`). Removing low-end device mode restored full 32-bit gradient dithering and eliminated concentric color banding on dark radial gradients such as Gemini Web.
  3. **WebView2 Overlay & Unclipped Top-Bar Tooltips:** Added `self.tab_context_menu.is_some()` to `overlay_open` in `crates/browser-app/src/main.rs` so WebView2 hides cleanly behind open tab context menus. Replaced all `.on_hover_text(...)` popups in the unified `44px` top bar with an inline `topbar_hover_tip` pill painted strictly inside the top bar's right draggable spacer so WebView2 never clips hover tooltips on extensions or toolbar controls.
  4. **Full-Bleed Zero-Gap Viewport:** Changed `CentralPanel::default()` `inner_margin` to `Margin::ZERO` and removed single-pane outer border/corner-radius padding in `render_tab_pane` so webpages render 100% flush edge-to-edge against the left rail, top bar, right edge, and bottom window border (preserving `1px` borders and `8px` radius when split-screen is active).
  5. **WebView2 Plugin Injection & Gemini Prompt Queue Extension:** Wired `PluginHost` manifests into `WebViewHost` (`sync_plugins` + `build_webview_init_script` URL-matching CSS/JS injector) so Samarium extensions execute on WebView2 pages as well as the custom Rust engine. Added **Gemini Prompt Queue** (`samarium-gemini-queue`) to `PluginHost::builtin_catalog()` in `crates/browser-plugins/src/lib.rs`, injecting a collapsible Stealth Carbon floating queue widget on `*gemini.google.com*` that persists queued prompts in `localStorage`, monitors Gemini's generating/Stop state with stability debouncing, and auto-sends the next prompt when Gemini finishes.
  6. **Brave-Style Unified Top Bar Redesign:** Refactored `stealth_unified_bar` in `crates/browser-app/src/main.rs` to place compact Samarium emblem + flat Back (`‹`), Forward (`›`), Reload (`↻`) buttons on the far left, a Bookmark toggle (`★`/`☆`) beside a wider darker omnibox pill (`p.viewport_bg`) with internal `Samarium` badge and inline telemetry (`MCP`, `WebView2`/`Rust`, `ms`, `Fill`, `Zoom`), and a flat unboxed right-side toolbar (extension icons, Extensions `⊞`, Gemini AI `✦`, Downloads `↓`, Settings `⚙`, subtle dividers, and window controls `— □ ×`).
* **Where:** `installer/samarium.iss`, `crates/browser-app/src/webview_host.rs`, `crates/browser-app/src/main.rs`, `crates/browser-plugins/src/lib.rs`, `WORKLOG.md`.
* **Why:** Make Samarium Browser genuinely daily-driver ready as a default Windows browser with a professional `.exe` installer, crisp full-color full-bleed WebView2 rendering, zero tooltip/menu clipping, working WebView2 extensions (starting with Gemini Prompt Queue), and a clean Brave-inspired toolbar.

### [2026-12-21 12:13] Release v1.1.1 — Professional Windows Setup `.exe`, Brave-Style Top Bar & WebView2 Extensions
* **What:** Bumped workspace, Inno Setup script, PowerShell installer, and README badge to `v1.1.1`, packaged `dist/Samarium-Setup-1.1.1.exe` (8.74 MB Inno Setup 6 installer with per-user Windows Default Apps registration) and `dist/Samarium-1.1.1-win64.zip` (9.39 MB portable archive, preserving all older `dist/*` releases), tagged `v1.1.1`, pushed `main` and tag to GitHub, and published the `v1.1.1` GitHub Release.
* **Where:** `Cargo.toml`, `installer/samarium.iss`, `installer/Install-Samarium.ps1`, `README.md`, `dist/Samarium-Setup-1.1.1.exe`, `dist/Samarium-1.1.1-win64*`, `WORKLOG.md`.
* **Verification:** `cargo test --workspace` (13/13 passed, 0 warnings), `cargo build --release -p browser-app` (0 warnings), Inno Setup 6 compile succeeded cleanly.

### [2026-12-24 13:18] Phase A (Obscura-Inspired Architecture Upgrades) & Middle-Click Fixes
* **What:**
  1. **Middle-Click Ergonomics:** Added middle-click tab closing in the left sidebar (`main.rs`) and intercepted WebView2 `with_new_window_req_handler` + custom Rust engine `middle_clicked_link` so middle-clicked / `target="_blank"` links open as a new tab in the same window instead of spawning separate native popup windows.
  2. **MCP Server Security Hardening (`crates/browser-ai`):** Hardened `127.0.0.1:47777` against drive-by webpage CSRF by rejecting unallowlisted `Origin` headers (`403 Forbidden`), enforcing `Content-Type: application/json` on `POST /mcp`, capping request headers (`64 KiB`) and bodies (`1 MiB`, `413 Payload Too Large`), adding `15s` socket timeouts, and supporting optional constant-time `Authorization: Bearer <token>` via Settings or `SAMARIUM_MCP_TOKEN`.
  3. **Stateful 20-Tool Agent MCP + WebView2 RPC Bridge (`browser-ai`, `webview_host.rs`, `main.rs`):** Upgraded MCP from fire-and-forget to synchronous reply channels (`McpToolReply`), returning real JS evaluation results (with Promise settlement), direct base64 `image/png` MCP screenshot blocks, ARIA-style `samarium_snapshot` with numbered `[e1]`/`[e2]` element refs, `samarium_markdown`, `samarium_click`/`samarium_type`/`samarium_fill_form`/`samarium_press_key`/`samarium_select_option` (by ref or CSS selector), `samarium_wait_for`, `samarium_switch_tab`, `samarium_console_messages`, `samarium_network_requests`, optional `engine: "rust" | "webview2" | "auto"` per-tab routing, and `--mcp-stdio --slim` (9 core tools).
  4. **Stack-Safe DOM-to-Markdown & Live WebView2 Sync (`engine-html`, `webview_host.rs`, `main.rs`):** Added depth-bounded `Document::to_markdown()`, `Document::interactive_snapshot()`, and 511-level parser nesting cap in `engine-html`, plus iterative-fallback `window.__samariumToMarkdown` and periodic `page_summary` IPC syncing so the Multi-AI Sidebar, 1-Click Web Clipper, and MCP receive clean Markdown on both Rust and WebView2 tabs.
  5. **UA Leak Fix, SSRF / Private-Network Shield & JS Watchdog (`engine-net`, `engine-js`, `browser-storage`):** Replaced `Samarium/1.0 CustomRustEngine/1.0` with a standard Windows Chrome UA, added zero-dep `engine-net/src/ssrf.rs` (`is_forbidden_ip` + DNS-time `validate_public_url` covering loopback, RFC1918, `169.254.169.254`, CGNAT, and IPv4-in-IPv6 tunnels) wired to a Settings toggle, and added `boa_engine` `RuntimeLimits` loop/recursion watchdogs + `navigator`/`location` DOM bindings in `engine-js`.
* **Where:** `crates/engine-net/src/{ssrf.rs,lib.rs}`, `crates/engine-html/src/lib.rs`, `crates/engine-js/src/lib.rs`, `crates/engine-render/src/lib.rs`, `crates/browser-storage/src/lib.rs`, `crates/browser-ai/src/lib.rs`, `crates/browser-app/{Cargo.toml,src/webview_host.rs,src/main.rs}`, `TODO.md`, `.agents/skills/model-selection-gate/SKILL.md`.
* **Verification:** `cargo test --workspace` (18/18 passed, 0 warnings).

### [2026-12-24 13:40] Release v1.2.0 — Stateful 20-Tool Agent MCP, Security Hardening, DOM-to-Markdown & Middle-Click Fixes
* **What:** Bumped workspace, Inno Setup script, PowerShell installer, and README badge to `v1.2.0`, packaged `dist/Samarium-Setup-1.2.0.exe` and `dist/Samarium-1.2.0-win64.zip` (preserving all older `dist/*` releases), tagged `v1.2.0`, pushed `main` and tags to GitHub, and published the `v1.2.0` GitHub Release.
* **Where:** `Cargo.toml`, `Cargo.lock`, `installer/samarium.iss`, `installer/Install-Samarium.ps1`, `README.md`, `dist/Samarium-Setup-1.2.0.exe`, `dist/Samarium-1.2.0-win64*`, `WORKLOG.md`.
* **Verification:** `cargo test --workspace` (18/18 passed, 0 warnings), `cargo build --release -p browser-app` (0 warnings), live `/health` and CSRF `Origin` guard (`403 Forbidden`) verified.

### [2026-12-24 13:55] Phase B — Isolated Profile Personas, Anti-Fingerprinting Shield, EasyList Subscriptions, CDP Bridge & `taffy`/`resvg` Engine Upgrades
* **What:**
  1. **Isolated Profile Personas (`browser-storage`, `webview_host.rs`, `main.rs`):** Added per-profile isolated WebView2 `WebContext` storage directories (`webview2` / `webview2_<profile>`), per-profile HTTP/SOCKS5 proxy routing (for both WebView2 `--proxy-server` and `engine-net` `HttpClient::with_full_config`), and per-profile IANA timezone override (`Intl.DateTimeFormat().resolvedOptions().timeZone`), wired to `switch_profile()` and **Settings → Sync & Profiles**.
  2. **Toggleable Seeded Anti-Fingerprinting Shield (`webview_host.rs`):** Added `anti_fingerprinting_enabled` + `fingerprint_seed` (`0` = deterministic per-profile FNV-1a seed) injecting Mulberry32 deterministic canvas (`toDataURL`/`getImageData`), audio (`AudioBuffer.getChannelData`), `hardwareConcurrency`/`deviceMemory`, `navigator.webdriver = false`, and `[native code]` `toString` masking.
  3. **EasyList / EasyPrivacy Filter List Subscriptions (`engine-net/src/adblock.rs`, `main.rs`):** Added `AdBlocker::set_subscription_lists()` (capped at 60,000 rules for low RAM), local disk caching in `%APPDATA%\Samarium\SamariumBrowser\data\filter_lists\`, startup auto-loading, and a 1-click **"Refresh Filter Lists Now"** button in **Settings → Privacy & Security**.
  4. **Opt-In Playwright / Puppeteer CDP Bridge (`webview_host.rs`, `main.rs`):** Added `--cdp-port <port>` CLI flag and **Settings → AI & MCP** `CDP Remote Debugging Port` passing `--remote-debugging-port=<port>` to WebView2 with 1-click endpoint copy.
  5. **Custom Pure-Rust Engine Upgrades (`engine-css`, `engine-layout`, `engine-render`):** Added `Display::Grid`, `flex-wrap`, and `grid-template-columns` (`repeat()`, `fr`, `px`, `auto`) in `engine-css`; integrated pure-Rust **`taffy 0.7`** two-pass Flexbox & CSS Grid layout in `engine-layout`; integrated pure-Rust **`resvg/usvg 0.45`** SVG rasterization in `engine-render`.
* **Where:** `Cargo.toml`, `crates/browser-storage/src/lib.rs`, `crates/engine-net/src/{adblock.rs,lib.rs}`, `crates/engine-css/src/lib.rs`, `crates/engine-layout/{Cargo.toml,src/lib.rs}`, `crates/engine-render/{Cargo.toml,src/lib.rs}`, `crates/browser-app/src/{webview_host.rs,main.rs}`, `WORKLOG.md`.
* **Verification:** `cargo test --workspace` (20/20 passed, 0 warnings — including new CSS Grid `taffy`, SVG `resvg`, and EasyList subscription tests).

### [2026-12-24 14:07] Release v1.3.0 — Isolated Profile Personas, Anti-Fingerprinting, EasyList Subscriptions, CDP Bridge & `taffy`/`resvg`
* **What:** Updated `README.md` with all `v1.2.0` + `v1.3.0` features, bumped workspace/installer/README version to `1.3.0`, packaged `dist/Samarium-Setup-1.3.0.exe` and `dist/Samarium-1.3.0-win64.zip` (preserving all older `dist/*` releases), tagged `v1.3.0`, pushed `main` and tags to GitHub, and published the `v1.3.0` GitHub Release.
* **Where:** `Cargo.toml`, `Cargo.lock`, `installer/samarium.iss`, `installer/Install-Samarium.ps1`, `README.md`, `dist/Samarium-Setup-1.3.0.exe`, `dist/Samarium-1.3.0-win64*`, `WORKLOG.md`.
* **Verification:** `cargo test --workspace` (20/20 passed, 0 warnings), `cargo build --release -p browser-app` (0 warnings), Inno Setup 6 compile clean.

### [2026-12-24 14:40] UI Polish — Overlap-Proof Dynamic Top Bar, Vector Back/Forward Chevrons, Bigger MCP Hitbox & Sidebar Keep-Open on Tab Close
* **What:**
  1. **Dynamic Overlap-Proof Top Bar (`main.rs`):** Fixed underestimated `right_toolbar_w` (now accounts for `Gemini` chip, both dividers, Downloads, Settings, Extensions bar, `Frame` inner padding, and window controls), added dynamic per-chip `right_chips_w` calculation inside the omnibox (`MCP`, `WebView2`/`Rust`, `ms`, `Fill`, `Zoom`), and clipped the omnibox pill contents so chips can never overlap extension icons at any window width.
  2. **Symmetrical Pure-Vector Back/Forward Chevrons (`main.rs`):** Replaced misaligned Unicode `‹`/`›` text glyphs with exact geometric `egui::Painter` line segments centered on each button rect.
  3. **Larger `● MCP` Pill Hitbox (`main.rs`):** Upgraded the bare label to a `56×22` emerald-bordered pill button with hover state and full-area click target.
  4. **Sidebar Keep-Open & Next-Tab Selection on Close (`main.rs`):** Added `sidebar_keep_open_until` (750ms grace window after closing a tab from the sidebar so it stays expanded even if WebView2 briefly steals pointer hover during HWND swap), and ensured `close_tab()` cleanly selects the next tab (`idx.min(len - 1)`), syncs `active_workspace_id`, and wakes hibernated tabs.
* **Where:** `crates/browser-app/src/main.rs`, `WORKLOG.md`.
* **Verification:** `cargo test --workspace` (20/20 passed, 0 warnings).

### [2026-12-24 14:49] Release v1.3.1 — Top-Bar Overlap Fix, Vector Chevrons, Bigger MCP Hitbox & Sidebar Keep-Open
* **What:** Bumped version to `1.3.1`, packaged `dist/Samarium-Setup-1.3.1.exe` and `dist/Samarium-1.3.1-win64.zip` (preserving all older `dist/*` releases), tagged `v1.3.1`, pushed `main` and tags to GitHub, and published the `v1.3.1` GitHub Release.
* **Where:** `Cargo.toml`, `Cargo.lock`, `installer/samarium.iss`, `installer/Install-Samarium.ps1`, `README.md`, `dist/Samarium-Setup-1.3.1.exe`, `dist/Samarium-1.3.1-win64*`, `WORKLOG.md`.
* **Verification:** `cargo test --workspace` (20/20 passed, 0 warnings), `cargo build --release -p browser-app` (0 warnings), Inno Setup 6 compile clean.
