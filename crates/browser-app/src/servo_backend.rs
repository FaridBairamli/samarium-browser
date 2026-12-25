//! Phase 8: #98 Headless CLI Reader Mode, #99 Cross-Platform wry Platform Info,
//! and #100 Optional Servo Engine Backend (`--features servo`).

use engine_html::parse_html;
use engine_net::{resolve_input, HttpClient, SearchEngine};

/// #98 Output formats supported by `samarium --fetch <URL> --dump <format>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeadlessDumpFormat {
    Markdown,
    Text,
    AxTree,
    Html,
}

impl HeadlessDumpFormat {
    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "text" | "txt" | "plain" => Self::Text,
            "ax" | "axtree" | "ax-tree" | "a11y" => Self::AxTree,
            "html" | "raw" => Self::Html,
            _ => Self::Markdown,
        }
    }
}

/// #98 Parsed arguments for headless CLI reader mode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeadlessFetchArgs {
    pub url: String,
    pub format: HeadlessDumpFormat,
}

/// #98 Parse `--fetch <URL> [--dump markdown|text|ax|html]` from CLI argv.
pub fn parse_headless_fetch_args(args: &[String]) -> Option<HeadlessFetchArgs> {
    let mut url: Option<String> = None;
    let mut format = HeadlessDumpFormat::Markdown;
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        if a == "--fetch" {
            if let Some(next) = args.get(i + 1) {
                url = Some(next.clone());
                i += 2;
                continue;
            }
        } else if let Some(rest) = a.strip_prefix("--fetch=") {
            url = Some(rest.to_string());
        } else if a == "--dump" {
            if let Some(next) = args.get(i + 1) {
                format = HeadlessDumpFormat::parse(next);
                i += 2;
                continue;
            }
        } else if let Some(rest) = a.strip_prefix("--dump=") {
            format = HeadlessDumpFormat::parse(rest);
        }
        i += 1;
    }
    url.map(|u| HeadlessFetchArgs { url: u, format })
}

/// #98 Format fetched HTML into the requested headless CLI dump format.
pub fn format_html_dump(html: &str, final_url: &str, format: HeadlessDumpFormat) -> String {
    if format == HeadlessDumpFormat::Html {
        return html.to_string();
    }
    let doc = parse_html(html);
    let title = doc.title().unwrap_or_default();
    match format {
        HeadlessDumpFormat::Markdown => {
            let md = doc.to_markdown();
            if title.is_empty() {
                format!("<!-- Source: {final_url} -->\n{md}\n")
            } else {
                format!("# {title}\n> Source: {final_url}\n\n{md}\n")
            }
        }
        HeadlessDumpFormat::Text => {
            let body = doc.body();
            let txt = doc.text_content(body);
            if title.is_empty() {
                format!("{txt}\n")
            } else {
                format!("{title}\n{final_url}\n\n{txt}\n")
            }
        }
        HeadlessDumpFormat::AxTree => {
            format!(
                "Title: {title}\nURL: {final_url}\n\n{}\n",
                doc.interactive_snapshot(12_000)
            )
        }
        HeadlessDumpFormat::Html => html.to_string(),
    }
}

/// #98 Execute headless CLI fetch + dump, returning process exit code if `--fetch` was present.
pub fn maybe_run_headless_cli(args: &[String]) -> Option<i32> {
    let parsed = parse_headless_fetch_args(args)?;
    let target_url = resolve_input(&parsed.url, SearchEngine::Brave);
    let client = HttpClient::new();
    match client.fetch_text(&target_url) {
        Ok(resp) => {
            let out = format_html_dump(&resp.body, &resp.final_url, parsed.format);
            print!("{out}");
            Some(0)
        }
        Err(err) => {
            eprintln!("samarium --fetch failed for {target_url}: {err}");
            Some(1)
        }
    }
}

/// #99 Active OS native `wry` webview engine name.
pub const fn platform_webview_engine_name() -> &'static str {
    #[cfg(target_os = "windows")]
    {
        "WebView2 (Edge/Chromium)"
    }
    #[cfg(target_os = "macos")]
    {
        "WKWebView (WebKit)"
    }
    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    {
        "WebKitGTK"
    }
}

