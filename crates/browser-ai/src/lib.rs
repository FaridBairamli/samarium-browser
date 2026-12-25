use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Returned in MCP `initialize` so every connected AI client defaults to low-token DOM/code
/// tools (`samarium_snapshot` / `samarium_markdown`) instead of burning tokens on screenshots.
pub const MCP_SERVER_INSTRUCTIONS: &str = "Always prefer text/DOM tools over screenshots to minimize token usage and improve accuracy: use `samarium_snapshot` for navigation, clicking, and filling forms (using [e1], [e2] refs), and `samarium_markdown` for reading page content. Only call `samarium_screenshot` when the user asks to inspect visual layout, styling, or rendering bugs.";
use thiserror::Error;

#[derive(Debug, Error)]
pub enum AiError {
    #[error("Missing API key for {0}. Add it in Samarium Settings → AI & MCP (or set {1}).")]
    MissingApiKey(String, String),
    #[error("HTTP request failed: {0}")]
    Http(#[from] reqwest::Error),
    #[error("AI API error: {0}")]
    Api(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiProviderKind {
    Gemini,
    Claude,
    OpenAi,
    Kimi,
    CustomOpenAi,
}

#[derive(Debug, Clone)]
pub struct UpdateInfo {
    pub latest_version: String,
    pub release_url: String,
    pub download_url: String,
}

/// Checks GitHub Releases for a newer version of Samarium Browser.
pub fn check_github_update(current_version: &str) -> Option<UpdateInfo> {
    let client = Client::builder()
        .timeout(Duration::from_secs(8))
        .connect_timeout(Duration::from_secs(5))
        .local_address(IpAddr::V4(Ipv4Addr::UNSPECIFIED))
        .user_agent(format!("SamariumBrowser/{current_version}"))
        .build()
        .ok()?;
    let resp = client
        .get("https://api.github.com/repos/FaridBairamli/samarium-browser/releases/latest")
        .send()
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let val: Value = resp.json().ok()?;
    let tag = val["tag_name"].as_str()?.trim();
    let latest = tag.trim_start_matches('v');
    if !is_newer_semver(latest, current_version.trim_start_matches('v')) {
        return None;
    }
    let release_url = val["html_url"]
        .as_str()
        .unwrap_or("https://github.com/FaridBairamli/samarium-browser/releases/latest")
        .to_string();
    let download_url = val["assets"]
        .as_array()
        .and_then(|arr| arr.first())
        .and_then(|a| a["browser_download_url"].as_str())
        .unwrap_or(&release_url)
        .to_string();
    Some(UpdateInfo {
        latest_version: latest.to_string(),
        release_url,
        download_url,
    })
}

fn is_newer_semver(candidate: &str, current: &str) -> bool {
    let parse = |s: &str| -> (u32, u32, u32) {
        let mut it = s.split('.').filter_map(|p| p.parse::<u32>().ok());
        (
            it.next().unwrap_or(0),
            it.next().unwrap_or(0),
            it.next().unwrap_or(0),
        )
    };
    parse(candidate) > parse(current)
}

/// Universal Multi-AI client (IPv4-bound) supporting Gemini, Claude, ChatGPT (OpenAI),
/// Kimi (Moonshot), and any Custom OpenAI-compatible endpoint (Ollama, OpenRouter, DeepSeek, Groq).
pub fn ask_ai(
    provider: AiProviderKind,
    configured_key: &str,
    configured_model: &str,
    configured_base_url: &str,
    context_block: &str,
    prompt: &str,
) -> Result<String, AiError> {
    let (prov_name, env_var, default_model, default_url) = match provider {
        AiProviderKind::Gemini => (
            "Gemini",
            "GEMINI_API_KEY",
            "gemini-2.5-flash",
            "https://generativelanguage.googleapis.com",
        ),
        AiProviderKind::Claude => (
            "Claude",
            "ANTHROPIC_API_KEY",
            "claude-3-7-sonnet-latest",
            "https://api.anthropic.com/v1/messages",
        ),
        AiProviderKind::OpenAi => (
            "ChatGPT",
            "OPENAI_API_KEY",
            "gpt-4o-mini",
            "https://api.openai.com/v1/chat/completions",
        ),
        AiProviderKind::Kimi => (
            "Kimi",
            "MOONSHOT_API_KEY",
            "moonshot-v1-8k",
            "https://api.moonshot.cn/v1/chat/completions",
        ),
        AiProviderKind::CustomOpenAi => (
            "Custom AI",
            "CUSTOM_AI_API_KEY",
            "gpt-4o-mini",
            "http://127.0.0.1:11434/v1/chat/completions",
        ),
    };

    let api_key = if !configured_key.trim().is_empty() {
        configured_key.trim().to_string()
    } else {
        std::env::var(env_var).unwrap_or_default()
    };
    if api_key.is_empty() && provider != AiProviderKind::CustomOpenAi {
        return Err(AiError::MissingApiKey(
            prov_name.to_string(),
            env_var.to_string(),
        ));
    }

    let model_name = if configured_model.trim().is_empty() {
        default_model
    } else {
        configured_model.trim()
    };

    let client = Client::builder()
        .timeout(Duration::from_secs(45))
        .connect_timeout(Duration::from_secs(10))
        .local_address(IpAddr::V4(Ipv4Addr::UNSPECIFIED))
        .build()?;

    let context_snippet: String = context_block.chars().take(16_000).collect();
    let full_prompt = format!(
        "You are {prov_name} built into Samarium Browser.\n\nBrowser Context:\n{context_snippet}\n\nUser Request:\n{prompt}"
    );

    match provider {
        AiProviderKind::Gemini => {
            let endpoint = format!(
                "https://generativelanguage.googleapis.com/v1beta/models/{model_name}:generateContent?key={api_key}"
            );
            let body = json!({
                "contents": [{ "parts": [{ "text": full_prompt }] }]
            });
            let resp = client.post(&endpoint).json(&body).send()?;
            let status = resp.status();
            let val: Value = resp.json()?;
            if !status.is_success() {
                let msg = val["error"]["message"]
                    .as_str()
                    .unwrap_or("Unknown Gemini API error")
                    .to_string();
                return Err(AiError::Api(msg));
            }
            Ok(val["candidates"][0]["content"]["parts"][0]["text"]
                .as_str()
                .unwrap_or("(No response text returned)")
                .to_string())
        }
        AiProviderKind::Claude => {
            let endpoint = if configured_base_url.trim().is_empty() {
                default_url
            } else {
                configured_base_url.trim()
            };
            let body = json!({
                "model": model_name,
                "max_tokens": 2048,
                "messages": [{ "role": "user", "content": full_prompt }]
            });
            let resp = client
                .post(endpoint)
                .header("x-api-key", &api_key)
                .header("anthropic-version", "2023-06-01")
                .json(&body)
                .send()?;
            let status = resp.status();
            let val: Value = resp.json()?;
            if !status.is_success() {
                let msg = val["error"]["message"]
                    .as_str()
                    .unwrap_or("Unknown Claude API error")
                    .to_string();
                return Err(AiError::Api(msg));
            }
            Ok(val["content"][0]["text"]
                .as_str()
                .unwrap_or("(No response text returned)")
                .to_string())
        }
        AiProviderKind::OpenAi | AiProviderKind::Kimi | AiProviderKind::CustomOpenAi => {
            let endpoint = if configured_base_url.trim().is_empty() {
                default_url
            } else {
                configured_base_url.trim()
            };
            let body = json!({
                "model": model_name,
                "messages": [
                    { "role": "system", "content": format!("You are {prov_name} built into Samarium Browser. Be concise and helpful.") },
                    { "role": "user", "content": full_prompt }
                ]
            });
            let mut req = client.post(endpoint).json(&body);
            if !api_key.is_empty() {
                req = req.header("Authorization", format!("Bearer {api_key}"));
            }
            let resp = req.send()?;
            let status = resp.status();
            let val: Value = resp.json()?;
            if !status.is_success() {
                let msg = val["error"]["message"]
                    .as_str()
                    .unwrap_or("Unknown API error")
                    .to_string();
                return Err(AiError::Api(msg));
            }
            Ok(val["choices"][0]["message"]["content"]
                .as_str()
                .unwrap_or("(No response text returned)")
                .to_string())
        }
    }
}

/// Calls the Gemini REST API (IPv4-bound) to summarize or answer questions about the active page.
pub fn ask_gemini(
    configured_key: &str,
    model: &str,
    page_url: &str,
    page_title: &str,
    page_text: &str,
    prompt: &str,
) -> Result<String, AiError> {
    let ctx = format!("Active Page Title: {page_title}\nActive Page URL: {page_url}\n\n{page_text}");
    ask_ai(AiProviderKind::Gemini, configured_key, model, "", &ctx, prompt)
}

// ============================================================================
// Antigravity Local MCP (JSON-RPC 2.0) + HTTP Control Server
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TabSummary {
    pub id: u64,
    pub title: String,
    pub url: String,
    pub active: bool,
    pub workspace: String,
    pub pinned: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LinkSummary {
    pub text: String,
    pub href: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BrowserSnapshot {
    pub tabs: Vec<TabSummary>,
    pub active_url: String,
    pub active_title: String,
    pub active_text: String,
    pub active_links: Vec<LinkSummary>,
}

#[derive(Debug, Clone)]
pub enum McpToolReply {
    Text(String),
    ImagePng { base64_png: String, caption: String },
    Error(String),
}

#[derive(Debug)]
pub enum RemoteCommand {
    OpenTab {
        url: String,
        engine: Option<String>,
    },
    Navigate {
        url: String,
        engine: Option<String>,
    },
    CloseTab(Option<u64>),
    SwitchTab(u64),
    EvalJs {
        code: String,
        timeout_ms: u64,
        reply: SyncSender<McpToolReply>,
    },
    TakeScreenshot {
        save_to_disk: bool,
        reply: SyncSender<McpToolReply>,
    },
    Snapshot {
        max_chars: usize,
        reply: SyncSender<McpToolReply>,
    },
    GetMarkdown {
        max_chars: usize,
        reply: SyncSender<McpToolReply>,
    },
    ClickTarget {
        target: String,
        reply: SyncSender<McpToolReply>,
    },
    TypeTarget {
        target: String,
        text: String,
        submit: bool,
        clear_first: bool,
        reply: SyncSender<McpToolReply>,
    },
    FillForm {
        fields: Vec<(String, String)>,
        submit: bool,
        reply: SyncSender<McpToolReply>,
    },
    PressKey {
        key: String,
        target: Option<String>,
        reply: SyncSender<McpToolReply>,
    },
    SelectOption {
        target: String,
        value: String,
        reply: SyncSender<McpToolReply>,
    },
    WaitFor {
        selector: Option<String>,
        text: Option<String>,
        timeout_ms: u64,
        reply: SyncSender<McpToolReply>,
    },
    ScrollPage(i32),
    GetConsoleMessages {
        reply: SyncSender<McpToolReply>,
    },
    GetNetworkRequests {
        reply: SyncSender<McpToolReply>,
    },
    ExportPdf {
        filename: Option<String>,
        reply: SyncSender<McpToolReply>,
    },
    WaitNetworkIdle {
        quiet_ms: u64,
        timeout_ms: u64,
        reply: SyncSender<McpToolReply>,
    },
}

/// #77 Token-Efficient AX-Tree Compressor (`flashbrowse` pattern):
/// Compacts verbose ARIA snapshot lines into ultra-dense single-line tokens (`[e1]btn:"..."`).
pub fn compress_ax_tree(snapshot: &str, max_chars: usize) -> String {
    let mut header = Vec::new();
    let mut elems = Vec::new();
    for line in snapshot.lines() {
        let t = line.trim();
        if t.starts_with("Title:") || t.starts_with("URL:") {
            header.push(t.to_string());
        } else if t.starts_with("[e") {
            let compact = t
                .replace(" button ", " btn:")
                .replace(" link ", " lnk:")
                .replace(" textbox ", " inp:")
                .replace(" combobox ", " sel:")
                .replace(" checkbox ", " chk:")
                .replace(" radio ", " rad:");
            elems.push(compact);
        }
    }
    let mut out = header.join(" | ");
    if !elems.is_empty() {
        out.push('\n');
        out.push_str(&elems.join("  "));
    }
    if out.chars().count() > max_chars {
        out = out.chars().take(max_chars).collect();
        out.push_str("…");
    }
    out
}

pub struct ControlServerHandle {
    pub port: u16,
    pub running: bool,
}

const MAX_MCP_BODY_BYTES: usize = 1024 * 1024; // 1 MiB safety cap
const MAX_MCP_HEADER_BYTES: usize = 64 * 1024; // 64 KiB header cap

fn constant_time_eq(left: &str, right: &str) -> bool {
    if left.len() != right.len() {
        return false;
    }
    left.bytes()
        .zip(right.bytes())
        .fold(0u8, |diff, (a, b)| diff | (a ^ b))
        == 0
}

fn origin_allowed(origin: &str) -> bool {
    let Ok(allow_env) = std::env::var("SAMARIUM_MCP_ALLOWED_ORIGINS") else {
        return false;
    };
    allow_env
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .any(|allowed| allowed.eq_ignore_ascii_case(origin.trim()))
}

fn bearer_authorized(auth_header: Option<&str>, expected_token: Option<&str>) -> bool {
    match expected_token {
        None => true,
        Some(expected) if expected.is_empty() => true,
        Some(expected) => auth_header
            .and_then(|v| v.strip_prefix("Bearer "))
            .is_some_and(|provided| constant_time_eq(provided.trim(), expected)),
    }
}

/// Start Samarium's hardened local HTTP + MCP JSON-RPC 2.0 server for AI agent remote control.
/// Guards against drive-by browser CSRF (`Origin` rejection), oversized bodies (`1 MiB` ceiling),
/// slow-loris reads (`15s` timeout), and supports optional constant-time Bearer token auth.
pub fn start_control_server(
    port: u16,
    snapshot: Arc<Mutex<BrowserSnapshot>>,
    cmd_tx: Sender<RemoteCommand>,
    auth_token: Arc<Mutex<Option<String>>>,
    no_screenshots: Arc<AtomicBool>,
    wake_ui: Arc<dyn Fn() + Send + Sync>,
) -> ControlServerHandle {
    let addr = format!("127.0.0.1:{port}");
    let Ok(listener) = TcpListener::bind(&addr) else {
        log::warn!("Could not bind Samarium MCP/HTTP control server on {addr}");
        return ControlServerHandle {
            port,
            running: false,
        };
    };

    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let snap = snapshot.clone();
            let tx = cmd_tx.clone();
            let token = auth_token.clone();
            let no_shots = no_screenshots.clone();
            let wake = wake_ui.clone();
            std::thread::spawn(move || {
                handle_connection(stream, snap, tx, token, no_shots, wake);
            });
        }
    });

    ControlServerHandle {
        port,
        running: true,
    }
}

fn send_http_json(stream: &mut TcpStream, status: &str, payload: &str, allowed_origin: Option<&str>) {
    let cors_header = match allowed_origin {
        Some(orig) => format!("Access-Control-Allow-Origin: {orig}\r\nVary: Origin\r\n"),
        None => String::new(),
    };
    let http_resp = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\n{cors_header}Mcp-Session-Id: samarium-local-session\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
        payload.len()
    );
    let _ = stream.write_all(http_resp.as_bytes());
}

fn handle_connection(
    mut stream: TcpStream,
    snapshot: Arc<Mutex<BrowserSnapshot>>,
    cmd_tx: Sender<RemoteCommand>,
    auth_token: Arc<Mutex<Option<String>>>,
    no_screenshots: Arc<AtomicBool>,
    wake_ui: Arc<dyn Fn() + Send + Sync>,
) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(15)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(15)));
    let mut raw = Vec::with_capacity(4096);
    let mut chunk = [0u8; 4096];
    let mut header_end: Option<usize> = None;
    let mut content_length: usize = 0;
    let mut sent_continue = false;
    let mut origin_header: Option<String> = None;
    let mut auth_header: Option<String> = None;
    let mut content_type_header: Option<String> = None;

    loop {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                raw.extend_from_slice(&chunk[..n]);
                if header_end.is_none() {
                    if raw.len() > MAX_MCP_HEADER_BYTES {
                        send_http_json(&mut stream, "431 Request Header Fields Too Large", r#"{"error":"headers too large"}"#, None);
                        return;
                    }
                    if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                        let end = pos + 4;
                        header_end = Some(end);
                        let headers_str = String::from_utf8_lossy(&raw[..pos]);
                        for line in headers_str.lines().skip(1) {
                            if let Some((k, v)) = line.split_once(':') {
                                let key = k.trim();
                                let val = v.trim();
                                if key.eq_ignore_ascii_case("content-length") {
                                    content_length = val.parse().unwrap_or(0);
                                    if content_length > MAX_MCP_BODY_BYTES {
                                        send_http_json(
                                            &mut stream,
                                            "413 Payload Too Large",
                                            r#"{"error":"request body exceeds 1 MiB limit"}"#,
                                            None,
                                        );
                                        return;
                                    }
                                } else if key.eq_ignore_ascii_case("origin") {
                                    origin_header = Some(val.to_string());
                                } else if key.eq_ignore_ascii_case("authorization") {
                                    auth_header = Some(val.to_string());
                                } else if key.eq_ignore_ascii_case("content-type") {
                                    content_type_header = Some(val.to_string());
                                } else if !sent_continue
                                    && key.eq_ignore_ascii_case("expect")
                                    && val.to_ascii_lowercase().contains("100-continue")
                                {
                                    let _ = stream.write_all(b"HTTP/1.1 100 Continue\r\n\r\n");
                                    sent_continue = true;
                                }
                            }
                        }
                    }
                }
                if let Some(end) = header_end {
                    if raw.len() >= end + content_length {
                        break;
                    }
                    if raw.len().saturating_sub(end) > MAX_MCP_BODY_BYTES {
                        send_http_json(
                            &mut stream,
                            "413 Payload Too Large",
                            r#"{"error":"request body exceeds 1 MiB limit"}"#,
                            None,
                        );
                        return;
                    }
                }
            }
            Err(_) => break,
        }
    }

    if raw.is_empty() {
        return;
    }

    // CSRF protection: reject browser cross-origin requests unless explicitly allowlisted.
    // Native MCP clients (Claude Code, Codex, Cursor, Windsurf, Antigravity, --mcp-stdio) send no Origin.
    let allowed_origin = match &origin_header {
        Some(orig) => {
            if origin_allowed(orig) {
                Some(orig.as_str())
            } else {
                send_http_json(
                    &mut stream,
                    "403 Forbidden",
                    r#"{"error":"cross-origin browser requests are blocked; set SAMARIUM_MCP_ALLOWED_ORIGINS to allowlist"}"#,
                    None,
                );
                return;
            }
        }
        None => None,
    };

    let req_str = String::from_utf8_lossy(&raw);
    let mut lines = req_str.lines();
    let request_line = lines.next().unwrap_or("");
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("GET");
    let raw_path = parts.next().unwrap_or("/");
    let (path, query) = raw_path.split_once('?').unwrap_or((raw_path, ""));
    let slim_mode = query
        .split('&')
        .any(|kv| kv == "slim=1" || kv == "slim=true");
    let no_screenshots_mode = no_screenshots.load(Ordering::Relaxed)
        || query
            .split('&')
            .any(|kv| kv == "no_screenshots=1" || kv == "no_screenshots=true" || kv == "text_only=1");

    // Optional constant-time Bearer token check (env var or Settings token).
    // Leave GET /health accessible for local liveness checks.
    if !(method == "GET" && path == "/health") && method != "OPTIONS" {
        let configured_token = auth_token
            .lock()
            .ok()
            .and_then(|g| g.clone())
            .filter(|s| !s.is_empty())
            .or_else(|| std::env::var("SAMARIUM_MCP_TOKEN").ok().filter(|s| !s.is_empty()));
        if !bearer_authorized(auth_header.as_deref(), configured_token.as_deref()) {
            send_http_json(
                &mut stream,
                "401 Unauthorized",
                r#"{"error":"missing or invalid Bearer token"}"#,
                allowed_origin,
            );
            return;
        }
    }

    let body = if let Some(end) = header_end {
        let slice_end = (end + content_length).min(raw.len());
        String::from_utf8_lossy(&raw[end..slice_end]).trim().to_string()
    } else {
        String::new()
    };
    let body = body.as_str();

    let (status, response_json) = match (method, path) {
        ("GET", "/health") => (
            "200 OK",
            json!({
                "status": "ok",
                "browser": "Samarium",
                "version": env!("CARGO_PKG_VERSION"),
                "mcp_endpoint": "/mcp"
            }),
        ),
        ("GET", "/tabs") => {
            let snap = snapshot.lock().unwrap_or_else(|e| e.into_inner());
            ("200 OK", json!({ "tabs": snap.tabs }))
        }
        ("GET", "/page/text") => {
            let snap = snapshot.lock().unwrap_or_else(|e| e.into_inner());
            (
                "200 OK",
                json!({
                    "url": snap.active_url,
                    "title": snap.active_title,
                    "text": snap.active_text
                }),
            )
        }
        ("GET", "/page/links") => {
            let snap = snapshot.lock().unwrap_or_else(|e| e.into_inner());
            ("200 OK", json!({ "links": snap.active_links }))
        }
        ("POST", "/open") => {
            let val: Value = serde_json::from_str(body).unwrap_or_default();
            if let Some(url) = val["url"].as_str() {
                let engine = val["engine"].as_str().map(str::to_string);
                let _ = cmd_tx.send(RemoteCommand::OpenTab {
                    url: url.to_string(),
                    engine,
                });
                wake_ui();
                ("200 OK", json!({ "ok": true, "opened": url }))
            } else {
                ("400 Bad Request", json!({ "error": "missing url" }))
            }
        }
        ("POST", "/navigate") => {
            let val: Value = serde_json::from_str(body).unwrap_or_default();
            if let Some(url) = val["url"].as_str() {
                let engine = val["engine"].as_str().map(str::to_string);
                let _ = cmd_tx.send(RemoteCommand::Navigate {
                    url: url.to_string(),
                    engine,
                });
                wake_ui();
                ("200 OK", json!({ "ok": true, "navigated": url }))
            } else {
                ("400 Bad Request", json!({ "error": "missing url" }))
            }
        }
        ("POST", "/eval") => {
            let val: Value = serde_json::from_str(body).unwrap_or_default();
            if let Some(code) = val["code"].as_str() {
                let (rtx, rrx) = mpsc::sync_channel(1);
                let _ = cmd_tx.send(RemoteCommand::EvalJs {
                    code: code.to_string(),
                    timeout_ms: 5000,
                    reply: rtx,
                });
                wake_ui();
                match rrx.recv_timeout(Duration::from_secs(6)) {
                    Ok(McpToolReply::Text(res)) => ("200 OK", json!({ "ok": true, "result": res })),
                    Ok(McpToolReply::Error(e)) => ("200 OK", json!({ "ok": false, "error": e })),
                    _ => ("200 OK", json!({ "ok": true, "result": null })),
                }
            } else {
                ("400 Bad Request", json!({ "error": "missing code" }))
            }
        }
        ("POST", "/close") => {
            let val: Value = serde_json::from_str(body).unwrap_or_default();
            let tab_id = val["tab_id"].as_u64();
            let _ = cmd_tx.send(RemoteCommand::CloseTab(tab_id));
            wake_ui();
            ("200 OK", json!({ "ok": true }))
        }
        ("POST", "/screenshot") => {
            let (rtx, rrx) = mpsc::sync_channel(1);
            let _ = cmd_tx.send(RemoteCommand::TakeScreenshot {
                save_to_disk: true,
                reply: rtx,
            });
            wake_ui();
            match rrx.recv_timeout(Duration::from_secs(10)) {
                Ok(McpToolReply::ImagePng { caption, .. }) => {
                    ("200 OK", json!({ "ok": true, "message": caption }))
                }
                Ok(McpToolReply::Text(msg)) => ("200 OK", json!({ "ok": true, "message": msg })),
                Ok(McpToolReply::Error(e)) => ("500 Internal Server Error", json!({ "ok": false, "error": e })),
                Err(_) => ("504 Gateway Timeout", json!({ "ok": false, "error": "screenshot timed out" })),
            }
        }
        ("OPTIONS", "/mcp") => {
            let cors_hdr = match allowed_origin {
                Some(orig) => format!("Access-Control-Allow-Origin: {orig}\r\nVary: Origin\r\n"),
                None => String::new(),
            };
            let http_resp = format!(
                "HTTP/1.1 204 No Content\r\n{cors_hdr}Access-Control-Allow-Methods: GET, POST, OPTIONS\r\nAccess-Control-Allow-Headers: Content-Type, Mcp-Session-Id, Authorization\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            );
            let _ = stream.write_all(http_resp.as_bytes());
            return;
        }
        ("GET", "/mcp") => (
            "200 OK",
            json!({
                "name": "samarium-browser",
                "version": env!("CARGO_PKG_VERSION"),
                "transport": ["streamable-http", "stdio"],
                "endpoint": "/mcp",
                "slim": slim_mode,
                "status": "ready"
            }),
        ),
        ("POST", "/mcp") => {
            if let Some(ct) = &content_type_header {
                let media_type = ct.split(';').next().unwrap_or("").trim();
                if !media_type.eq_ignore_ascii_case("application/json") {
                    send_http_json(
                        &mut stream,
                        "415 Unsupported Media Type",
                        r#"{"error":"Content-Type must be application/json"}"#,
                        allowed_origin,
                    );
                    return;
                }
            }
            match handle_mcp_jsonrpc_full(body, &snapshot, &cmd_tx, &*wake_ui, slim_mode, no_screenshots_mode) {
                Some(rpc_resp) => ("200 OK", rpc_resp),
                None => {
                    let cors_hdr = match allowed_origin {
                        Some(orig) => format!("Access-Control-Allow-Origin: {orig}\r\nVary: Origin\r\n"),
                        None => String::new(),
                    };
                    let http_resp = format!(
                        "HTTP/1.1 202 Accepted\r\n{cors_hdr}Content-Length: 0\r\nConnection: close\r\n\r\n"
                    );
                    let _ = stream.write_all(http_resp.as_bytes());
                    return;
                }
            }
        }
        _ => ("404 Not Found", json!({ "error": "unknown endpoint" })),
    };

    let payload = serde_json::to_string(&response_json).unwrap_or_else(|_| "{}".to_string());
    send_http_json(&mut stream, status, &payload, allowed_origin);
}

