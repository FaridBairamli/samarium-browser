# Samarium Browser — Planned TODO Features

Saved from backlog review (`2026-12-24`).

- [ ] **Open middle-clicked links in the background** — Match Chrome/Brave/Edge so middle-click (and `Ctrl+Click`) opens the tab silently without stealing focus, while staying on the current page.
- [ ] **Live WebView2 URL & Title sync** — Sync SPA route changes (YouTube, GitHub, Reddit, Gemini) and document `<title>` updates from WebView2 back to the omnibox and sidebar tab row.
- [ ] **WebView2 Download Manager hook** — Pipe real downloads started inside WebView2 into `samarium://downloads` and the top-bar `↓` popover with progress/open actions.
- [ ] **Bookmarks Bar (toggleable) + Middle-click bookmarks/history** — Optional slim bar under the top bar for instant access, with middle-click opening any bookmark or history item in a new tab.
- [ ] **Tab cleanup & navigation ergonomics** — `"Close Other Tabs"` / `"Close Tabs Below"` in the tab right-click menu, mouse-wheel scrolling over the tab sidebar to switch tabs, and a visual `Ctrl+Tab` MRU switcher.
- [ ] **"Ask AI about selection" & "Open link in Split-Screen"** — Select text on a page and send it straight to the AI sidebar, or open a link side-by-side in Split-Screen.
- [ ] **Chrome / Brave / Edge Bookmark Importer** — 1-click HTML/JSON bookmark import to make switching to Samarium painless.

## Completed in current working tree (pending release/commit)
- [x] Middle-click tab row in sidebar closes the tab (`crates/browser-app/src/main.rs`).
- [x] Middle-click link in WebView2 and custom Rust engine opens in a new tab in the same window instead of a separate popup window (`webview_host.rs`, `engine-render/src/lib.rs`, `main.rs`).
