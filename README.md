<div align="center">

<img src="assets/banner.png" alt="Samarium Browser — Precision Carbon Rust Desktop Browser" width="100%" />

<br />

[![Version](https://img.shields.io/badge/release-v1.2.0-0C0C0F?style=for-the-badge&logo=github&logoColor=white)](https://github.com/FaridBairamli/samarium-browser/releases/latest)
[![Rust](https://img.shields.io/badge/Rust-100%25-B7410E?style=for-the-badge&logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![Platform](https://img.shields.io/badge/Windows-11%20%7C%2010%20x64-0078D4?style=for-the-badge&logo=windows&logoColor=white)](https://github.com/FaridBairamli/samarium-browser/releases)
[![MCP](https://img.shields.io/badge/Universal-MCP%20Ready-22C55E?style=for-the-badge)](#universal-mcp-integration)
[![License](https://img.shields.io/badge/License-MIT-38BDF8?style=for-the-badge)](LICENSE)

[**Download Latest Release**](https://github.com/FaridBairamli/samarium-browser/releases/latest) &nbsp;•&nbsp; [Why Samarium?](#why-samarium) &nbsp;•&nbsp; [Features](#key-features) &nbsp;•&nbsp; [Architecture](#architecture) &nbsp;•&nbsp; [Universal MCP](#universal-mcp-integration) &nbsp;•&nbsp; [Build](#download--install)

</div>

---

## Overview

**Samarium Browser** is an open-source, keyboard-driven Windows desktop browser engineered with a **Precision Carbon** minimal shell, aggressive low-memory design, built-in ad & tracker blocking, and native AI agent automation.

It pairs a **from-scratch pure-Rust web engine** (HTML5 parser, CSS cascade, flexbox layout, `boa_engine` JavaScript, `wgpu` DirectX 12 renderer) with an instant **1-click WebView2 Dual-Mode** so you can get ultra-lightweight rendering on simple pages and full compatibility on modern web apps like YouTube, GitHub, Figma, and Gmail.

---

## Why Samarium?

| Capability | Typical Chromium Browser | Samarium Browser |
| :--- | :--- | :--- |
| **Rendering Engine** | Heavy bundled Chromium per profile | **Dual-Mode:** Pure-Rust DX12 engine or shared WebView2 |
| **Shell Footprint** | High idle memory & multi-process bloat | **Low-RAM Windows 11 shell** (~166 MB idle, 30s tab eviction) |
| **Sidebar UX** | Reflows page layout on expand/collapse | **Zero-reflow sliding rail** (`52px` → `234px`) with locked card heights |
| **Ad & Tracker Blocking** | Requires third-party extensions | **Built-in 3-layer Shield** (`adblock-rust` + `document_start` + cosmetic CSS) |
| **AI Agent Control** | External CDP hacks or fragile scrapers | **Native Universal MCP** (Streamable HTTP + `--mcp-stdio [--slim]`, 20 tools + ARIA snapshots) |
| **Local Privacy & Sync** | Account-tied cloud telemetry | **SQLite local-first** + AES-256-GCM encrypted Google Drive sync |

---

## Key Features

### Stealth UI & Fluid Animations
- **Single-Bar Precision Carbon Shell** — Frameless Windows 11 chrome with native `Win+Arrow` Aero snapping, custom titlebar drag, and crisp pure-vector window controls.
- **Zero-Reflow Sliding Sidebar** — Fixed `52px` favicon rail that glides smoothly to `234px` on hover over the page without resizing websites, featuring locked-height tab cards, an L-curve bottom dock animation, and sidebar-clamped tooltips.
- **Smart Omnibox & Extensions Bar** — Instant inline URL autocomplete from history & bookmarks (`Enter` to navigate, `Tab` to accept), live Brave/Google search suggestions with keyboard selection, and 1-click extension toggles beside the address bar.
- **Workspaces & Split-Screen** — Color-coded workspaces (`Personal`, `Work`, custom) and side-by-side split-screen tiling (`Ctrl+\`).

### Privacy, 3-Layer AdBlocker & Low-RAM Engine
- **3-Layer Ad & Tracker Shield** powered by Brave's `adblock-rust` engine:
  1. Native Rust navigation & pop-under window blocking with safe CDN allowlisting (`ytimg.com`, `ggpht.com`, `googlevideo.com`, `githubassets.com`, etc.).
  2. `document_start` request shield (`fetch`, `XMLHttpRequest`, `sendBeacon`, `window.open`, ad `<script>`/`<iframe>` blocking).
  3. Safe cosmetic CSS ad-hiding + **YouTube video ad auto-skipper**.
- **WebView2 ↔ Pure-Rust Dual-Mode** — Switch any tab between `WebView2` and the lightweight custom Rust engine in a single click.
- **Aggressive Memory Control** — Shared WebView2 context with low-memory flags, automatic 30s background tab eviction, tab hibernation, and 1-click working-set trimming.
- **Built-in Privacy Tools** — DNS-over-HTTPS (Cloudflare / Quad9 / Google), Private/Incognito tabs, and per-site permissions.

### AI, Productivity & Encrypted Sync
- **Built-in Gemini AI Sidebar** — Summarize, analyze, or ask questions about any open webpage directly inside Samarium.
- **Universal MCP Server** — Control Samarium from **Claude Code, OpenAI Codex CLI, Cursor, Windsurf, Claude Desktop, Gemini CLI, and Antigravity** over Streamable HTTP or `--mcp-stdio`.
- **Power-User Toolkit** — DevTools (`F12`: DOM, JS Console REPL, Network, JSON Formatter, Viewport Resizer), Reader Mode (`Alt+R`), Side Notes & Web Clipper, Bitwarden CSV Vault import, Custom Plugins & User Scripts, and AES-256-GCM encrypted Google Drive sync.

---

## Architecture

Samarium is organized as a clean **10-crate Cargo workspace**:

```mermaid
flowchart TB
    subgraph UI["Desktop Shell"]
        APP["browser-app<br/>(Frameless Win11 Shell • Stealth Carbon UI • Sidebar • DevTools)"]
    end

    subgraph DUAL["Dual-Mode Rendering"]
        WV2["WebView2 Host<br/>(Modern Web Apps • 3-Layer AdBlock Shield)"]
        RUST["Pure-Rust Engine Pipeline<br/>(DirectX 12 • Low-RAM)"]
    end

    subgraph ENGINE["Custom Rust Engine Crates"]
        NET["engine-net<br/>(Schannel TLS • IPv4 • DoH • adblock-rust)"]
        HTML["engine-html<br/>(Arena HTML5 DOM)"]
        CSS["engine-css<br/>(Selector & Cascade)"]
        LAYOUT["engine-layout<br/>(Block • Inline • Flex • Forms)"]
        JS["engine-js<br/>(boa_engine 0.20)"]
        RENDER["engine-render<br/>(wgpu DX12 Painter)"]
    end

    subgraph SERVICES["Storage, AI & Plugins"]
        STORAGE["browser-storage<br/>(SQLite • Vault • AES-256-GCM Sync)"]
        AI["browser-ai<br/>(Gemini REST • Universal MCP Server)"]
        PLUGINS["browser-plugins<br/>(JSON Manifest Plugin Host)"]
    end

    APP --> WV2
    APP --> RUST
    RUST --> NET --> HTML --> CSS --> LAYOUT --> RENDER
    HTML --> JS --> RENDER
    APP --> STORAGE
    APP --> AI
    APP --> PLUGINS
```

| Crate | Responsibility |
| :--- | :--- |
| `engine-net` | Native Windows Schannel TLS, IPv4 networking, 90s HTTP cache, DoH, `adblock-rust` Shield, OpenSearch suggest |
| `engine-html` | Arena-allocated HTML5 DOM parser with UTF-8 safe raw-text scanning and entity decoding |
| `engine-css` | Selector matching, specificity cascade, `OnceLock`-cached UA stylesheet, computed styles |
| `engine-layout` | Block, inline word-wrapping, flexbox, images, and interactive HTML `<form>` / `<input>` / `<button>` |
| `engine-js` | Pure-Rust `boa_engine` JavaScript runtime with DOM, CSS injection, and console bindings |
| `engine-render` | DirectX 12 GPU-accelerated `wgpu` page painter with live inputs, buttons, and hit-testing |
| `browser-storage` | SQLite history, bookmarks, multi-profiles, notes, downloads, Bitwarden vault, AES-256-GCM sync |
| `browser-ai` | Gemini REST API client + Universal MCP server (Streamable HTTP `127.0.0.1:47777/mcp` + `--mcp-stdio`) |
| `browser-plugins` | Custom JSON manifest plugin host (`inject_css`, `inject_js`, URL pattern matching) |
| `browser-app` | Frameless Windows 11 desktop shell, WebView2 Dual-Mode, Extensions bar, sliding sidebar & DevTools |

---

## Universal MCP Integration

Samarium exposes a **standard Model Context Protocol (MCP)** server over both **Streamable HTTP** (`http://127.0.0.1:47777/mcp`) and **Stdio** (`samarium.exe --mcp-stdio`), so any AI coding agent or desktop assistant can inspect and control your browser.

- **Tools Exposed (11):** `samarium_list_tabs`, `samarium_open_tab`, `samarium_navigate`, `samarium_get_page_content`, `samarium_get_page_links`, `samarium_eval_js`, `samarium_close_tab`, `samarium_screenshot`, `samarium_click`, `samarium_type`, `samarium_scroll`
- **In-App Quick Setup:** Click the green **`● MCP`** badge inside Samarium's address bar for 1-click copyable configs.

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

## Keyboard Shortcuts

| Shortcut | Action |
| :--- | :--- |
| `Ctrl+L` | Focus Address Bar (auto-selects URL) |
| `Ctrl+K` | Open Command Palette |
| `Ctrl+T` / `Ctrl+W` | New Tab / Close Tab |
| `Ctrl+Shift+N` | New Private Tab |
| `Ctrl+\` | Toggle Split-Screen |
| `F12` / `Ctrl+Shift+I` | Toggle DevTools |
| `Alt+R` | Toggle Reader Mode |
| `Ctrl+Shift+S` | Capture Window Screenshot (`Pictures\Samarium\`) |
| `Ctrl+H` / `Ctrl+B` / `Ctrl+J` | History / Bookmarks / Downloads |
| `j` / `k` / `Shift+H` / `Shift+L` / `/` | Vim-style scroll, back/forward, and focus URL bar |

---

## Download & Install

### Prebuilt Windows Release (Recommended)
1. Download the latest **`Samarium-*-win64.zip`** from the [Releases page](https://github.com/FaridBairamli/samarium-browser/releases/latest).
2. Extract the archive and launch **`samarium.exe`** directly (portable), or run **`Install-Samarium.ps1`** to install to `%LOCALAPPDATA%\Samarium` with Start Menu and Desktop shortcuts.

### Build from Source
Requires **Rust (stable)** and **Windows 10/11** (WebView2 Runtime is pre-installed on Windows 11).

```powershell
# Run in development mode
cargo run -p browser-app

# Build optimized release binary
cargo build --release -p browser-app

# Run all workspace unit tests
cargo test --workspace

# Install locally with Desktop & Start Menu shortcuts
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
