# Samarium Browser — Agent Instructions & Project Rules

This repository is **Samarium Browser** (formerly Aether Browser), a pure-Rust desktop web browser for Windows (`g:\My Drive\Browser`) published at `https://github.com/FaridBairamli/samarium-browser`.

Read [PROJECT_INDEX.md](PROJECT_INDEX.md) for the complete crate/file/function map.

## Core Architecture (10-Crate Rust Workspace)
- `crates/engine-net` — Native Windows Schannel TLS (`native-tls`), IPv4-bound networking (`0.0.0.0` to avoid ISP IPv6 blackholing), 90s HTTP cache, Ad & Tracker Blocker, DoH, Brave/Google OpenSearch suggestions.
- `crates/engine-html` — Arena-allocated HTML5 DOM parser (UTF-8 safe `&[u8]` raw-text scanning).
- `crates/engine-css` — Selector matching, specificity cascade, `OnceLock`-cached UA stylesheet.
- `crates/engine-layout` — Block, inline word-wrapping, flexbox, images, interactive `<form>`/`<input>`/`<button>`.
- `crates/engine-js` — Pure-Rust `boa_engine 0.20` JS runtime + DOM/console/CSS-injection bindings.
- `crates/engine-render` — DirectX 12 `wgpu` page painter with live inputs, buttons, and hit-testing.
- `crates/browser-storage` — SQLite history, bookmarks, multi-profiles, notes, downloads, user scripts, Bitwarden CSV vault, AES-256-GCM Google Drive sync (`G:\My Drive\SamariumSync\`, with automatic migration from legacy `AetherBrowser` / `AetherSync`).
- `crates/browser-ai` — Gemini REST client + Universal MCP server (Streamable HTTP on `127.0.0.1:47777/mcp` + Stdio bridge `samarium.exe --mcp-stdio`).
- `crates/browser-plugins` — Custom JSON manifest plugin host (`%APPDATA%\Samarium\SamariumBrowser\data\plugins\`).
- `crates/browser-app` — Frameless Windows 11 desktop shell (3A Stealth Carbon UI), WebView2 Dual-Mode default (`wry 0.50`), zero-reflow sliding sidebar, omnibox autocomplete, extensions bar, DevTools, and Gemini sidebar.

## Mandatory Rules & Constraints
1. **Build Cache Location:** `.cargo/config.toml` (gitignored) sets `target-dir = "C:/Users/Farid/AppData/Local/aether-target"` because this workspace lives on Google Drive (`G:\My Drive`). Never move `target-dir` back into `G:\My Drive`.
2. **DirectX 12 & Low RAM:** Keep `wgpu` pinned to `Backends::DX12`, `PowerPreference::LowPower`, `MemoryHints::MemoryUsage`, and `InstanceFlags::empty()`. Never re-add `seguisym.ttf` (removed to save RAM).
3. **Zero Missing-Glyph Boxes (`□`):** Only use `Segoe UI`-supported characters or pure `egui::Painter` vector shapes for UI icons. Never rely on obscure Unicode symbols (`✕`, `❐`, `⌕`, `✦`, `🧩`, etc.).
4. **WebView2 & Win32 Integration:**
   - Any new popover/modal/dropdown MUST be added to `overlay_open` in `crates/browser-app/src/main.rs` so WebView2 hides cleanly behind it.
   - Tooltips inside the left sidebar MUST be painted clamped inside `drawer_rect` so WebView2 never clips them.
   - Keep `win32_utils.rs` (`SetFocus` reclamation, `WM_NCLBUTTONDOWN(HTCAPTION)` drag, `Win+Arrow` snapping, `SetWindowRgn` left-edge clipping) intact.
5. **Versioned Releases & Git Hygiene:**
   - Use semantic versions (`v1.x.y`) and bump `Cargo.toml`, `installer/samarium.iss`, `installer/Install-Samarium.ps1`, and `README.md` together (`/health` and MCP `initialize` read `env!("CARGO_PKG_VERSION")` automatically).
   - Always preserve older `dist/Aether-*-win64` and `dist/Samarium-*-win64` folders, Git tags, and GitHub Releases.
   - Always write **detailed multi-line Git commit messages** and append a technical engineering entry (what, where, when, why) to `WORKLOG.md`.
   - **Explicit Push Only:** NEVER run `git push`, push tags, or publish a GitHub Release automatically — **only push to GitHub when the user explicitly says "push"**.
   - **Privacy:** Never commit chat transcripts or personal conversation logs to GitHub.
6. **Shell:** Windows PowerShell 5.1 (use `;` and `$LASTEXITCODE`, never `&&` or `||`).

## Workspace Skills (`.agents/skills/`)
- `aether-build-release` — Full test, release build, packaging, tagging, and GitHub Release procedure.
- `aether-ui-development` — 3A Stealth Carbon UI patterns, sidebar animations, WebView2 overlay rules, and vector icons.
- `aether-mcp-integration` — Universal MCP HTTP & `--mcp-stdio` bridge architecture and testing.
- `aether-engine-debugging` — Custom pure-Rust engine and WebView2 Dual-Mode debugging guide.
