# Contributing to Samarium Browser

Thank you for your interest in contributing to **Samarium Browser**! Contributions, bug reports, feature proposals, and documentation improvements are all welcome.

## Development Setup

### Prerequisites
- **Windows 10 / 11 (x64)**
- **Rust (stable)** — install via [rustup](https://rustup.rs/)
- **Microsoft Edge WebView2 Runtime** (pre-installed on Windows 11)

### Build & Run
```powershell
# Run in development mode
cargo run -p browser-app

# Run all workspace unit tests
cargo test --workspace

# Build optimized release binary
cargo build --release -p browser-app
```

## Architecture Overview
Read [PROJECT_INDEX.md](PROJECT_INDEX.md) for the complete 10-crate workspace map before making changes.

### Key Engineering Constraints
1. **DirectX 12 & Low RAM:** Keep `wgpu` pinned to `Backends::DX12`, `PowerPreference::LowPower`, `MemoryHints::MemoryUsage`, and `InstanceFlags::empty()`.
2. **Pure Vector Icons:** Use `egui::Painter` vector shapes or standard `Segoe UI` glyphs only — avoid obscure Unicode symbols that render as missing-glyph boxes (`□`).
3. **WebView2 Overlay Clipping:** Any new popover, modal, or dropdown must be registered in `overlay_open` in `crates/browser-app/src/main.rs` so WebView2 hides cleanly behind it.
4. **Windows PowerShell 5.1:** Scripts should use `;` and `$LASTEXITCODE` instead of `&&` or `||`.

## Submitting a Pull Request
1. Fork the repository and create a branch from `main`.
2. Make focused, well-scoped changes.
3. Run `cargo test --workspace` and confirm all tests pass with zero warnings.
4. Open a pull request with a clear summary of **what** changed, **why**, and how you verified it.

## Reporting Issues
- Use the [Bug Report](.github/ISSUE_TEMPLATE/bug_report.md) template for crashes, rendering bugs, AdBlocker issues, or MCP problems.
- Use the [Feature Request](.github/ISSUE_TEMPLATE/feature_request.md) template to propose improvements.