pub fn mcp_tools_list() -> Value {
    mcp_tools_list_filtered(false)
}

/// Returns the MCP tool schemas; when `slim` is true, advertises only the 9 core agent tools
/// to conserve LLM context tokens while keeping all tools callable by name.
pub fn mcp_tools_list_filtered(slim: bool) -> Value {
    mcp_tools_list_with_options(slim, false)
}

/// Returns the MCP tool schemas with optional `slim` (core tools only) and `no_screenshots`
/// (omits `samarium_screenshot` completely for zero-image token usage).
pub fn mcp_tools_list_with_options(slim: bool, no_screenshots: bool) -> Value {
    let all_tools = vec![
        json!({
            "name": "samarium_snapshot",
            "description": "PREFERRED DEFAULT for navigation & interaction (fast, ~500 tokens). Capture an ARIA-style interactive page snapshot with URL, title, numbered element refs ([e1], [e2], ...) for click/type/select, and visible text (skips hidden elements and password values).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "max_chars": { "type": "integer", "description": "Maximum characters to return (default 4000)" }
                }
            }
        }),
        json!({
            "name": "samarium_markdown",
            "description": "PREFERRED DEFAULT for reading articles & docs (low tokens). Extract the active page as clean structured Markdown (headings, links, code blocks, lists, tables; strips scripts/styles/tracking pixels).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "max_chars": { "type": "integer", "description": "Maximum characters to return (default 12000)" }
                }
            }
        }),
        json!({
            "name": "samarium_list_tabs",
            "description": "List all open tabs in Samarium Browser",
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "samarium_open_tab",
            "description": "Open a new tab at the given URL. Optional engine: 'auto' (default), 'rust' (fast low-RAM engine for static/docs pages), or 'webview2' (full Chromium engine for SPAs).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "url": { "type": "string" },
                    "engine": { "type": "string", "enum": ["auto", "rust", "webview2"] }
                },
                "required": ["url"]
            }
        }),
        json!({
            "name": "samarium_navigate",
            "description": "Navigate the active tab in Samarium Browser to a URL or search query. Optional engine: 'auto', 'rust', or 'webview2'.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "url": { "type": "string" },
                    "engine": { "type": "string", "enum": ["auto", "rust", "webview2"] }
                },
                "required": ["url"]
            }
        }),
        json!({
            "name": "samarium_switch_tab",
            "description": "Switch the active tab in Samarium Browser by tab_id",
            "inputSchema": {
                "type": "object",
                "properties": { "tab_id": { "type": "integer" } },
                "required": ["tab_id"]
            }
        }),
        json!({
            "name": "samarium_get_page_content",
            "description": "Read the active tab's URL, title, and extracted Markdown/text content",
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "samarium_get_page_links",
            "description": "List clickable links on the active page",
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "samarium_eval_js",
            "description": "Execute JavaScript in the active tab (awaits Promises) and return the serialized result or error.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "code": { "type": "string" },
                    "timeout_ms": { "type": "integer", "description": "Execution timeout in ms (default 5000, max 15000)" }
                },
                "required": ["code"]
            }
        }),
        json!({
            "name": "samarium_close_tab",
            "description": "Close a tab by ID (or the active tab if omitted)",
            "inputSchema": {
                "type": "object",
                "properties": { "tab_id": { "type": "integer" } }
            }
        }),
        json!({
            "name": "samarium_screenshot",
            "description": "EXPENSIVE (high token usage, ~2000+ tokens/image). Use ONLY when visual/CSS/layout inspection is explicitly needed. For normal navigation, clicking, or reading, ALWAYS prefer `samarium_snapshot` or `samarium_markdown` instead.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "save_to_disk": { "type": "boolean", "description": "Also save PNG file to Pictures/Samarium (default true)" }
                }
            }
        }),
        json!({
            "name": "samarium_click",
            "description": "Click an element in the active tab by snapshot ref (e.g. 'e3') or CSS selector.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "target": { "type": "string", "description": "Snapshot ref like 'e3' or CSS selector" },
                    "selector": { "type": "string", "description": "Alias for target (CSS selector or ref)" }
                }
            }
        }),
        json!({
            "name": "samarium_type",
            "description": "Focus and type text into an input in the active tab by snapshot ref (e.g. 'e2') or CSS selector, firing SPA input/change events.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "target": { "type": "string", "description": "Snapshot ref like 'e2' or CSS selector" },
                    "selector": { "type": "string", "description": "Alias for target" },
                    "text": { "type": "string" },
                    "submit": { "type": "boolean" },
                    "clear_first": { "type": "boolean", "description": "Replace existing value (default true)" }
                },
                "required": ["text"]
            }
        }),
        json!({
            "name": "samarium_fill_form",
            "description": "Fill multiple form fields at once (object mapping ref/selector -> value) and optionally submit.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "fields": { "type": "object", "additionalProperties": { "type": "string" } },
                    "submit": { "type": "boolean" }
                },
                "required": ["fields"]
            }
        }),
        json!({
            "name": "samarium_press_key",
            "description": "Dispatch a keyboard key press (e.g. 'Enter', 'Escape', 'Tab', 'ArrowDown') on the focused element or optional target.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "key": { "type": "string" },
                    "target": { "type": "string" },
                    "selector": { "type": "string" }
                },
                "required": ["key"]
            }
        }),
        json!({
            "name": "samarium_select_option",
            "description": "Select an <option> inside a <select> element by ref/selector and option value or visible text.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "target": { "type": "string" },
                    "selector": { "type": "string" },
                    "value": { "type": "string" }
                },
                "required": ["value"]
            }
        }),
        json!({
            "name": "samarium_wait_for",
            "description": "Wait until a CSS selector or text string appears on the active page (up to timeout_ms, default 10000).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "selector": { "type": "string" },
                    "text": { "type": "string" },
                    "timeout_ms": { "type": "integer" }
                }
            }
        }),
        json!({
            "name": "samarium_scroll",
            "description": "Scroll the active page vertically by delta_y pixels (positive = down, negative = up)",
            "inputSchema": {
                "type": "object",
                "properties": { "delta_y": { "type": "integer" } },
                "required": ["delta_y"]
            }
        }),
        json!({
            "name": "samarium_console_messages",
            "description": "Return recent console.log/warn/error messages captured from the active tab",
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "samarium_network_requests",
            "description": "Return recent fetch/XHR/document network requests captured from the active tab",
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "samarium_export_pdf",
            "description": "Export the active page to a PDF file in Downloads (returns saved path or triggers print dialog for WebView2).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "filename": { "type": "string", "description": "Optional output PDF filename" }
                }
            }
        }),
        json!({
            "name": "samarium_wait_network_idle",
            "description": "Wait until the active page has no in-flight fetch/XHR requests for quiet_ms (default 500ms, max 15000ms).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "quiet_ms": { "type": "integer", "description": "Quiet period in ms (default 500)" },
                    "timeout_ms": { "type": "integer", "description": "Max wait timeout in ms (default 10000)" }
                }
            }
        }),
    ];

    const SLIM_ALLOW: &[&str] = &[
        "samarium_navigate",
        "samarium_snapshot",
        "samarium_markdown",
        "samarium_click",
        "samarium_type",
        "samarium_wait_for",
        "samarium_eval_js",
        "samarium_screenshot",
        "samarium_close_tab",
    ];
    let filtered: Vec<Value> = all_tools
        .into_iter()
        .filter(|t| {
            let name = t["name"].as_str().unwrap_or("");
            if no_screenshots && name == "samarium_screenshot" {
                return false;
            }
            if slim {
                SLIM_ALLOW.contains(&name)
            } else {
                true
            }
        })
        .collect();
    Value::Array(filtered)
}

