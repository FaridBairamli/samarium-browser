use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, TcpListener, TcpStream};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::Duration;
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
pub enum RemoteCommand {
    OpenTab(String),
    Navigate(String),
    CloseTab(Option<u64>),
    EvalJs(String),
    SwitchTab(u64),
    TakeScreenshot,
    ClickSelector(String),
    TypeSelector { selector: String, text: String, submit: bool },
    ScrollPage(i32),
}

pub struct ControlServerHandle {
    pub port: u16,
    pub running: bool,
}

/// Start Samarium's local HTTP + MCP JSON-RPC 2.0 server for AI agent remote control.
pub fn start_control_server(
    port: u16,
    snapshot: Arc<Mutex<BrowserSnapshot>>,
    cmd_tx: Sender<RemoteCommand>,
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
            let wake = wake_ui.clone();
            std::thread::spawn(move || {
                handle_connection(stream, snap, tx, wake);
            });
        }
    });

    ControlServerHandle {
        port,
        running: true,
    }
}

fn handle_connection(
    mut stream: TcpStream,
    snapshot: Arc<Mutex<BrowserSnapshot>>,
    cmd_tx: Sender<RemoteCommand>,
    wake_ui: Arc<dyn Fn() + Send + Sync>,
) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
    let mut raw = Vec::with_capacity(4096);
    let mut chunk = [0u8; 4096];
    let mut header_end: Option<usize> = None;
    let mut content_length: usize = 0;
    let mut sent_continue = false;

    loop {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                raw.extend_from_slice(&chunk[..n]);
                if header_end.is_none() {
                    if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                        let end = pos + 4;
                        header_end = Some(end);
                        let headers_str = String::from_utf8_lossy(&raw[..pos]);
                        for line in headers_str.lines() {
                            if let Some((k, v)) = line.split_once(':') {
                                if k.trim().eq_ignore_ascii_case("content-length") {
                                    content_length = v.trim().parse().unwrap_or(0);
                                }
                                if !sent_continue
                                    && k.trim().eq_ignore_ascii_case("expect")
                                    && v.to_ascii_lowercase().contains("100-continue")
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
                }
                if raw.len() > 512 * 1024 {
                    break;
                }
            }
            Err(_) => break,
        }
    }

    if raw.is_empty() {
        return;
    }
    let req_str = String::from_utf8_lossy(&raw);
    let mut lines = req_str.lines();
    let request_line = lines.next().unwrap_or("");
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("GET");
    let path = parts.next().unwrap_or("/");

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
            let snap = snapshot.lock().unwrap();
            ("200 OK", json!({ "tabs": snap.tabs }))
        }
        ("GET", "/page/text") => {
            let snap = snapshot.lock().unwrap();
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
            let snap = snapshot.lock().unwrap();
            ("200 OK", json!({ "links": snap.active_links }))
        }
        ("POST", "/open") => {
            let val: Value = serde_json::from_str(body).unwrap_or_default();
            if let Some(url) = val["url"].as_str() {
                let _ = cmd_tx.send(RemoteCommand::OpenTab(url.to_string()));
                wake_ui();
                ("200 OK", json!({ "ok": true, "opened": url }))
            } else {
                ("400 Bad Request", json!({ "error": "missing url" }))
            }
        }
        ("POST", "/navigate") => {
            let val: Value = serde_json::from_str(body).unwrap_or_default();
            if let Some(url) = val["url"].as_str() {
                let _ = cmd_tx.send(RemoteCommand::Navigate(url.to_string()));
                wake_ui();
                ("200 OK", json!({ "ok": true, "navigated": url }))
            } else {
                ("400 Bad Request", json!({ "error": "missing url" }))
            }
        }
        ("POST", "/eval") => {
            let val: Value = serde_json::from_str(body).unwrap_or_default();
            if let Some(code) = val["code"].as_str() {
                let _ = cmd_tx.send(RemoteCommand::EvalJs(code.to_string()));
                wake_ui();
                ("200 OK", json!({ "ok": true }))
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
            let _ = cmd_tx.send(RemoteCommand::TakeScreenshot);
            wake_ui();
            ("200 OK", json!({ "ok": true }))
        }
        ("OPTIONS", "/mcp") => {
            let http_resp = "HTTP/1.1 204 No Content\r\n\
                Access-Control-Allow-Origin: *\r\n\
                Access-Control-Allow-Methods: GET, POST, OPTIONS\r\n\
                Access-Control-Allow-Headers: Content-Type, Mcp-Session-Id, Authorization\r\n\
                Content-Length: 0\r\n\
                Connection: close\r\n\r\n";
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
                "status": "ready"
            }),
        ),
        ("POST", "/mcp") => {
            match handle_mcp_jsonrpc_opt(body, &snapshot, &cmd_tx, &*wake_ui) {
                Some(rpc_resp) => ("200 OK", rpc_resp),
                None => {
                    let http_resp = "HTTP/1.1 202 Accepted\r\n\
                        Access-Control-Allow-Origin: *\r\n\
                        Content-Length: 0\r\n\
                        Connection: close\r\n\r\n";
                    let _ = stream.write_all(http_resp.as_bytes());
                    return;
                }
            }
        }
        _ => ("404 Not Found", json!({ "error": "unknown endpoint" })),
    };

    let payload = serde_json::to_string(&response_json).unwrap_or_else(|_| "{}".to_string());
    let http_resp = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nAccess-Control-Allow-Origin: *\r\nAccess-Control-Allow-Headers: Content-Type, Mcp-Session-Id, Authorization\r\nMcp-Session-Id: samarium-local-session\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
        payload.len()
    );
    let _ = stream.write_all(http_resp.as_bytes());
}

