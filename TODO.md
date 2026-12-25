# Samarium Browser — Planned TODO Features

Saved from backlog review (`2026-12-24`) & updated after **Phase 1** (`2026-12-25`).

- [x] **Open middle-clicked links in the background (`#1`)** — Middle-click and `Ctrl+Click` open tabs silently in the background across WebView2 and the custom Rust engine.
- [ ] **Live WebView2 URL & Title sync** — Sync SPA route changes (YouTube, GitHub, Reddit, Gemini) and document `<title>` updates from WebView2 back to the omnibox and sidebar tab row. *(Basic periodic `page_summary` sync active; instant SPA history/title hooks slated for Phase 2.)*
- [x] **WebView2 Download Manager hook (`#32`)** — Real downloads started inside WebView2 are piped into `samarium://downloads` and the top-bar `↓` popover with completion status.
- [ ] **Bookmarks Bar (toggleable) + Middle-click bookmarks/history** — Optional slim bar under the top bar for instant access, with middle-click opening any bookmark or history item in a new tab.
- [x] **Tab cleanup & navigation ergonomics (`#2`, `#3`, `#4`, `#103`, `#114`)** — `"Close Other Tabs"` / `"Close Tabs Above/Below"` / `"Close Duplicates"` in tab right-click menu, mouse-wheel scrolling over the tab sidebar to switch tabs, visual `Ctrl+Tab` MRU switcher, full history/scroll tab duplicate, and `Ctrl+Click`/`Shift+Click` multi-select tabs.
- [x] **"Open link in Split-Screen" (`#12`, `#13`, `#33`)** — 2-pane / 3-pane / 4-pane (`2×2`) Grid Split View + `Alt+Shift+Click` / Bookmarks / History / Custom Right-Click Context Menu (`Ask AI about selection` & `Open Link in Split-Screen`).
- [x] **Chrome / Brave / Edge Bookmark & History Importer (`#34`)** — 1-click auto-detected Chromium JSON/History & Netscape HTML import in Settings → Sync & Profiles.

## Completed in Phase 2 (20/20 features)
- [x] `#22` Native Mouse Gestures, `#23` Rocker Gestures, `#30` Pure-Rust QR Code Generator, `#32` WebView2 Download Hook, `#33` Custom Page Context Menu, `#34` Chrome/Brave/Edge Importer, `#35` Crash Recovery Prompt, `#36` Native PDF Export, `#37` Full-Page Scrolling Screenshot, `#141` Custom Search Engine Manager (`samarium://settings/search`), `#142` Omnibox Keyword Aliases, `#145` Clickable Breadcrumb URL Segments, `#146` Copy Clean URL (`Ctrl+Shift+C`), `#147` Paste-and-Go (`Ctrl+Shift+V`), `#148` Multi-Engine Search Compare (`cmp`), `#153` Quick DNS/IP Lookup (`ip`/`dns`), `#154` `samarium://` Slash Autocomplete, `#155` Smart Clipboard URL Banner, `#156` Redirect Chain Inspector, `#160` Domain Highlighting.

## Completed in Phase 3 (12/12 features)
- [x] `#121` Per-Monitor Window Position & Maximize Memory, `#122` Windows 11 Snap Layouts (`HTMAXBUTTON`), `#123` Global Quick-Search Bar (`Win+Alt+Space`), `#124` System Tray & Keep-Alive, `#125` Taskbar Jump List, `#128` Fullscreen Edge-Reveal Top Bar (`F11`), `#130` Window Opacity Slider, `#131` Taskbar/Window File & URL Drag-Drop, `#132` Windows Native Share Sheet, `#137` Live Windows Light/Dark Theme Sync, `#138` Dynamic Per-Monitor DPI Rescaling, `#139` Explorer "Open with Samarium" Context Menu.

## Completed in Phase 4 (13/13 features)
- [x] `#181` Grouped History Timeline (Domain/Hour/Session), `#182` History Activity Calendar Heatmap, `#183` Pause History Timer, `#184` Selective Delete History, `#186` Auto-Categorize Downloads, `#188` Live Download Speed Sparkline & ETA, `#189` SHA-256 Checksum Verifier, `#191` Resumable HTTP Range Downloads, `#192` Drag Completed Download Out of Popover, `#193` Windows MOTW Preservation, `#198` Auto-Purge History Older Than N Days, `#199` Download Notification Sound Toggle, `#200` Reveal in Explorer & Copy File Path Buttons.