fn await_reply(rrx: mpsc::Receiver<McpToolReply>, wait: Duration) -> McpToolReply {
    match rrx.recv_timeout(wait) {
        Ok(reply) => reply,
        Err(_) => McpToolReply::Error(format!(
            "Timed out waiting for active tab response after {}ms",
            wait.as_millis()
        )),
    }
}

/// Handles a JSON-RPC 2.0 MCP request; returns `None` for notifications (no response required).
pub fn handle_mcp_jsonrpc_opt(
    body: &str,
    snapshot: &Arc<Mutex<BrowserSnapshot>>,
    cmd_tx: &Sender<RemoteCommand>,
    wake_ui: &(dyn Fn() + Send + Sync),
) -> Option<Value> {
    handle_mcp_jsonrpc_with_opts(body, snapshot, cmd_tx, wake_ui, false)
}

pub fn handle_mcp_jsonrpc_with_opts(
    body: &str,
    snapshot: &Arc<Mutex<BrowserSnapshot>>,
    cmd_tx: &Sender<RemoteCommand>,
    wake_ui: &(dyn Fn() + Send + Sync),
    slim_mode: bool,
) -> Option<Value> {
    handle_mcp_jsonrpc_full(body, snapshot, cmd_tx, wake_ui, slim_mode, false)
}

