<div align="center">

<img src="assets/banner.png" alt="Samarium Browser — Precision Carbon Rust Desktop Browser" width="100%" />

<br />

[![Version](https://img.shields.io/badge/release-v2.0.0-0C0C0F?style=for-the-badge&logo=github&logoColor=white)](https://github.com/FaridBairamli/samarium-browser/releases/latest)
[![Rust](https://img.shields.io/badge/Rust-100%25-B7410E?style=for-the-badge&logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![Platform](https://img.shields.io/badge/Windows%2011%20%7C%20macOS%20%7C%20Linux-0078D4?style=for-the-badge&logo=windows&logoColor=white)](https://github.com/FaridBairamli/samarium-browser/releases)
[![MCP](https://img.shields.io/badge/Universal%20MCP-22%20Tools-22C55E?style=for-the-badge)](#universal-mcp-integration)
[![License](https://img.shields.io/badge/License-MIT-38BDF8?style=for-the-badge)](LICENSE)

[**Download v2.0.0**](https://github.com/FaridBairamli/samarium-browser/releases/latest) &nbsp;•&nbsp; [Why Samarium?](#why-samarium) &nbsp;•&nbsp; [Complete v2.0.0 Feature List](#complete-v200-feature-catalog-125-features) &nbsp;•&nbsp; [Architecture](#architecture) &nbsp;•&nbsp; [Universal MCP](#universal-mcp-integration) &nbsp;•&nbsp; [Headless CLI](#headless-cli-reader-mode) &nbsp;•&nbsp; [Build](#download--install)

</div>

---

## Overview

**Samarium Browser** is an open-source, keyboard-driven desktop browser built in pure Rust with a **Precision Carbon** minimal shell, aggressive low-memory engineering, deep Windows 11 native desktop integration, multi-layered privacy & ad blocking, live site restyling, and built-in AI & agentic MCP automation.

It combines a **spec-compliant pure-Rust web engine** (WHATWG `html5ever` HTML5 DOM, W3C `cssparser` CSS3 with `var()` custom properties and `@media` queries, `taffy` Flexbox & Grid layout, `boa_engine` JavaScript with watchdogs, `resvg` inline `<svg>` + `data:` URI rasterization, GPU `linear-gradient` / `box-shadow` rendering, opt-in `cosmic-text` shaping, and `wgpu` DirectX 12 rendering) with an instant **1-click Native WebView Dual-Mode** (`WebView2` on Windows, `WKWebView` on macOS, `WebKitGTK` on Linux) and an optional **`--features servo`** backend gate.

---

## Why Samarium?

| Capability | Typical Chromium Browser | Samarium Browser v2.0.0 |
| :--- | :--- | :--- |
| **Rendering Engine** | Heavy bundled Chromium per profile | **Dual-Mode:** Spec-compliant Pure-Rust DX12 engine (`html5ever` + `cssparser` + `taffy` + `resvg`) or shared native WebView (`wry`) + optional `--features servo` |
| **Memory & CPU Control** | Unbounded multi-process bloat | **Hard RAM & CPU limiters**, network bandwidth throttling, persistent disk cache, 30s eviction, and per-tab live RAM sparklines |
| **Tab & Workspace UX** | Single horizontal tab strip | **Zero-reflow sliding sidebar** (`Left`/`Right`/`Top`/`Bottom`), 2P/3P/`2×2` grid split-screen, Tab Islands, two-level stacks, tear-off windows, containers, & named sessions |
| **AdBlock & Customization** | Third-party extensions required | **3-layer `adblock-rust` + EasyList Shield**, live **Site Boosts**, uBlock-style **Element Zapper**, **Auto-Dark Mode**, & `samarium://themes` |
| **Privacy & Security** | Telemetry & weak defaults | **Isolated Personas**, `samarium://privacy` Fingerprint Audit, Tor quick-toggle, Windows Hello lock, HIBP breach checks, Cookie Jar editor, TLS Cert Inspector, & Panic Button |
| **AI & Agentic MCP** | External CDP hacks | **22-Tool Universal MCP** (HTTP + `--mcp-stdio [--slim] [--no-screenshots]`), Human-in-the-Loop approval banner, Cited Research Mode, YouTube transcript jumper, & headless `--fetch` CLI |

---

## Complete v2.0.0 Feature Catalog (125 Features)

### 1. Tab Ergonomics, Sidebar & Split-Screen UX (21)
1. **Background Tab on Middle-Click & `Ctrl+Click`** — Opens links silently in the background across both WebView2 and the pure-Rust engine.
2. **Mouse-Wheel Tab Switching** — Scroll the mouse wheel over the tab sidebar to cycle tabs rapidly.
3. **Visual `Ctrl+Tab` MRU Switcher** — Keyboard-driven most-recently-used tab switcher modal with live previews.
4. **Bulk Tab Cleanup Menu** — Right-click any tab for *Close Other Tabs*, *Close Tabs Above*, *Close Tabs Below*, and *Close Duplicate Tabs* (respecting pinned tabs & workspace boundaries).
5. **Auto Tab Grouping ("Tab Islands")** — Automatically clusters tabs from the same domain into visual islands.
6. **4-Pane Grid Split View (`2P` / `3P` / `2×2`)** — Tile 2, 3, or 4 live WebView2/Rust tabs simultaneously inside one window.
7. **"Open Link in Split-Screen"** — Open any link directly into an adjacent split pane from right-click menus, bookmarks, history, or `Alt+Shift+Click`.
8. **Persistent Sidebar Web Panels (`Alt+P`)** — Pin companion sites (chat, docs, music, notes) in a toggleable docked side web panel.
9. **Detached Tear-Off Tab Windows** — Tear any tab into a standalone window (`--detached --url --container`) via tab menu or drag-out.
10. **Multi-Account Window Containers** — Isolate cookies and sessions per container (`Personal`, `Work`, `Banking`, `Shopping`) with separate `WebContext` storage.
11. **Customizable Tab Bar Placement** — Switch tab bar orientation cleanly between **Left**, **Right**, **Top**, and **Bottom** (with Win32 WebView2 clipping on both left & right edges).
12. **Enhanced Picture-in-Picture Controls** — Docked bottom PiP control bar with playback, seek, mute, opacity, and return-to-tab actions.
13. **Named Saved Window Sessions (`Ctrl+Shift+M`)** — Save, browse, restore, and delete named multi-tab session snapshots in SQLite.
14. **Two-Level Tab Stacks in Sidebar** — Collapse and expand grouped domain stacks directly inside the sidebar rail.
15. **Rich Tab Hover Preview Cards** — Clamped hover cards inside `drawer_rect` showing title, URL, load time, memory/engine badge, and workspace without WebView2 clipping.
16. **Duplicate Tab with Scroll & History Clone** — Clones full back/forward history stack and restores the exact vertical scroll offset.
17. **Domain Auto-Pin Rules** — Automatically pin tabs matching user-configured domains on navigation.
18. **Tab Hibernation Exclusion List** — Protect music, messaging, or critical domains from automatic background suspension.
19. **Workspace Auto-Routing Rules** — Route specific domains automatically into designated workspaces.
20. **Per-Workspace Accent Theme & Icon** — Assign custom accent colors and icons to each workspace.
21. **Multi-Select Tabs (`Ctrl+Click` / `Shift+Click`)** — Select multiple tabs simultaneously for bulk close, pin, mute, hibernate, or workspace move.

### 2. Navigation, Omnibox, Gestures & WebView2 Core (20)
22. **Native Mouse Gestures** — Right-drag gestures (Back, Forward, Reload, New Tab, Close Tab, Top/Bottom) with a live visual trail HUD.
23. **Rocker Gestures** — Hold Right-Click + Left-Click to go Back, Left-Click + Right-Click to go Forward.
24. **Pure-Rust QR Code Generator** — Built-in ISO/IEC 18004 QR encoder (`GF(256)` Reed-Solomon ECC) to share the active URL to mobile instantly.
25. **WebView2 Download Manager Hook** — Intercepts native WebView2 downloads and pipes live progress/completion directly into `samarium://downloads` and the top-bar `↓` popover.
26. **Custom Right-Click Page Context Menu** — Seamless context menu with *Open in Split-Screen*, *Ask AI about selection*, *Copy Clean URL*, *Inspect*, and *Translate/Summarize*.
27. **Chrome / Brave / Edge Bookmark & History Importer** — 1-click auto-detected import of Chromium `Bookmarks` JSON, SQLite `History`, and Netscape HTML files.
28. **Crash Recovery & "Reopen Last Session" Prompt** — Sentinel-based crash detection offering 1-click restoration of all tabs from the previous session.
29. **Native PDF Export (`Print to PDF`)** — Export pages via native print-to-PDF or Samarium's pure-Rust PDF 1.4 generator.
30. **Full-Page Scrolling Screenshot** — Capture full scrollable page screenshots cleanly to `Pictures\Samarium\`.
31. **Custom Search Engine Manager (`samarium://settings/search`)** — Add, edit, remove, and set default custom search engines with `%s` templates.
32. **Custom Omnibox Keyword Aliases** — Trigger instant engine searches via short aliases (e.g. `gh rust`, `yt lofi`, `w quantum`).
33. **Clickable Breadcrumb URL Segments (`Ctrl+Shift+U`)** — Navigate up any URL path hierarchy with a single click.
34. **"Copy Clean URL" Button & Shortcut (`Ctrl+Shift+C`)** — Copies the current URL stripped of `utm_*`, `fbclid`, `gclid`, and tracking query parameters.
35. **Paste-and-Go / Paste-and-Search (`Ctrl+Shift+V`)** — One-step shortcut and omnibox context action.
36. **Multi-Engine Side-by-Side Search Compare (`cmp <query>`)** — Opens two search engines side-by-side in split-screen for instant comparison.
37. **Quick DNS / IP Lookup Command (`ip`, `dns <host>`)** — Built-in omnibox network diagnostics modal showing resolved IPs and DoH status.
38. **Internal `samarium://` & `/` Slash Autocomplete** — Autocomplete internal pages (`samarium://settings`, `privacy`, `themes`, `feeds`, `tasks`, `downloads`, etc.) directly from the omnibox.
39. **Smart Clipboard URL Banner** — Non-intrusive top banner offering 1-click navigation when a URL is copied to your clipboard.
40. **Redirect Chain Inspector (`↪N`)** — Inspect the full HTTP 301/302/307/308 redirect chain for the active tab.
41. **Domain Highlighting** — Highlights the registrable host while subtly dimming scheme, path, and query string when the omnibox is unfocused.

### 3. Windows 11 Native Desktop Integration (12)
42. **Per-Monitor Window Position & Maximize Memory** — Saves and restores exact window geometry clamped to the target monitor's work area.
43. **Windows 11 Snap Layouts Hover Support** — Native `WM_NCHITTEST` `HTMAXBUTTON` subclass hook so hovering the maximize button opens the Windows 11 Snap Layouts flyout.
44. **Global System-Wide Quick-Search Bar (`Win+Alt+Space`)** — Summon Samarium's Spotlight-style quick search from anywhere in Windows.
45. **System Tray Icon & Background Keep-Alive** — Minimize to the Windows notification area (`Shell_NotifyIconW`) for instant wake and background MCP availability.
46. **Windows Taskbar Jump List** — Generates quick-launch tasks (New Tab, Private Tab, Settings) for the taskbar icon.
47. **Fullscreen Edge-Reveal Top Bar (`F11`)** — True borderless fullscreen with automatic top-bar reveal when hovering the top screen edge.
48. **Window Opacity Slider (Dev Overlay Mode)** — Live `WS_EX_LAYERED` transparency (`35%–100%`) for pixel-comparing designs or referencing docs over an IDE.
49. **Drag-and-Drop Files / `.url` Shortcuts onto Taskbar Icon & Window** — Drop local HTML/images/PDFs or `.url` files onto Samarium or pass paths on launch.
50. **Windows Native Share Sheet Integration** — Share the active tab URL directly via Windows' native share flow.
51. **Live Windows Light/Dark System Theme Sync** — Automatically tracks `HKCU\...\AppsUseLightTheme` changes in real time.
52. **Dynamic Per-Monitor DPI Rescaling** — Tracks `GetDpiForWindow` across mixed-DPI multi-monitor setups for crisp scaling.
53. **Explorer "Open with Samarium" Context Menu** — Zero-UAC per-user registry toggle in Settings to open HTML/URL files from File Explorer.

### 4. History, Downloads & Storage Upgrades (13)
54. **Grouped History Timeline** — Switch between *Timeline*, *By Domain*, *By Hour*, and *By Session* views in `samarium://history`.
55. **History Activity Calendar Heatmap** — 12-week GitHub-style daily browsing activity heatmap.
56. **"Pause History" Timer** — Temporarily halt history recording for `15m`, `1h`, or `Until Restart`.
57. **Selective Delete History** — Purge visits selectively by time range (*Last Hour*, *24h*, *7d*) or by specific domain.
58. **Auto-Categorize Downloads into Subfolders** — Automatically routes downloaded files into `Documents/`, `Images/`, `Archives/`, `Installers/`, `Media/`, and `Code/`.
59. **Live Download Speed Sparkline & ETA** — Real-time throughput graph and estimated time remaining inside the Downloads UI.
60. **Download SHA-256 Checksum Verifier** — Pure-Rust `sha2` hash computation with instant paste-and-compare `[OK]` / `[×]` verification.
61. **Resumable Downloads (HTTP `Range`)** — Resume interrupted or partial downloads using HTTP `Range: bytes=N-` requests.
62. **Drag Completed Download Out of Popover** — Drag completed download cards straight out of Samarium's download UI.
63. **Windows Mark-of-the-Web (MOTW) Preservation** — Writes NTFS `Zone.Identifier` Alternate Data Streams (`ZoneId=3` + `ReferrerUrl` + `HostUrl`) for OS security compliance.
64. **Auto-Purge History Older Than `N` Days** — Configurable retention window automatically pruned on startup.
65. **Download Notification Sound Toggle** — Optional native Windows completion chime (`MessageBeep`).
66. **Reveal in Explorer & Copy File Path Buttons** — 1-click file manager reveal (`explorer /select`, `open -R`, `xdg-open`) and clipboard path copy.

### 5. Performance, Privacy, Security & Network Controls (26)
67. **Opera GX-Style Hard RAM & CPU Limiters** — Hard memory ceiling (`ram_limit_mb`) that auto-hibernates background tabs plus Win32 `SetPriorityClass` CPU throttling.
68. **Network Bandwidth Limiter / Throttle** — Streaming `bandwidth_limit_kbps` cap for testing slow connections or preserving bandwidth.
69. **Persistent Disk HTTP Cache** — On-disk HTTP response cache (`crates/engine-net/src/disk_cache.rs`) persisting across restarts.
70. **Per-Tab Live RAM & CPU Sparkline in Task Manager** — Live rolling process memory sparkline and per-tab engine/RAM controls in `samarium://tasks`.
71. **Built-In Tor / Onion Proxy Quick-Toggle** — 1-click SOCKS5 `127.0.0.1:9050` routing toggle for `.onion` and Tor browsing.
72. **Auto-Delete Cookies & Site Data on Close** — Automatically wipe site storage when closing tabs or exiting Samarium.
73. **Biometric / Windows Hello Lock for Private Tabs & Vault** — Native `UserConsentVerifier` verification gate protecting the password vault and private workspace.
74. **Per-Site Spoofed Referrer Policy** — Strip or spoof `Referer` headers per origin/global policy.
75. **Per-Site WebRTC IP Leak Guard** — Forces `RTCPeerConnection` `iceTransportPolicy: 'relay'` to prevent local/VPN IP leaks.
76. **Read-Only "Disposable" Sandbox Tab** — One-click ephemeral sandbox tabs that persist zero history, cache, or cookies.
77. **Password Breach Check & Built-In Password Generator** — Pure-Rust RFC 3174 SHA-1 Have I Been Pwned k-Anonymity check (only 5-char hash prefix sent) + cryptographic strong password generator.
78. **Built-In Fingerprint Audit Dashboard (`samarium://privacy`)** — Live Privacy Shield Score, active countermeasure matrix, and instant test controls.
79. **Per-Tab Randomized vs Deterministic Fingerprint Mode** — Choose between per-profile stable fingerprint seeds or fresh per-session randomization.
80. **User-Agent Client Hints (`Sec-CH-UA`) Consistency Spoofer** — Aligns `navigator.userAgentData` high-entropy hints with the active OS platform.
81. **Battery Status API Blocker** — Blocks `navigator.getBattery()` fingerprinting probes.
82. **Clipboard Read/Write Permission Prompt** — Intercepts page `navigator.clipboard` reads/writes with an explicit user confirmation guard.
83. **Per-Site Autoplay Policy** — Choose *Allow*, *Block Audio* (auto-mute), or *Block All* media autoplay.
84. **Live Camera / Mic / Screen-Share Active Indicator + Kill Switch** — Detects active `getUserMedia` / `getDisplayMedia` streams with a live top indicator and 1-click Kill Switch.
85. **Geolocation Spoofing** — Override `navigator.geolocation` with fixed latitude/longitude coordinates per profile.
86. **Per-Site Cookie Jar Viewer & Selective Editor** — Inspect and selectively delete individual site cookies inside `samarium://privacy`.
87. **Third-Party Storage Partitioning Status** — Enforces Chromium `--enable-features=ThirdPartyStoragePartitioning` and reports live partitioning status.
88. **Instant Panic Button (`Ctrl+Shift+P`)** — Instantly hides/wipes sensitive tabs, locks the vault, and opens a clean neutral page.
89. **Ephemeral "Burn After Closing" Site Rules** — Automatically purge cookies & storage whenever tabs matching configured domains are closed.
90. **Proxy Connectivity & Latency Tester** — Test configured HTTP/SOCKS5/Tor proxies with live round-trip latency reporting.
91. **Custom Local Hosts File / Domain Override Rules** — Map custom hostnames to IPs without editing Windows' system `hosts` file (`--host-resolver-rules`).
92. **Rich TLS Certificate Inspector Modal** — Live Windows `SslStream` X.509 handshake inspection showing subject, issuer, SANs, validity dates, and TLS protocol details.

### 6. Vault, Autofill & AdBlock / Styling / Customization (12)
93. **Zen / Arc-Style Live Site Boosts Restyler** — Author and toggle live per-domain custom CSS overlays injected instantly into WebView2 and Rust tabs.
94. **Interactive Element Zapper (uBlock Picker Mode)** — Hover and click any annoying banner, modal, or sidebar element on a webpage to permanently zap it via a saved Boost rule.
95. **Community Boosts / Themes Marketplace (`samarium://themes`)** — One-click installable Boost presets (GitHub Zen, YouTube Focus, Wikipedia Serif, HN Carbon, Reddit Compact).
96. **Auto-Dark Mode for Any Website** — Dynamic CSS inverter that turns bright sites dark while double-inverting `<img>`, `<video>`, and `<canvas>` to preserve natural colors.
97. **Toolbar & Top-Bar Layout Customizer** — Show or hide individual toolbar pills and buttons in Settings → Appearance.
98. **Custom New Tab Dashboard Widgets** — Toggleable UTC Clock, Shield Telemetry, Quick Bookmarks, and Recent History widgets on `samarium://newtab`.
99. **Encrypted Google Drive Sync for Custom CSS & User Scripts** — Syncs Site Boosts alongside bookmarks, notes, and user scripts via AES-256-GCM encryption.
100. **WebAuthn / Passkey Status & Support Badge** — Live WebAuthn / Windows Hello Passkey readiness indicator in Vault & Privacy views.
101. **Multiple Autofill Identities** — Save and 1-click autofill multiple personal/work contact profiles (name, email, phone, address).
102. **Password Health Dashboard** — Audits your Bitwarden/Samarium vault for weak, short, and reused passwords with an overall security score.
103. **Password Change History** — Tracks previous password rotations per credential inside SQLite (`vault_history`).
104. **Vault Auto-Lock on Idle / Sleep / Minimize** — Automatically re-locks the credential vault after inactivity or when minimizing Samarium.

### 7. Built-In AI, Agentic MCP & Productivity / Media Suite (11)
105. **Perplexity Comet-Style Cited Research Mode** — Ask questions in the AI sidebar with structured `[1]..[N]` inline source citations anchored to open tab content.
106. **YouTube Video Transcript Summarizer & Timestamp Jumper** — Extracts and summarizes YouTube transcripts with clickable `▶ MM:SS` chips that seek the live video player directly.
107. **Prompt Templates / Custom "Skills" in AI Sidebar** — Create, edit, and trigger reusable 1-click AI prompt skills directly in the side drawer.
108. **Token-Efficient AX-Tree Compressor (`flashbrowse` pattern)** — Compresses verbose accessibility snapshots into minimal, LLM-friendly interactive trees.
109. **New MCP Tools: `samarium_export_pdf` & `samarium_wait_network_idle`** — Expands Samarium's Universal MCP server to **22 tools**.
110. **MCP Permission Approval Banner (Human-in-the-Loop)** — Optional safety toggle in **Settings → AI & MCP** requiring explicit 1-click *Approve / Deny* before an AI agent runs sensitive actions (`click`, `type`, `eval_js`, `open_tab`).
111. **Live Agent Action Indicator & Highlight Overlay** — Displays a live emerald status banner when an MCP agent is active and flashes crisp target highlight rings around clicked/typed elements inside WebView2.
112. **Built-In RSS / Atom Feed Reader (`samarium://feeds`)** — Pure-Rust XML RSS 2.0 & Atom feed subscriber and reader directly inside the browser.
113. **Media Queue / "Playlist" Drawer** — Queue videos, podcasts, and articles from any tab for sequential playback.
114. **Global Media Control Hub** — Centralized top-bar modal listing every tab playing media with instant play/pause, mute, seek, and jump-to-tab controls.
115. **Offline Webpage Archiver (MHTML & Markdown)** — Save complete pages offline as single-file RFC 2557 `.mhtml` bundles or YAML-frontmatter `.md` notes.

### 8. Pure-Rust Engine (`engine-*`) & Cross-Platform Moonshots (10)
116. **W3C `cssparser 0.34` CSS3 Parser (`engine-css`)** — Replaced hand-rolled CSS tokenization with Servo's W3C spec-compliant `cssparser` crate.
117. **WHATWG `html5ever 0.29` HTML5 Parser (`engine-html`)** — Replaced hand-rolled HTML parsing with Servo's WHATWG spec-compliant `html5ever` via a zero-copy arena `TreeSink`.
118. **CSS Custom Properties (`--var` / `var()`)** — Full cascading custom property inheritance and `var(--name, fallback)` resolution inside `engine-css`.
119. **`@media (prefers-color-scheme)` & Responsive Breakpoints** — Live `MediaContext` evaluation for `(prefers-color-scheme: dark|light)`, `(min-width: ...)`, and `(max-width: ...)`.
120. **Rounded Corners, `box-shadow` & GPU CSS `linear-gradient(...)`** — Added `DisplayCommand::ShadowRect` and vertex-colored GPU `DisplayCommand::GradientRect` across `engine-css`, `engine-layout`, and `engine-render`.
121. **Inline `data:image/*` & `<svg>` Element Rendering** — Serializes inline `<svg>` subtrees into XML and decodes `data:` URIs + SVGs directly through `resvg`.
122. **Opt-In `cosmic-text` / HarfBuzz Font Shaping (`--features cosmic-text`)** — Feature-gated international text shaping and font fallback in `engine-render`.
123. **Headless CLI Reader Mode (`--fetch <URL> --dump markdown|text|ax|html`)** — Run Samarium directly from any terminal or AI pipeline to fetch and dump clean Markdown, plain text, compressed AX-trees, or raw HTML without launching a GUI window.
124. **Cross-Platform Linux & macOS Support via `wry`** — Clean `#[cfg]` target gating for Linux (`WebKitGTK`, Vulkan/GLES, `xdg-open`, DejaVu/Noto fonts) and macOS (`WKWebView`, Metal, `open -R`, SF/Menlo fonts) while keeping Windows pinned to DirectX 12 LowPower.
125. **Optional Servo Engine Backend (`--features servo`)** — Compile-time `--features servo` feature gate and `ServoBackend` surface adapter surfaced in **Settings → Performance**.

---

## Architecture

Samarium is organized as a clean **10-crate Cargo workspace**:

```mermaid
flowchart TB
    subgraph UI["Desktop Shell"]
        APP["browser-app<br/>(Frameless Win11 Shell • Stealth Carbon UI • Sidebar • Win32 Desktop • DevTools)"]
    end

    subgraph DUAL["Multi-Engine Rendering"]
        WV2["Native WebView Host (wry)<br/>(WebView2 / WKWebView / WebKitGTK • 3-Layer Shield)"]
        RUST["Pure-Rust Engine Pipeline<br/>(wgpu DX12 / Metal / Vulkan • Low-RAM)"]
        SERVO["Optional Servo Adapter<br/>(--features servo)"]
    end

    subgraph ENGINE["Custom Rust Engine Crates"]
        NET["engine-net<br/>(Schannel TLS • Disk Cache • DoH • adblock-rust • SSRF)"]
        HTML["engine-html<br/>(html5ever WHATWG Arena DOM • SVG XML)"]
        CSS["engine-css<br/>(cssparser W3C CSS3 • var() • @media)"]
        LAYOUT["engine-layout<br/>(taffy Flex/Grid • Shadows • Gradients • Forms)"]
        JS["engine-js<br/>(boa_engine 0.20 + Watchdog)"]
        RENDER["engine-render<br/>(wgpu Painter • resvg SVG • cosmic-text opt-in)"]
    end

    subgraph SERVICES["Storage, AI & Plugins"]
        STORAGE["browser-storage<br/>(SQLite • Vault History • Chromium Importer • AES-256-GCM Sync)"]
        AI["browser-ai<br/>(Multi-AI REST • 22-Tool Universal MCP Server)"]
        PLUGINS["browser-plugins<br/>(JSON Manifest Plugin Host)"]
    end

    APP --> WV2
    APP --> RUST
    APP --> SERVO
    RUST --> NET --> HTML --> CSS --> LAYOUT --> RENDER
    HTML --> JS --> RENDER
    APP --> STORAGE
    APP --> AI
    APP --> PLUGINS
```

| Crate | Responsibility |
| :--- | :--- |
| `engine-net` | Native TLS, IPv4 networking, persistent disk + 90s RAM HTTP cache, HTTP `Range` resumable downloads, bandwidth throttling, DoH, `adblock-rust` + EasyList subscriptions, SSRF guard, TLS cert inspector, proxy tester |
| `engine-html` | WHATWG `html5ever 0.29` arena DOM `TreeSink` (511-level guard), DOM-to-Markdown, interactive AX snapshot, inline `<svg>` XML serialization |
| `engine-css` | W3C `cssparser 0.34` parser, specificity cascade, CSS custom properties (`--var`/`var()`), `@media (prefers-color-scheme / min-width / max-width)`, `box-shadow`, `linear-gradient(...)`, Flexbox & Grid tracks |
| `engine-layout` | Block, inline word-wrapping, `taffy 0.7` Flexbox & CSS Grid, inline `<svg>`/`data:` images, shadows, gradients, and interactive HTML `<form>` / `<input>` / `<button>` |
| `engine-js` | Pure-Rust `boa_engine 0.20` JavaScript runtime with loop/recursion watchdogs and DOM/console/CSS-injection bindings |
| `engine-render` | DirectX 12 (`wgpu`) page painter, `resvg 0.45` SVG rasterizer, GPU vertex-colored gradients & shadows, opt-in `cosmic-text` shaping |
| `browser-storage` | SQLite history (timeline/heatmap/selective delete/auto-purge), bookmarks, named sessions, multi-profiles/personas, Chromium JSON/SQLite/HTML importer, Bitwarden vault + password change history, Site Boosts, AES-256-GCM Drive sync |
| `browser-ai` | Multi-AI REST client (Gemini, Claude, ChatGPT, Kimi, OpenAI-compatible) + hardened **22-tool Universal MCP server** (Streamable HTTP `127.0.0.1:47777/mcp` + `--mcp-stdio [--slim] [--no-screenshots]`) |
| `browser-plugins` | Custom JSON manifest plugin host (`inject_css`, `inject_js`, URL pattern matching) synced to both Rust & WebView2 |
| `browser-app` | Frameless desktop shell, cross-platform `wry` Dual-Mode, isolated profile personas, Win11 desktop integration, privacy/boosts/media suites, headless `--fetch` CLI, & `--features servo` gate |

---

## Universal MCP Integration

Samarium exposes a **hardened, stateful Model Context Protocol (MCP)** server over both **Streamable HTTP** (`http://127.0.0.1:47777/mcp`) and **Stdio** (`samarium.exe --mcp-stdio`, `--slim` for 9-tool mode, `--no-screenshots` for text-only token saving), with CSRF `Origin` checks, `1 MiB` body limits, optional constant-time Bearer token auth (`SAMARIUM_MCP_TOKEN`), live WebView2 target highlight rings, and an optional **Human-in-the-Loop Approval Banner**.

- **22 Tools Exposed:** `samarium_list_tabs`, `samarium_open_tab`, `samarium_navigate`, `samarium_switch_tab`, `samarium_snapshot` (compressed ARIA `[e1]`/`[e2]` refs), `samarium_markdown`, `samarium_get_page_content`, `samarium_get_page_links`, `samarium_eval_js`, `samarium_close_tab`, `samarium_screenshot` (base64 `image/png`), `samarium_click`, `samarium_type`, `samarium_fill_form`, `samarium_press_key`, `samarium_select_option`, `samarium_wait_for`, `samarium_scroll`, `samarium_console_messages`, `samarium_network_requests`, `samarium_export_pdf`, `samarium_wait_network_idle`
- **In-App Quick Setup:** Click the green **`● MCP`** badge inside Samarium's address bar or open **Settings → AI & MCP** for 1-click copyable configs.

<details>
<summary><b>Claude Code</b></summary>

```powershell
claude mcp add --transport http samarium http://127.0.0.1:47777/mcp
```
</details>

<details>
<summary><b>OpenAI Codex CLI</b></summary>

```powershell
codex mcp add samarium -- "C:\Users\<You>\AppData\Local\Samarium\samarium.exe" --mcp-stdio
```
</details>

<details>
<summary><b>Cursor / Windsurf / Claude Desktop / Antigravity (<code>mcpServers</code> JSON)</b></summary>

```json
{
  "mcpServers": {
    "samarium": {
      "command": "C:\\Users\\<You>\\AppData\\Local\\Samarium\\samarium.exe",
      "args": ["--mcp-stdio"]
    }
  }
}
```
</details>

---

## Headless CLI Reader Mode

Use Samarium directly from scripts, terminals, or AI workflows without opening a window:

```powershell
# Fetch and dump clean Markdown (default)
samarium.exe --fetch https://example.com --dump markdown

# Dump plain text, compressed AX-tree, or raw HTML
samarium.exe --fetch https://example.com --dump text
samarium.exe --fetch https://example.com --dump ax
samarium.exe --fetch https://example.com --dump html
```

---

## Keyboard Shortcuts

| Shortcut | Action |
| :--- | :--- |
| `Ctrl+L` | Focus Address Bar (auto-selects URL) |
| `Ctrl+K` | Open Command Palette |
| `Win+Alt+Space` | Global System-Wide Quick-Search Bar |
| `Ctrl+Tab` | Visual MRU Tab Switcher |
| `Ctrl+T` / `Ctrl+W` | New Tab / Close Tab |
| `Ctrl+Shift+N` | New Private Tab |
| `Ctrl+Shift+M` | Named Saved Window Sessions |
| `Ctrl+\` | Toggle Split-Screen (`2P` / `3P` / `2×2`) |
| `Alt+P` | Toggle Persistent Sidebar Web Panel |
| `Ctrl+Shift+C` / `Ctrl+Shift+V` | Copy Clean URL / Paste-and-Go |
| `Ctrl+Shift+U` | Toggle Clickable URL Breadcrumb Bar |
| `Ctrl+Shift+P` | Instant Privacy Panic Button |
| `F11` | Borderless Fullscreen with Edge-Reveal Bar |
| `F12` / `Ctrl+Shift+I` | Toggle DevTools |
| `Alt+R` | Toggle Reader Mode |
| `Ctrl+Shift+S` | Capture Window Screenshot (`Pictures\Samarium\`) |
| `Ctrl+H` / `Ctrl+B` / `Ctrl+J` | History / Bookmarks / Downloads |
| `j` / `k` / `Shift+H` / `Shift+L` / `/` | Vim-style scroll, back/forward, and focus URL bar |

---

## Download & Install

### Prebuilt Windows Release (Recommended)
1. Download **`Samarium-Setup-2.0.0.exe`** (Windows installer with Default Apps registration, no admin required) or **`Samarium-2.0.0-win64.zip`** (portable archive) from the [Releases page](https://github.com/FaridBairamli/samarium-browser/releases/latest).
2. Run the setup executable directly, or extract the zip and launch **`samarium.exe`** (portable) or run **`Install-Samarium.ps1`**.

### Build from Source
Requires **Rust (stable)** on Windows 10/11 (WebView2 pre-installed on Windows 11), macOS (`WKWebView`), or Linux (`WebKitGTK`).

```powershell
# Run in development mode
cargo run -p browser-app

# Build optimized release binary
cargo build --release -p browser-app

# Optional compile-time features
cargo build --release -p browser-app --features cosmic-text
cargo build --release -p browser-app --features servo

# Run all workspace unit tests (38+ tests, 0 warnings)
cargo test --workspace

# Install locally on Windows with Desktop & Start Menu shortcuts
powershell -ExecutionPolicy Bypass -File .\installer\Install-Samarium.ps1
```

---

## Contributing & License

- Contributions, bug reports, and feature ideas are welcome! Please read [CONTRIBUTING.md](CONTRIBUTING.md) before opening a pull request.
- Found an issue or have an idea? Open a [Bug Report](.github/ISSUE_TEMPLATE/bug_report.md) or [Feature Request](.github/ISSUE_TEMPLATE/feature_request.md).
- Released under the [MIT License](LICENSE).

<div align="center">
  <br />
  <sub><img src="assets/samarium.png" alt="Sm" width="16" height="16" align="absmiddle" /> &nbsp;Built with Rust &amp; DirectX 12 &nbsp;•&nbsp; <a href="WORKLOG.md">Engineering Changelog</a> &nbsp;•&nbsp; <a href="PROJECT_INDEX.md">Project Index</a></sub>
</div>