## Completed in Phase 5 (26/26 features)
- [x] `#41` Hard RAM & CPU Limiters, `#42` Network Bandwidth Limiter, `#44` Persistent Disk HTTP Cache, `#46` Task Manager Live RAM Sparkline, `#51` Tor/Onion Quick-Toggle, `#53` Auto-Delete Site Data on Close, `#54` Windows Hello Lock, `#57` Spoofed Referrer Policy, `#58` WebRTC IP Leak Guard, `#59` Disposable Sandbox Tab, `#60` Password Breach Check (HIBP k-Anonymity) & Generator, `#201` Fingerprint Audit Dashboard (`samarium://privacy`), `#202` Randomized vs Deterministic FP Mode, `#203` `Sec-CH-UA` Consistency Spoofer, `#206` Battery API Blocker, `#208` Clipboard Permission Prompt, `#209` Autoplay Policy, `#210` Live Cam/Mic/Screen Indicator + Kill Switch, `#211` Geolocation Spoofing, `#215` Cookie Jar Viewer & Editor, `#216` Third-Party Storage Partitioning, `#219` Instant Panic Button (`Ctrl+Shift+P`), `#220` Burn-After-Closing Rules, `#222` Proxy Latency Tester, `#224` Custom Hosts Overrides, `#225` Rich TLS Certificate Inspector Modal.

## Completed in Phase 6 (12/12 features)
- [x] `#61` Live Site Boosts Restyler, `#62` Interactive Element Zapper, `#63` Community Boosts Marketplace (`samarium://themes`), `#64` Auto-Dark Mode for Any Website, `#67` Toolbar Layout Customizer, `#68` Custom New Tab Dashboard Widgets, `#70` Encrypted Drive Sync for Custom CSS/Boosts, `#242` WebAuthn/Passkey Status Badge, `#244` Multiple Autofill Identities, `#247` Password Health Dashboard, `#248` Password Change History, `#249` Vault Auto-Lock on Idle/Minimize.

## Completed in Phase 7 (11/11 features)
- [x] `#72` Cited Research Mode, `#75` YouTube Transcript Summarizer & Timestamp Jumper, `#76` AI Prompt Templates / Custom Skills, `#77` Token-Efficient AX-Tree Compressor, `#78` MCP Tools `samarium_export_pdf` & `samarium_wait_network_idle` (22 tools total), `#79` MCP Permission Approval Banner, `#80` Live Agent Action Indicator & Highlight Overlay, `#81` Built-In RSS/Atom Feed Reader (`samarium://feeds`), `#85` Media Queue / Playlist, `#86` Global Media Control Hub, `#90` Offline Webpage Archiver (MHTML & Markdown).

## Completed in Phase 8 (10/10 features — 125/125 Approved Roadmap Features Complete!)
- [x] `#91` W3C `cssparser 0.34` CSS3 Parser (`engine-css`), `#92` WHATWG `html5ever 0.29` Arena DOM TreeSink (`engine-html`), `#93` CSS Custom Properties (`--var` / `var()` with inheritance & fallbacks), `#94` `@media (prefers-color-scheme)` & `(min-width / max-width)` responsive queries (`MediaContext`), `#95` `box-shadow` (`DisplayCommand::ShadowRect`) & GPU `linear-gradient(...)` (`DisplayCommand::GradientRect`) in `engine-render`, `#96` Inline `data:image/*` & `<svg>` DOM serialization + `resvg` rendering, `#97` Opt-in `cosmic-text` / HarfBuzz text shaping (`--features cosmic-text`), `#98` Headless CLI Reader Mode (`samarium.exe --fetch <URL> --dump markdown|text|ax|html`), `#99` Cross-Platform Linux (`WebKitGTK`) & macOS (`WKWebView`) `wry`/`wgpu`/font/file-manager gating, `#100` Optional Servo Engine Backend feature gate (`--features servo`).

*(Explicitly skipped per user direction: `#9` SigmaOS "Mark Tab as Done", `#39` Spellcheck & Dictionary Settings.)*

## Completed in Phase 1 (21/21 features — pending user review / next phase)
- [x] Sub-Batch 1A: `#1` Background middle/Ctrl-click, `#2` Sidebar wheel tab switching, `#3` Visual `Ctrl+Tab` MRU switcher, `#4` Bulk tab cleanup menu, `#103` Duplicate tab with scroll & history clone, `#114` Multi-select tabs (`Ctrl+Click`/`Shift+Click`).
- [x] Sub-Batch 1B: `#8` Auto Tab Grouping ("Tab Islands"), `#101` Two-Level Tab Stacks, `#102` Rich Tab Hover Preview Card (clamped inside `drawer_rect`), `#104` Domain Auto-Pin Rules, `#107` Tab Hibernation Exclusion List, `#108` Workspace Auto-Routing Rules, `#109` Per-Workspace Accent Theme & Icon.
- [x] Sub-Batch 1C: `#12` 4-Pane Grid Split View (`2P`/`3P`/`2×2`), `#13` Open Link in Split-Screen, `#14` Persistent Sidebar Web Panels (`Alt+P`), `#18` Customizable Tab Bar Placement (`Left` / `Right` / `Top` / `Bottom`).
- [x] Sub-Batch 1D: `#15` Detached Tear-Off Tab Windows, `#16` Multi-Account Window Containers (isolated `WebContext`s), `#19` Enhanced Picture-in-Picture Controls bar, `#20` Named Saved Window Sessions (`Ctrl+Shift+M`).