pub fn mcp_tools_list() -> Value {
    json!([
        {
            "name": "samarium_list_tabs",
            "description": "List all open tabs in Samarium Browser",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "samarium_open_tab",
            "description": "Open a new tab at the given URL in Samarium Browser",
            "inputSchema": {
                "type": "object",
                "properties": { "url": { "type": "string" } },
                "required": ["url"]
            }
        },
        {
            "name": "samarium_navigate",
            "description": "Navigate the active tab in Samarium Browser to a URL or search query",
            "inputSchema": {
                "type": "object",
                "properties": { "url": { "type": "string" } },
                "required": ["url"]
            }
        },
        {
            "name": "samarium_get_page_content",
            "description": "Read the active tab's URL, title, and extracted text content",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "samarium_get_page_links",
            "description": "List clickable links on the active page",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "samarium_eval_js",
            "description": "Execute JavaScript in the active tab via Samarium's JS runtime",
            "inputSchema": {
                "type": "object",
                "properties": { "code": { "type": "string" } },
                "required": ["code"]
            }
        },
        {
            "name": "samarium_close_tab",
            "description": "Close a tab by ID (or the active tab if omitted)",
            "inputSchema": {
                "type": "object",
                "properties": { "tab_id": { "type": "integer" } }
            }
        },
        {
            "name": "samarium_screenshot",
            "description": "Capture a PNG screenshot of the Samarium Browser window (saved to Pictures/Samarium)",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "samarium_click",
            "description": "Click an element matching a CSS selector in the active tab",
            "inputSchema": {
                "type": "object",
                "properties": { "selector": { "type": "string" } },
                "required": ["selector"]
            }
        },
        {
            "name": "samarium_type",
            "description": "Focus and type text into an input matching a CSS selector in the active tab",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "selector": { "type": "string" },
                    "text": { "type": "string" },
                    "submit": { "type": "boolean" }
                },
                "required": ["selector", "text"]
            }
        },
        {
            "name": "samarium_scroll",
            "description": "Scroll the active page vertically by delta_y pixels (positive = down, negative = up)",
            "inputSchema": {
                "type": "object",
                "properties": { "delta_y": { "type": "integer" } },
                "required": ["delta_y"]
            }
        }
    ])
}