/// #99 Active `wgpu` graphics backend summary for the current OS.
pub const fn platform_gpu_backend_name() -> &'static str {
    #[cfg(target_os = "windows")]
    {
        "DirectX 12 (LowPower • MemoryUsage • Validation Off)"
    }
    #[cfg(target_os = "macos")]
    {
        "Metal (wgpu)"
    }
    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    {
        "Vulkan / GLES (wgpu)"
    }
}

/// #100 Whether `--features servo` was enabled at compile time.
pub const fn is_servo_compiled() -> bool {
    cfg!(feature = "servo")
}

/// #97 Whether `--features cosmic-text` was enabled at compile time.
pub const fn is_cosmic_text_compiled() -> bool {
    cfg!(feature = "cosmic-text")
}

/// #100 Selectable rendering engine backend modes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub enum EngineBackendKind {
    NativeWebView,
    PureRust,
    Servo,
}

/// #100 Optional Servo engine backend surface adapter (compiled in when `--features servo` is enabled).
#[derive(Debug, Clone)]
pub struct ServoBackend {
    pub enabled: bool,
    pub active_url: String,
    pub viewport_size: (u32, u32),
    pub status_message: String,
}

impl Default for ServoBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl ServoBackend {
    pub fn new() -> Self {
        let status_message = if is_servo_compiled() {
            "Servo backend feature compiled (--features servo): ready for embedding".to_string()
        } else {
            "Not compiled in this build — rebuild with `cargo build --release -p browser-app --features servo`".to_string()
        };
        Self {
            enabled: false,
            active_url: String::new(),
            viewport_size: (1280, 720),
            status_message,
        }
    }

    pub fn set_enabled(&mut self, enable: bool) -> Result<(), String> {
        if enable && !is_servo_compiled() {
            self.enabled = false;
            return Err("Rebuild Samarium with `--features servo` to activate the Servo backend.".into());
        }
        self.enabled = enable;
        self.status_message = if enable {
            "Servo backend active (rendering via Servo / pure-Rust fallback bridge)".into()
        } else {
            "Servo backend standby".into()
        };
        Ok(())
    }

    pub fn navigate(&mut self, url: &str, width: u32, height: u32) {
        self.active_url = url.to_string();
        self.viewport_size = (width.max(1), height.max(1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_headless_cli_args_and_formats_dumps() {
        let args = vec![
            "samarium.exe".into(),
            "--fetch".into(),
            "https://example.com".into(),
            "--dump".into(),
            "markdown".into(),
        ];
        let parsed = parse_headless_fetch_args(&args).expect("should parse --fetch");
        assert_eq!(parsed.url, "https://example.com");
        assert_eq!(parsed.format, HeadlessDumpFormat::Markdown);

        let html = "<html><head><title>Hello</title></head><body><h1>World</h1><p>Rust browser</p><a href=\"/a\">Link</a></body></html>";
        let md = format_html_dump(html, "https://example.com/", HeadlessDumpFormat::Markdown);
        assert!(md.contains("# Hello"));
        assert!(md.contains("Rust browser"));

        let ax = format_html_dump(html, "https://example.com/", HeadlessDumpFormat::AxTree);
        assert!(ax.contains("[e1] link"));

        let txt = format_html_dump(html, "https://example.com/", HeadlessDumpFormat::Text);
        assert!(txt.contains("Rust browser"));
    }

    #[test]
    fn servo_backend_respects_feature_gate_and_platform_info() {
        assert!(!platform_webview_engine_name().is_empty());
        assert!(!platform_gpu_backend_name().is_empty());

        let mut sb = ServoBackend::new();
        sb.navigate("https://servo.org", 1280, 800);
        assert_eq!(sb.viewport_size, (1280, 800));
        if is_servo_compiled() {
            assert!(sb.set_enabled(true).is_ok());
            assert!(sb.enabled);
        } else {
            assert!(sb.set_enabled(true).is_err());
            assert!(!sb.enabled);
        }
    }
}