pub fn handle_mcp_jsonrpc_full(
    body: &str,
    snapshot: &Arc<Mutex<BrowserSnapshot>>,
    cmd_tx: &Sender<RemoteCommand>,
    wake_ui: &(dyn Fn() + Send + Sync),
    slim_mode: bool,
    no_screenshots: bool,
) -> Option<Value> {
    let req: Value = match serde_json::from_str(body) {
        Ok(v) => v,
        Err(e) => {
            return Some(json!({
                "jsonrpc": "2.0",
                "id": Value::Null,
                "error": { "code": -32700, "message": format!("Parse error: {e}") }
            }));
        }
    };

    let method = req["method"].as_str().unwrap_or("");
    let has_id = req.get("id").is_some() && !req["id"].is_null();

    // JSON-RPC notifications (e.g. notifications/initialized from Claude Code / Codex / Cursor)
    if method.starts_with("notifications/") || !has_id {
        return None;
    }

    let id = req.get("id").cloned().unwrap_or(Value::Null);

    let resp = match method {
        "initialize" => {
            let client_proto = req["params"]["protocolVersion"]
                .as_str()
                .unwrap_or("2024-11-05");
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "protocolVersion": client_proto,
                    "serverInfo": { "name": "samarium-browser", "version": env!("CARGO_PKG_VERSION") },
                    "capabilities": { "tools": {} },
                    "instructions": MCP_SERVER_INSTRUCTIONS
                }
            })
        }
        "ping" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {}
        }),
        "resources/list" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": { "resources": [] }
        }),
        "prompts/list" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": { "prompts": [] }
        }),
        "tools/list" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "tools": mcp_tools_list_with_options(slim_mode, no_screenshots)
            }
        }),
        "tools/call" => {
            let tool_name = req["params"]["name"].as_str().unwrap_or("");
            let args = &req["params"]["arguments"];
            let target_arg = || {
                args["target"]
                    .as_str()
                    .or_else(|| args["selector"].as_str())
                    .unwrap_or("")
                    .trim()
                    .to_string()
            };

            let outcome: McpToolReply = match tool_name {
                "samarium_list_tabs" | "aether_list_tabs" => {
                    let snap = snapshot.lock().unwrap_or_else(|e| e.into_inner());
                    McpToolReply::Text(serde_json::to_string_pretty(&snap.tabs).unwrap_or_default())
                }
                "samarium_open_tab" | "aether_open_tab" => {
                    let url = args["url"].as_str().unwrap_or("samarium://newtab");
                    let engine = args["engine"].as_str().map(str::to_string);
                    let _ = cmd_tx.send(RemoteCommand::OpenTab {
                        url: url.to_string(),
                        engine: engine.clone(),
                    });
                    wake_ui();
                    McpToolReply::Text(match engine {
                        Some(eng) => format!("Opened new tab ({eng} engine): {url}"),
                        None => format!("Opened new tab: {url}"),
                    })
                }
                "samarium_navigate" | "aether_navigate" => {
                    let url = args["url"].as_str().unwrap_or("samarium://newtab");
                    let engine = args["engine"].as_str().map(str::to_string);
                    let _ = cmd_tx.send(RemoteCommand::Navigate {
                        url: url.to_string(),
                        engine,
                    });
                    wake_ui();
                    McpToolReply::Text(format!("Navigated active tab to: {url}"))
                }
                "samarium_switch_tab" => {
                    if let Some(tid) = args["tab_id"].as_u64() {
                        let _ = cmd_tx.send(RemoteCommand::SwitchTab(tid));
                        wake_ui();
                        McpToolReply::Text(format!("Switched to tab {tid}"))
                    } else {
                        McpToolReply::Error("Missing integer tab_id".to_string())
                    }
                }
                "samarium_snapshot" => {
                    let max_chars = args["max_chars"].as_u64().unwrap_or(4000).clamp(200, 32_000) as usize;
                    let (rtx, rrx) = mpsc::sync_channel(1);
                    let _ = cmd_tx.send(RemoteCommand::Snapshot { max_chars, reply: rtx });
                    wake_ui();
                    await_reply(rrx, Duration::from_secs(6))
                }
                "samarium_markdown" => {
                    let max_chars = args["max_chars"].as_u64().unwrap_or(12_000).clamp(200, 64_000) as usize;
                    let (rtx, rrx) = mpsc::sync_channel(1);
                    let _ = cmd_tx.send(RemoteCommand::GetMarkdown { max_chars, reply: rtx });
                    wake_ui();
                    await_reply(rrx, Duration::from_secs(6))
                }
                "samarium_get_page_content" | "aether_get_page_content" => {
                    let snap = snapshot.lock().unwrap_or_else(|e| e.into_inner());
                    McpToolReply::Text(format!(
                        "Title: {}\nURL: {}\n\n{}",
                        snap.active_title, snap.active_url, snap.active_text
                    ))
                }
                "samarium_get_page_links" | "aether_get_page_links" => {
                    let snap = snapshot.lock().unwrap_or_else(|e| e.into_inner());
                    McpToolReply::Text(
                        serde_json::to_string_pretty(&snap.active_links).unwrap_or_default(),
                    )
                }
                "samarium_eval_js" | "aether_eval_js" => {
                    let code = args["code"].as_str().unwrap_or("");
                    let timeout_ms = args["timeout_ms"].as_u64().unwrap_or(5000).clamp(500, 15_000);
                    let (rtx, rrx) = mpsc::sync_channel(1);
                    let _ = cmd_tx.send(RemoteCommand::EvalJs {
                        code: code.to_string(),
                        timeout_ms,
                        reply: rtx,
                    });
                    wake_ui();
                    await_reply(rrx, Duration::from_millis(timeout_ms + 1500))
                }
                "samarium_close_tab" | "aether_close_tab" => {
                    let tid = args["tab_id"].as_u64();
                    let _ = cmd_tx.send(RemoteCommand::CloseTab(tid));
                    wake_ui();
                    McpToolReply::Text("Closed tab.".to_string())
                }
                "samarium_screenshot" | "aether_screenshot" => {
                    if no_screenshots {
                        McpToolReply::Error("Screenshots are disabled (text-only token-saver mode). Use `samarium_snapshot` or `samarium_markdown` instead.".to_string())
                    } else {
                        let save_to_disk = args["save_to_disk"].as_bool().unwrap_or(true);
                        let (rtx, rrx) = mpsc::sync_channel(1);
                        let _ = cmd_tx.send(RemoteCommand::TakeScreenshot {
                            save_to_disk,
                            reply: rtx,
                        });
                        wake_ui();
                        await_reply(rrx, Duration::from_secs(12))
                    }
                }
                "samarium_click" | "aether_click" => {
                    let target = target_arg();
                    if target.is_empty() {
                        McpToolReply::Error("Missing target or selector".to_string())
                    } else {
                        let (rtx, rrx) = mpsc::sync_channel(1);
                        let _ = cmd_tx.send(RemoteCommand::ClickTarget { target, reply: rtx });
                        wake_ui();
                        await_reply(rrx, Duration::from_secs(6))
                    }
                }
                "samarium_type" | "aether_type" => {
                    let target = target_arg();
                    let text = args["text"].as_str().unwrap_or("").to_string();
                    let submit = args["submit"].as_bool().unwrap_or(false);
                    let clear_first = args["clear_first"].as_bool().unwrap_or(true);
                    if target.is_empty() {
                        McpToolReply::Error("Missing target or selector".to_string())
                    } else {
                        let (rtx, rrx) = mpsc::sync_channel(1);
                        let _ = cmd_tx.send(RemoteCommand::TypeTarget {
                            target,
                            text,
                            submit,
                            clear_first,
                            reply: rtx,
                        });
                        wake_ui();
                        await_reply(rrx, Duration::from_secs(6))
                    }
                }
                "samarium_fill_form" => {
                    let mut fields = Vec::new();
                    if let Some(obj) = args["fields"].as_object() {
                        for (k, v) in obj {
                            fields.push((k.clone(), v.as_str().unwrap_or(&v.to_string()).to_string()));
                        }
                    }
                    let submit = args["submit"].as_bool().unwrap_or(false);
                    if fields.is_empty() {
                        McpToolReply::Error("Missing non-empty fields object".to_string())
                    } else {
                        let (rtx, rrx) = mpsc::sync_channel(1);
                        let _ = cmd_tx.send(RemoteCommand::FillForm {
                            fields,
                            submit,
                            reply: rtx,
                        });
                        wake_ui();
                        await_reply(rrx, Duration::from_secs(6))
                    }
                }
                "samarium_press_key" => {
                    let key = args["key"].as_str().unwrap_or("").to_string();
                    let t = target_arg();
                    let target = if t.is_empty() { None } else { Some(t) };
                    if key.is_empty() {
                        McpToolReply::Error("Missing key".to_string())
                    } else {
                        let (rtx, rrx) = mpsc::sync_channel(1);
                        let _ = cmd_tx.send(RemoteCommand::PressKey {
                            key,
                            target,
                            reply: rtx,
                        });
                        wake_ui();
                        await_reply(rrx, Duration::from_secs(6))
                    }
                }
                "samarium_select_option" => {
                    let target = target_arg();
                    let value = args["value"].as_str().unwrap_or("").to_string();
                    if target.is_empty() {
                        McpToolReply::Error("Missing target or selector".to_string())
                    } else {
                        let (rtx, rrx) = mpsc::sync_channel(1);
                        let _ = cmd_tx.send(RemoteCommand::SelectOption {
                            target,
                            value,
                            reply: rtx,
                        });
                        wake_ui();
                        await_reply(rrx, Duration::from_secs(6))
                    }
                }
                "samarium_wait_for" => {
                    let selector = args["selector"].as_str().map(str::to_string);
                    let text = args["text"].as_str().map(str::to_string);
                    let timeout_ms = args["timeout_ms"].as_u64().unwrap_or(10_000).clamp(200, 30_000);
                    if selector.is_none() && text.is_none() {
                        McpToolReply::Error("Provide selector or text to wait for".to_string())
                    } else {
                        let (rtx, rrx) = mpsc::sync_channel(1);
                        let _ = cmd_tx.send(RemoteCommand::WaitFor {
                            selector,
                            text,
                            timeout_ms,
                            reply: rtx,
                        });
                        wake_ui();
                        await_reply(rrx, Duration::from_millis(timeout_ms + 2000))
                    }
                }
                "samarium_scroll" | "aether_scroll" => {
                    let dy = args["delta_y"].as_i64().unwrap_or(400) as i32;
                    let _ = cmd_tx.send(RemoteCommand::ScrollPage(dy));
                    wake_ui();
                    McpToolReply::Text(format!("Scrolled page by {dy}px"))
                }
                "samarium_console_messages" => {
                    let (rtx, rrx) = mpsc::sync_channel(1);
                    let _ = cmd_tx.send(RemoteCommand::GetConsoleMessages { reply: rtx });
                    wake_ui();
                    await_reply(rrx, Duration::from_secs(6))
                }
                "samarium_network_requests" => {
                    let (rtx, rrx) = mpsc::sync_channel(1);
                    let _ = cmd_tx.send(RemoteCommand::GetNetworkRequests { reply: rtx });
                    wake_ui();
                    await_reply(rrx, Duration::from_secs(6))
                }
                "samarium_export_pdf" => {
                    let filename = args["filename"].as_str().map(str::to_string);
                    let (rtx, rrx) = mpsc::sync_channel(1);
                    let _ = cmd_tx.send(RemoteCommand::ExportPdf { filename, reply: rtx });
                    wake_ui();
                    await_reply(rrx, Duration::from_secs(8))
                }
                "samarium_wait_network_idle" => {
                    let quiet_ms = args["quiet_ms"].as_u64().unwrap_or(500).clamp(100, 5000);
                    let timeout_ms = args["timeout_ms"].as_u64().unwrap_or(10_000).clamp(500, 15_000);
                    let (rtx, rrx) = mpsc::sync_channel(1);
                    let _ = cmd_tx.send(RemoteCommand::WaitNetworkIdle {
                        quiet_ms,
                        timeout_ms,
                        reply: rtx,
                    });
                    wake_ui();
                    await_reply(rrx, Duration::from_millis(timeout_ms + 2000))
                }
                other => McpToolReply::Error(format!("Unknown tool: {other}")),
            };

            match outcome {
                McpToolReply::Text(text_result) => json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "content": [{ "type": "text", "text": text_result }]
                    }
                }),
                McpToolReply::ImagePng { base64_png, caption } => json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "content": [
                            { "type": "image", "data": base64_png, "mimeType": "image/png" },
                            { "type": "text", "text": caption }
                        ]
                    }
                }),
                McpToolReply::Error(err_msg) => json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "isError": true,
                        "content": [{ "type": "text", "text": err_msg }]
                    }
                }),
            }
        }
        _ => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {}
        }),
    };

    Some(resp)
}