/// Handles a JSON-RPC 2.0 MCP request; returns `None` for notifications (no response required).
pub fn handle_mcp_jsonrpc_opt(
    body: &str,
    snapshot: &Arc<Mutex<BrowserSnapshot>>,
    cmd_tx: &Sender<RemoteCommand>,
    wake_ui: &(dyn Fn() + Send + Sync),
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
                    "capabilities": { "tools": {} }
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
                "tools": mcp_tools_list()
            }
        }),
        "tools/call" => {
            let tool_name = req["params"]["name"].as_str().unwrap_or("");
            let args = &req["params"]["arguments"];
            let text_result = match tool_name {
                "samarium_list_tabs" | "aether_list_tabs" => {
                    let snap = snapshot.lock().unwrap();
                    serde_json::to_string_pretty(&snap.tabs).unwrap_or_default()
                }
                "samarium_open_tab" | "aether_open_tab" => {
                    let url = args["url"].as_str().unwrap_or("samarium://newtab");
                    let _ = cmd_tx.send(RemoteCommand::OpenTab(url.to_string()));
                    wake_ui();
                    format!("Opened new tab: {url}")
                }
                "samarium_navigate" | "aether_navigate" => {
                    let url = args["url"].as_str().unwrap_or("samarium://newtab");
                    let _ = cmd_tx.send(RemoteCommand::Navigate(url.to_string()));
                    wake_ui();
                    format!("Navigated active tab to: {url}")
                }
                "samarium_get_page_content" | "aether_get_page_content" => {
                    let snap = snapshot.lock().unwrap();
                    format!(
                        "Title: {}\nURL: {}\n\n{}",
                        snap.active_title, snap.active_url, snap.active_text
                    )
                }
                "samarium_get_page_links" | "aether_get_page_links" => {
                    let snap = snapshot.lock().unwrap();
                    serde_json::to_string_pretty(&snap.active_links).unwrap_or_default()
                }
                "samarium_eval_js" | "aether_eval_js" => {
                    let code = args["code"].as_str().unwrap_or("");
                    let _ = cmd_tx.send(RemoteCommand::EvalJs(code.to_string()));
                    wake_ui();
                    "Dispatched JavaScript evaluation to active tab.".to_string()
                }
                "samarium_close_tab" | "aether_close_tab" => {
                    let tid = args["tab_id"].as_u64();
                    let _ = cmd_tx.send(RemoteCommand::CloseTab(tid));
                    wake_ui();
                    "Closed tab.".to_string()
                }
                "samarium_screenshot" | "aether_screenshot" => {
                    let _ = cmd_tx.send(RemoteCommand::TakeScreenshot);
                    wake_ui();
                    "Captured screenshot to Pictures\\Samarium.".to_string()
                }
                "samarium_click" | "aether_click" => {
                    let sel = args["selector"].as_str().unwrap_or("");
                    let _ = cmd_tx.send(RemoteCommand::ClickSelector(sel.to_string()));
                    wake_ui();
                    format!("Clicked selector: {sel}")
                }
                "samarium_type" | "aether_type" => {
                    let sel = args["selector"].as_str().unwrap_or("");
                    let text = args["text"].as_str().unwrap_or("");
                    let submit = args["submit"].as_bool().unwrap_or(false);
                    let _ = cmd_tx.send(RemoteCommand::TypeSelector {
                        selector: sel.to_string(),
                        text: text.to_string(),
                        submit,
                    });
                    wake_ui();
                    format!("Typed into selector: {sel}")
                }
                "samarium_scroll" | "aether_scroll" => {
                    let dy = args["delta_y"].as_i64().unwrap_or(400) as i32;
                    let _ = cmd_tx.send(RemoteCommand::ScrollPage(dy));
                    wake_ui();
                    format!("Scrolled page by {dy}px")
                }
                other => format!("Unknown tool: {other}"),
            };
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "content": [{ "type": "text", "text": text_result }]
                }
            })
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

/// Runs a standard MCP stdio-to-HTTP bridge (`samarium.exe --mcp-stdio`) so Claude Code,
/// Claude Desktop, Codex CLI, Cursor, Windsurf, Gemini CLI, and any MCP client can
/// connect directly over stdio.
pub fn run_mcp_stdio_bridge(port: u16) {
    use std::io::BufRead;

    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
        .ok();
    let endpoint = format!("http://127.0.0.1:{port}/mcp");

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
            c.post(&endpoint)
                .header("Content-Type", "application/json")
                .body(trimmed.to_string())
                .send()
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
                "tools/list" => json!({ "jsonrpc": "2.0", "id": id, "result": { "tools": mcp_tools_list() } }),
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
        assert!(list_resp["result"]["tools"].as_array().unwrap().len() >= 6);

        let call_resp = handle_mcp_jsonrpc(
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"samarium_open_tab","arguments":{"url":"https://example.com"}}}"#,
            &snap,
            &tx,
            &wake,
        );
        assert!(call_resp["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("example.com"));
        assert!(matches!(rx.try_recv().unwrap(), RemoteCommand::OpenTab(u) if u == "https://example.com"));
    }
}