pub fn handle_mcp_jsonrpc(
    body: &str,
    snapshot: &Arc<Mutex<BrowserSnapshot>>,
    cmd_tx: &Sender<RemoteCommand>,
    wake_ui: &(dyn Fn() + Send + Sync),
) -> Value {
    handle_mcp_jsonrpc_opt(body, snapshot, cmd_tx, wake_ui).unwrap_or_else(|| {
        json!({ "jsonrpc": "2.0", "result": {} })
    })
}

/// Runs a standard MCP stdio-to-HTTP bridge (`samarium.exe --mcp-stdio [--slim] [--no-screenshots]`)
/// so Claude Code, Claude Desktop, Codex CLI, Cursor, Windsurf, Gemini CLI, and any MCP client can
/// connect directly over stdio.
pub fn run_mcp_stdio_bridge(port: u16, slim: bool, no_screenshots: bool) {
    use std::io::BufRead;

    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(35))
        .build()
        .ok();
    let mut params = Vec::new();
    if slim {
        params.push("slim=1");
    }
    if no_screenshots {
        params.push("no_screenshots=1");
    }
    let endpoint = if params.is_empty() {
        format!("http://127.0.0.1:{port}/mcp")
    } else {
        format!("http://127.0.0.1:{port}/mcp?{}", params.join("&"))
    };
    let bearer_token = std::env::var("SAMARIUM_MCP_TOKEN")
        .ok()
        .filter(|s| !s.trim().is_empty());

    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        let req: Value = match serde_json::from_str(trimmed) {
            Ok(v) => v,
            Err(e) => {
                let err_resp = json!({
                    "jsonrpc": "2.0",
                    "id": Value::Null,
                    "error": { "code": -32700, "message": format!("Parse error: {e}") }
                });
                let _ = writeln!(stdout, "{err_resp}");
                let _ = stdout.flush();
                continue;
            }
        };

        let method = req["method"].as_str().unwrap_or("");
        let has_id = req.get("id").is_some() && !req["id"].is_null();
        if method.starts_with("notifications/") || !has_id {
            continue;
        }
        let id = req.get("id").cloned().unwrap_or(Value::Null);

        // Try forwarding to the live Samarium browser instance first
        let forwarded = client.as_ref().and_then(|c| {
            let mut rb = c
                .post(&endpoint)
                .header("Content-Type", "application/json")
                .body(trimmed.to_string());
            if let Some(tok) = &bearer_token {
                rb = rb.header("Authorization", format!("Bearer {tok}"));
            }
            rb.send()
                .ok()
                .and_then(|r| r.text().ok())
                .filter(|t| !t.trim().is_empty())
        });

        let out_str = if let Some(resp_text) = forwarded {
            resp_text
        } else {
            // Fallback so handshake & tool discovery succeed even before Samarium GUI is launched
            let fallback = match method {
                "initialize" => {
                    let client_proto = req["params"]["protocolVersion"]
                        .as_str()
                        .unwrap_or("2024-11-05");
                    json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": {
                            "protocolVersion": client_proto,
                            "serverInfo": { "name": "samarium-browser", "version": env!("CARGO_PKG_VERSION") },
                            "capabilities": { "tools": {} }
                        }
                    })
                }
                "ping" => json!({ "jsonrpc": "2.0", "id": id, "result": {} }),
                "resources/list" => json!({ "jsonrpc": "2.0", "id": id, "result": { "resources": [] } }),
                "prompts/list" => json!({ "jsonrpc": "2.0", "id": id, "result": { "prompts": [] } }),
                "tools/list" => json!({ "jsonrpc": "2.0", "id": id, "result": { "tools": mcp_tools_list_with_options(slim, no_screenshots) } }),
                "tools/call" => json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "isError": true,
                        "content": [{
                            "type": "text",
                            "text": format!("Samarium Browser is not running on 127.0.0.1:{port}. Launch samarium.exe first and retry.")
                        }]
                    }
                }),
                _ => json!({ "jsonrpc": "2.0", "id": id, "result": {} }),
            };
            fallback.to_string()
        };

        let _ = writeln!(stdout, "{out_str}");
        let _ = stdout.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn mcp_jsonrpc_lists_tools_and_dispatches_open() {
        let snap = Arc::new(Mutex::new(BrowserSnapshot::default()));
        let (tx, rx) = mpsc::channel();
        let wake = || {};

        let list_resp = handle_mcp_jsonrpc(
            r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#,
            &snap,
            &tx,
            &wake,
        );
        assert!(list_resp["result"]["tools"].as_array().unwrap().len() >= 22);

        let compressed = compress_ax_tree(
            "Title: Demo\nURL: https://example.com\n\nInteractive Elements:\n[e1] button \"Submit\"\n[e2] link \"Docs\" -> https://docs.rs",
            200,
        );
        assert!(compressed.contains("btn:\"Submit\""));
        assert!(compressed.contains("lnk:\"Docs\""));

        let slim_resp = handle_mcp_jsonrpc_with_opts(
            r#"{"jsonrpc":"2.0","id":11,"method":"tools/list"}"#,
            &snap,
            &tx,
            &wake,
            true,
        )
        .unwrap();
        assert_eq!(slim_resp["result"]["tools"].as_array().unwrap().len(), 9);

        let call_resp = handle_mcp_jsonrpc(
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"samarium_open_tab","arguments":{"url":"https://example.com","engine":"rust"}}}"#,
            &snap,
            &tx,
            &wake,
        );
        assert!(call_resp["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("example.com"));
        assert!(matches!(
            rx.try_recv().unwrap(),
            RemoteCommand::OpenTab { url, engine } if url == "https://example.com" && engine.as_deref() == Some("rust")
        ));
    }

    #[test]
    fn bearer_and_constant_time_auth_checks() {
        assert!(bearer_authorized(None, None));
        assert!(bearer_authorized(Some("Bearer secret-123"), Some("secret-123")));
        assert!(!bearer_authorized(Some("Bearer wrong"), Some("secret-123")));
        assert!(!bearer_authorized(None, Some("secret-123")));
        assert!(!origin_allowed("https://evil.example"));
    }

    #[test]
    fn mcp_instructions_and_no_screenshots_mode() {
        let snap = Arc::new(Mutex::new(BrowserSnapshot::default()));
        let (tx, _rx) = mpsc::channel();
        let wake = || {};

        let init = handle_mcp_jsonrpc_full(
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26"}}"#,
            &snap,
            &tx,
            &wake,
            false,
            true,
        )
        .unwrap();
        assert!(init["result"]["instructions"]
            .as_str()
            .unwrap()
            .contains("samarium_snapshot"));

        let list = handle_mcp_jsonrpc_full(
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
            &snap,
            &tx,
            &wake,
            true,
            true,
        )
        .unwrap();
        let tools = list["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 8);
        assert!(tools.iter().all(|t| t["name"] != "samarium_screenshot"));

        let blocked = handle_mcp_jsonrpc_full(
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"samarium_screenshot"}}"#,
            &snap,
            &tx,
            &wake,
            false,
            true,
        )
        .unwrap();
        assert_eq!(blocked["result"]["isError"], true);
    }
}
