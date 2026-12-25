pub mod adblock;
pub mod disk_cache;
pub mod ssrf;

pub use adblock::AdBlocker;
pub use disk_cache::{DiskCacheEntry, DiskHttpCache};

/// Standard Windows Chrome User-Agent aligned with WebView2 so Samarium's custom Rust engine
/// doesn't leak a unique `CustomRustEngine` fingerprint or trigger unnecessary bot blocks.
pub const DEFAULT_USER_AGENT: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/134.0.0.0 Safari/537.36";

use reqwest::blocking::Client;
use reqwest::header::{ACCEPT, CONTENT_TYPE, USER_AGENT};
use std::collections::HashMap;
use std::io::Read;
use std::net::{IpAddr, Ipv4Addr};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use thiserror::Error;
use url::Url;

const MAX_RESPONSE_BYTES: u64 = 16 * 1024 * 1024; // 16 MB safety cap
const CACHE_TTL_SECS: u64 = 90;
const CACHE_MAX_ENTRIES: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchEngine {
    Brave,
    Google,
}

impl SearchEngine {
    pub fn name(&self) -> &'static str {
        match self {
            SearchEngine::Brave => "Brave Search",
            SearchEngine::Google => "Google",
        }
    }

    pub fn search_url(&self, query: &str) -> String {
        let encoded = percent_encode_query(query);
        match self {
            SearchEngine::Brave => format!("https://search.brave.com/search?q={encoded}"),
            SearchEngine::Google => format!("https://www.google.com/search?q={encoded}"),
        }
    }
}

#[derive(Debug, Error)]
pub enum NetError {
    #[error("Invalid URL: {0}")]
    InvalidUrl(String),
    #[error("Network request failed: {0}")]
    RequestFailed(String),
    #[error("I/O error while reading response: {0}")]
    Io(#[from] std::io::Error),
    #[error("Unsupported URL scheme: {0}")]
    UnsupportedScheme(String),
    #[error("Blocked by Private Network / SSRF shield: {0}")]
    BlockedPrivateNetwork(String),
}

fn format_reqwest_error(err: reqwest::Error) -> NetError {
    use std::error::Error;
    let mut msg = err.to_string();
    let mut source = err.source();
    while let Some(s) = source {
        msg.push_str(&format!("\n  caused by: {s}"));
        source = s.source();
    }
    NetError::RequestFailed(msg)
}

#[derive(Debug, Clone)]
pub struct FetchedDocument {
    pub final_url: String,
    pub status: u16,
    pub content_type: String,
    pub body: String,
    pub redirect_chain: Vec<(u16, String)>,
}

#[derive(Debug, Clone)]
pub struct DnsLookupResult {
    pub query: String,
    pub ipv4_addrs: Vec<String>,
    pub ipv6_addrs: Vec<String>,
    pub doh_ipv4: Option<String>,
    pub doh_provider: String,
    pub elapsed_ms: u64,
    pub error: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ProxyTestResult {
    pub proxy_url: String,
    pub reachable: bool,
    pub latency_ms: u64,
    pub status: u16,
    pub detail: String,
}

#[derive(Debug, Clone)]
pub struct TlsCertInfo {
    pub host: String,
    pub subject: String,
    pub issuer: String,
    pub valid_from: String,
    pub valid_to: String,
    pub thumbprint: String,
    pub protocol: String,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DohProvider {
    Off,
    Cloudflare,
    Quad9,
    Google,
}

impl DohProvider {
    pub fn name(&self) -> &'static str {
        match self {
            DohProvider::Off => "System DNS",
            DohProvider::Cloudflare => "Cloudflare (1.1.1.1)",
            DohProvider::Quad9 => "Quad9 (9.9.9.9)",
            DohProvider::Google => "Google (8.8.8.8)",
        }
    }

    pub fn endpoint(&self) -> Option<&'static str> {
        match self {
            DohProvider::Off => None,
            DohProvider::Cloudflare => Some("https://1.1.1.1/dns-query"),
            DohProvider::Quad9 => Some("https://9.9.9.9:5053/dns-query"),
            DohProvider::Google => Some("https://8.8.8.8/resolve"),
        }
    }
}

#[derive(Clone)]
pub struct HttpClient {
    client: Client,
    pub doh: DohProvider,
    pub block_third_party_cookies: bool,
    pub block_private_network: bool,
    pub bandwidth_limit_kbps: u32,
    pub disk_cache_enabled: bool,
    pub referrer_policy: String,
    pub spoof_sec_ch_ua: bool,
    text_cache: Arc<Mutex<HashMap<String, (Instant, FetchedDocument)>>>,
    disk_cache: DiskHttpCache,
}

impl Default for HttpClient {
    fn default() -> Self {
        Self::new()
    }
}

impl HttpClient {
    pub fn new() -> Self {
        Self::with_privacy(DohProvider::Off, true)
    }

    pub fn with_privacy(doh: DohProvider, block_third_party_cookies: bool) -> Self {
        Self::with_security(doh, block_third_party_cookies, false)
    }

    pub fn with_security(
        doh: DohProvider,
        block_third_party_cookies: bool,
        block_private_network: bool,
    ) -> Self {
        Self::with_full_config(doh, block_third_party_cookies, block_private_network, None)
    }

    pub fn with_full_config(
        doh: DohProvider,
        block_third_party_cookies: bool,
        block_private_network: bool,
        proxy_url: Option<&str>,
    ) -> Self {
        let mut builder = Client::builder()
            .timeout(Duration::from_secs(12))
            .connect_timeout(Duration::from_secs(6))
            .pool_max_idle_per_host(8)
            .tcp_nodelay(true)
            .local_address(IpAddr::V4(Ipv4Addr::UNSPECIFIED))
            .redirect(reqwest::redirect::Policy::limited(10))
            .user_agent(DEFAULT_USER_AGENT);
        if let Some(raw_proxy) = proxy_url.map(str::trim).filter(|s| !s.is_empty()) {
            if let Ok(proxy) = reqwest::Proxy::all(raw_proxy) {
                builder = builder.proxy(proxy);
            }
        }
        let client = builder.build().expect("failed to initialize HTTP client");
        Self {
            client,
            doh,
            block_third_party_cookies,
            block_private_network,
            bandwidth_limit_kbps: 0,
            disk_cache_enabled: true,
            referrer_policy: "strict-origin-when-cross-origin".to_string(),
            spoof_sec_ch_ua: true,
            text_cache: Arc::new(Mutex::new(HashMap::new())),
            disk_cache: DiskHttpCache::new(DiskHttpCache::default_dir(), 3600),
        }
    }

    pub fn set_network_controls(
        &mut self,
        bandwidth_limit_kbps: u32,
        disk_cache_enabled: bool,
        referrer_policy: &str,
        spoof_sec_ch_ua: bool,
    ) {
        self.bandwidth_limit_kbps = bandwidth_limit_kbps;
        self.disk_cache_enabled = disk_cache_enabled;
        self.referrer_policy = referrer_policy.to_string();
        self.spoof_sec_ch_ua = spoof_sec_ch_ua;
    }

    pub fn disk_cache_count(&self) -> usize {
        self.disk_cache.entry_count()
    }

    pub fn clear_disk_cache(&self) -> usize {
        self.disk_cache.clear()
    }

    /// #222 Proxy Connectivity & Latency Tester
    pub fn test_proxy_connectivity(proxy_url: &str) -> ProxyTestResult {
        let trimmed = proxy_url.trim();
        let start = Instant::now();
        let mut b = Client::builder()
            .timeout(Duration::from_secs(8))
            .connect_timeout(Duration::from_secs(5))
            .local_address(IpAddr::V4(Ipv4Addr::UNSPECIFIED))
            .user_agent(DEFAULT_USER_AGENT);
        if !trimmed.is_empty() {
            match reqwest::Proxy::all(trimmed) {
                Ok(p) => b = b.proxy(p),
                Err(e) => {
                    return ProxyTestResult {
                        proxy_url: trimmed.to_string(),
                        reachable: false,
                        latency_ms: start.elapsed().as_millis() as u64,
                        status: 0,
                        detail: format!("Invalid proxy URL: {e}"),
                    };
                }
            }
        }
        let Ok(c) = b.build() else {
            return ProxyTestResult {
                proxy_url: trimmed.to_string(),
                reachable: false,
                latency_ms: 0,
                status: 0,
                detail: "Client init failed".into(),
            };
        };
        match c.get("https://1.1.1.1/cdn-cgi/trace").send() {
            Ok(resp) => {
                let status = resp.status().as_u16();
                let body = resp.text().unwrap_or_default();
                let ip_line = body
                    .lines()
                    .find(|l| l.starts_with("ip="))
                    .unwrap_or("connected")
                    .to_string();
                ProxyTestResult {
                    proxy_url: if trimmed.is_empty() {
                        "Direct Connection".into()
                    } else {
                        trimmed.to_string()
                    },
                    reachable: status < 400,
                    latency_ms: start.elapsed().as_millis() as u64,
                    status,
                    detail: ip_line,
                }
            }
            Err(e) => ProxyTestResult {
                proxy_url: trimmed.to_string(),
                reachable: false,
                latency_ms: start.elapsed().as_millis() as u64,
                status: 0,
                detail: e.to_string(),
            },
        }
    }

    /// #225 Rich TLS Certificate Inspector (live TLS handshake via Windows SslStream)
    pub fn inspect_tls_certificate(host: &str) -> TlsCertInfo {
        let clean = host
            .trim()
            .trim_start_matches("https://")
            .trim_start_matches("http://")
            .split('/')
            .next()
            .unwrap_or("")
            .split(':')
            .next()
            .unwrap_or("")
            .to_string();
        #[cfg(target_os = "windows")]
        {
            if clean.is_empty() || clean.contains(['\'', '"', ';', '`', '$', ' ']) {
                return TlsCertInfo {
                    host: clean,
                    subject: String::new(),
                    issuer: String::new(),
                    valid_from: String::new(),
                    valid_to: String::new(),
                    thumbprint: String::new(),
                    protocol: String::new(),
                    error: Some("Invalid hostname".into()),
                };
            }
            let ps = format!(
                "$tcp = New-Object System.Net.Sockets.TcpClient('{clean}', 443); \
                $ssl = New-Object System.Net.Security.SslStream($tcp.GetStream(), $false, ({{$true}})); \
                $ssl.AuthenticateAsClient('{clean}'); \
                $c = New-Object System.Security.Cryptography.X509Certificates.X509Certificate2($ssl.RemoteCertificate); \
                Write-Output ('SUBJECT=' + $c.Subject); \
                Write-Output ('ISSUER=' + $c.Issuer); \
                Write-Output ('FROM=' + $c.NotBefore.ToString('yyyy-MM-dd')); \
                Write-Output ('TO=' + $c.NotAfter.ToString('yyyy-MM-dd')); \
                Write-Output ('THUMB=' + $c.Thumbprint); \
                Write-Output ('PROTO=' + $ssl.SslProtocol); \
                $ssl.Close(); $tcp.Close()"
            );
            match std::process::Command::new("powershell")
                .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &ps])
                .output()
            {
                Ok(out) if out.status.success() => {
                    let txt = String::from_utf8_lossy(&out.stdout);
                    let mut info = TlsCertInfo {
                        host: clean,
                        subject: String::new(),
                        issuer: String::new(),
                        valid_from: String::new(),
                        valid_to: String::new(),
                        thumbprint: String::new(),
                        protocol: "TLS".into(),
                        error: None,
                    };
                    for line in txt.lines() {
                        if let Some(v) = line.strip_prefix("SUBJECT=") {
                            info.subject = v.trim().to_string();
                        } else if let Some(v) = line.strip_prefix("ISSUER=") {
                            info.issuer = v.trim().to_string();
                        } else if let Some(v) = line.strip_prefix("FROM=") {
                            info.valid_from = v.trim().to_string();
                        } else if let Some(v) = line.strip_prefix("TO=") {
                            info.valid_to = v.trim().to_string();
                        } else if let Some(v) = line.strip_prefix("THUMB=") {
                            info.thumbprint = v.trim().to_string();
                        } else if let Some(v) = line.strip_prefix("PROTO=") {
                            info.protocol = v.trim().to_string();
                        }
                    }
                    return info;
                }
                Ok(out) => {
                    return TlsCertInfo {
                        host: clean,
                        subject: String::new(),
                        issuer: String::new(),
                        valid_from: String::new(),
                        valid_to: String::new(),
                        thumbprint: String::new(),
                        protocol: String::new(),
                        error: Some(String::from_utf8_lossy(&out.stderr).trim().to_string()),
                    };
                }
                Err(e) => {
                    return TlsCertInfo {
                        host: clean,
                        subject: String::new(),
                        issuer: String::new(),
                        valid_from: String::new(),
                        valid_to: String::new(),
                        thumbprint: String::new(),
                        protocol: String::new(),
                        error: Some(e.to_string()),
                    };
                }
            }
        }
        #[cfg(not(target_os = "windows"))]
        TlsCertInfo {
            host: clean,
            subject: String::new(),
            issuer: String::new(),
            valid_from: String::new(),
            valid_to: String::new(),
            thumbprint: String::new(),
            protocol: "TLS".into(),
            error: Some("TLS inspector uses Windows SslStream".into()),
        }
    }

    /// Fetch text using a 90s in-memory cache + persistent Disk HTTP Cache (#44).
    pub fn fetch_text_cached(&self, raw_url: &str) -> Result<FetchedDocument, NetError> {
        if let Ok(cache) = self.text_cache.lock() {
            if let Some((ts, doc)) = cache.get(raw_url) {
                if ts.elapsed().as_secs() < CACHE_TTL_SECS {
                    return Ok(doc.clone());
                }
            }
        }
        if self.disk_cache_enabled {
            if let Some(hit) = self.disk_cache.get(raw_url) {
                let doc = FetchedDocument {
                    final_url: hit.final_url,
                    status: hit.status,
                    content_type: hit.content_type,
                    body: hit.body,
                    redirect_chain: Vec::new(),
                };
                if let Ok(mut cache) = self.text_cache.lock() {
                    cache.insert(raw_url.to_string(), (Instant::now(), doc.clone()));
                }
                return Ok(doc);
            }
        }
        let fetched = self.fetch_text(raw_url)?;
        if fetched.body.len() <= 512 * 1024 {
            if self.disk_cache_enabled && fetched.status < 400 {
                self.disk_cache.put(&DiskCacheEntry {
                    url: raw_url.to_string(),
                    final_url: fetched.final_url.clone(),
                    status: fetched.status,
                    content_type: fetched.content_type.clone(),
                    body: fetched.body.clone(),
                    saved_at_secs: disk_cache::now_secs(),
                });
            }
            if let Ok(mut cache) = self.text_cache.lock() {
                if cache.len() >= CACHE_MAX_ENTRIES {
                    cache.clear();
                }
                cache.insert(raw_url.to_string(), (Instant::now(), fetched.clone()));
            }
        }
        Ok(fetched)
    }

    pub fn cache_len(&self) -> usize {
        self.text_cache.lock().map(|c| c.len()).unwrap_or(0)
    }

    /// Fetch live search suggestions (OpenSearch JSON format) for the omnibox dropdown.
    pub fn fetch_search_suggestions(&self, query: &str, engine: SearchEngine) -> Vec<String> {
        let trimmed = query.trim();
        if trimmed.len() < 2 {
            return Vec::new();
        }
        let encoded = percent_encode_query(trimmed);
        let url = match engine {
            SearchEngine::Brave => format!("https://search.brave.com/api/suggest?q={encoded}"),
            SearchEngine::Google => {
                format!("https://suggestqueries.google.com/complete/search?client=firefox&q={encoded}")
            }
        };
        let Ok(resp) = self.client.get(&url).timeout(Duration::from_secs(3)).send() else {
            return Vec::new();
        };
        let Ok(val) = resp.json::<serde_json::Value>() else {
            return Vec::new();
        };
        val.get(1)
            .and_then(|arr| arr.as_array())
            .map(|items| {
                items
                    .iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .take(6)
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Resolve a domain's IPv4 address using DNS-over-HTTPS JSON API when enabled.
    pub fn resolve_doh_ipv4(&self, host: &str) -> Option<Ipv4Addr> {
        let endpoint = self.doh.endpoint()?;
        let url = format!("{endpoint}?name={host}&type=A");
        let resp = self
            .client
            .get(&url)
            .header(ACCEPT, "application/dns-json")
            .send()
            .ok()?;
        let text = resp.text().ok()?;
        // Lightweight JSON scan for `"data":"x.x.x.x"` without adding extra deps
        for part in text.split("\"data\":\"") {
            if let Some(ip_str) = part.split('"').next() {
                if let Ok(ip) = ip_str.parse::<Ipv4Addr>() {
                    return Some(ip);
                }
            }
        }
        None
    }

    /// Quick DNS / IP Lookup (#153) combining OS resolver (`ToSocketAddrs`) and optional DoH lookup.
    pub fn lookup_dns(&self, raw_host: &str) -> DnsLookupResult {
        let start = Instant::now();
        let host = raw_host
            .trim()
            .trim_start_matches("https://")
            .trim_start_matches("http://")
            .split('/')
            .next()
            .unwrap_or("")
            .trim()
            .to_string();
        let mut ipv4 = Vec::new();
        let mut ipv6 = Vec::new();
        let mut error = None;

        if host.is_empty() {
            error = Some("Empty hostname".to_string());
        } else {
            use std::net::ToSocketAddrs;
            match (host.as_str(), 443u16).to_socket_addrs() {
                Ok(addrs) => {
                    for sa in addrs {
                        let s = sa.ip().to_string();
                        if sa.is_ipv4() {
                            if !ipv4.contains(&s) {
                                ipv4.push(s);
                            }
                        } else if !ipv6.contains(&s) {
                            ipv6.push(s);
                        }
                    }
                }
                Err(e) => error = Some(e.to_string()),
            }
        }
        let doh_ipv4 = if !host.is_empty() {
            self.resolve_doh_ipv4(&host).map(|ip| ip.to_string())
        } else {
            None
        };
        DnsLookupResult {
            query: host,
            ipv4_addrs: ipv4,
            ipv6_addrs: ipv6,
            doh_ipv4,
            doh_provider: self.doh.name().to_string(),
            elapsed_ms: start.elapsed().as_millis() as u64,
            error,
        }
    }

    pub fn fetch_text(&self, raw_url: &str) -> Result<FetchedDocument, NetError> {
        let parsed = Url::parse(raw_url).map_err(|e| NetError::InvalidUrl(e.to_string()))?;
        match parsed.scheme() {
            "http" | "https" => {
                if self.block_private_network {
                    ssrf::validate_public_url(&parsed)
                        .map_err(NetError::BlockedPrivateNetwork)?;
                }
                let mut redirect_chain: Vec<(u16, String)> = Vec::new();
                let mut req = self
                    .client
                    .get(parsed.clone())
                    .header(
                        ACCEPT,
                        "text/html,application/xhtml+xml,text/css,text/plain,*/*;q=0.8",
                    )
                    .header(USER_AGENT, DEFAULT_USER_AGENT)
                    .header("Referrer-Policy", self.referrer_policy.as_str());
                if self.spoof_sec_ch_ua {
                    req = req
                        .header(
                            "Sec-CH-UA",
                            "\"Chromium\";v=\"134\", \"Not:A-Brand\";v=\"24\", \"Google Chrome\";v=\"134\"",
                        )
                        .header("Sec-CH-UA-Mobile", "?0")
                        .header("Sec-CH-UA-Platform", "\"Windows\"");
                }
                let mut resp = req.send().map_err(format_reqwest_error)?;

                let status = resp.status().as_u16();
                let final_url = resp.url().to_string();
                if final_url != raw_url {
                    redirect_chain.push((302, raw_url.to_string()));
                    redirect_chain.push((status, final_url.clone()));
                }
                let content_type = resp
                    .headers()
                    .get(CONTENT_TYPE)
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("text/html; charset=utf-8")
                    .to_string();

                let mut buf = Vec::new();
                resp.by_ref()
                    .take(MAX_RESPONSE_BYTES)
                    .read_to_end(&mut buf)?;
                let body = String::from_utf8_lossy(&buf).into_owned();

                Ok(FetchedDocument {
                    final_url,
                    status,
                    content_type,
                    body,
                    redirect_chain,
                })
            }
            "file" => {
                let path = parsed
                    .to_file_path()
                    .map_err(|_| NetError::InvalidUrl(raw_url.to_string()))?;
                let body = std::fs::read_to_string(path)?;
                Ok(FetchedDocument {
                    final_url: raw_url.to_string(),
                    status: 200,
                    content_type: "text/html; charset=utf-8".to_string(),
                    body,
                    redirect_chain: Vec::new(),
                })
            }
            other => Err(NetError::UnsupportedScheme(other.to_string())),
        }
    }

    pub fn fetch_bytes(&self, raw_url: &str) -> Result<(Vec<u8>, String), NetError> {
        let parsed = Url::parse(raw_url).map_err(|e| NetError::InvalidUrl(e.to_string()))?;
        match parsed.scheme() {
            "http" | "https" => {
                if self.block_private_network {
                    ssrf::validate_public_url(&parsed)
                        .map_err(NetError::BlockedPrivateNetwork)?;
                }
                let mut resp = self.client.get(parsed).send().map_err(format_reqwest_error)?;
                let content_type = resp
                    .headers()
                    .get(CONTENT_TYPE)
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("application/octet-stream")
                    .to_string();
                let mut buf = Vec::new();
                resp.by_ref()
                    .take(MAX_RESPONSE_BYTES)
                    .read_to_end(&mut buf)?;
                Ok((buf, content_type))
            }
            "file" => {
                let path = parsed
                    .to_file_path()
                    .map_err(|_| NetError::InvalidUrl(raw_url.to_string()))?;
                let buf = std::fs::read(path)?;
                Ok((buf, "application/octet-stream".to_string()))
            }
            other => Err(NetError::UnsupportedScheme(other.to_string())),
        }
    }

    /// #191 Resumable Streaming Download with HTTP `Range` requests & live progress callback.
    pub fn download_file_resumable<F>(
        &self,
        raw_url: &str,
        dest_path: &std::path::Path,
        resume: bool,
        mut on_progress: F,
    ) -> Result<(u64, u64), NetError>
    where
        F: FnMut(u64, u64),
    {
        use std::io::Write;
        let parsed = Url::parse(raw_url).map_err(|e| NetError::InvalidUrl(e.to_string()))?;
        if self.block_private_network {
            ssrf::validate_public_url(&parsed).map_err(NetError::BlockedPrivateNetwork)?;
        }
        let existing_len = if resume {
            std::fs::metadata(dest_path).map(|m| m.len()).unwrap_or(0)
        } else {
            0
        };
        let mut req = self.client.get(parsed).header(USER_AGENT, DEFAULT_USER_AGENT);
        if existing_len > 0 {
            req = req.header(reqwest::header::RANGE, format!("bytes={existing_len}-"));
        }
        let mut resp = req.send().map_err(format_reqwest_error)?;
        let status = resp.status();
        let is_partial = status.as_u16() == 206 && existing_len > 0;
        let content_len = resp.content_length().unwrap_or(0);
        let total = if is_partial {
            existing_len + content_len
        } else {
            content_len
        };
        if let Some(parent) = dest_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let mut file = if is_partial {
            std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(dest_path)?
        } else {
            std::fs::File::create(dest_path)?
        };
        let mut received = if is_partial { existing_len } else { 0 };
        let mut chunk = [0u8; 32 * 1024];
        let mut last_cb = Instant::now();
        loop {
            let n = resp.read(&mut chunk)?;
            if n == 0 {
                break;
            }
            file.write_all(&chunk[..n])?;
            received += n as u64;
            // #42 Network Bandwidth Limiter / Throttle
            if self.bandwidth_limit_kbps > 0 {
                let target_ms = ((n as f64) / ((self.bandwidth_limit_kbps as f64) * 1024.0) * 1000.0)
                    .min(500.0) as u64;
                if target_ms > 0 {
                    std::thread::sleep(Duration::from_millis(target_ms));
                }
            }
            if last_cb.elapsed().as_millis() >= 180 {
                on_progress(received, total);
                last_cb = Instant::now();
            }
        }
        on_progress(received, total.max(received));
        Ok((received, total.max(received)))
    }
}

/// Convert raw user input from the address bar into a navigable URL.
pub fn resolve_input(input: &str, engine: SearchEngine) -> String {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return "samarium://newtab".to_string();
    }

    if let Some(rest) = trimmed.strip_prefix("aether://") {
        return format!("samarium://{rest}");
    }

    if trimmed.starts_with("samarium://")
        || trimmed.starts_with("http://")
        || trimmed.starts_with("https://")
        || trimmed.starts_with("file://")
    {
        return trimmed.to_string();
    }

    // Check if it looks like a hostname / local address without spaces.
    if !trimmed.contains(char::is_whitespace) {
        let lower = trimmed.to_ascii_lowercase();
        if lower == "localhost"
            || lower.starts_with("localhost:")
            || lower.starts_with("localhost/")
            || lower.starts_with("127.0.0.1")
            || lower.starts_with("[::1]")
        {
            return format!("http://{trimmed}");
        }

        if let Some(dot_idx) = trimmed.find('.') {
            let after_dot = &trimmed[dot_idx + 1..];
            let tld_part = after_dot.split('/').next().unwrap_or("");
            if !tld_part.is_empty()
                && tld_part
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == ':' || c == '-')
            {
                return format!("https://{trimmed}");
            }
        }
    }

    engine.search_url(trimmed)
}

/// Resolve a possibly relative href/src against a base document URL.
pub fn resolve_url(base: &str, href: &str) -> Option<String> {
    let trimmed = href.trim();
    if trimmed.is_empty()
        || trimmed.starts_with("javascript:")
        || trimmed.starts_with("mailto:")
        || trimmed.starts_with("data:")
    {
        return None;
    }
    if let Ok(abs) = Url::parse(trimmed) {
        return Some(abs.to_string());
    }
    let base_url = Url::parse(base).ok()?;
    base_url.join(trimmed).ok().map(|u| u.to_string())
}

fn percent_encode_query(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 2);
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            b' ' => out.push('+'),
            other => {
                out.push('%');
                let hi = other >> 4;
                let lo = other & 0x0f;
                out.push(hex_digit(hi));
                out.push(hex_digit(lo));
            }
        }
    }
    out
}

fn hex_digit(v: u8) -> char {
    match v {
        0..=9 => (b'0' + v) as char,
        10..=15 => (b'A' + (v - 10)) as char,
        _ => '0',
    }
}

/// Strips known tracking query parameters (`utm_*`, `fbclid`, `gclid`, `si`, etc.)
/// while preserving all legitimate query parameters.
pub fn strip_tracking_params(raw_url: &str) -> String {
    let Ok(mut parsed) = Url::parse(raw_url) else {
        return raw_url.to_string();
    };
    if parsed.query().is_none() {
        return raw_url.to_string();
    }
    const TRACKING_KEYS: &[&str] = &[
        "fbclid", "gclid", "dclid", "msclkid", "yclid", "twclid", "igshid", "mc_cid", "mc_eid",
        "mkt_tok", "si", "ref_src", "ref_url", "spm", "vero_id", "_hsenc", "_hsmi", "oly_enc_id",
        "oly_anon_id", "rb_clickid", "wickedid",
    ];
    let pairs: Vec<(String, String)> = parsed
        .query_pairs()
        .filter(|(k, _)| {
            let kl = k.to_ascii_lowercase();
            !kl.starts_with("utm_") && !TRACKING_KEYS.contains(&kl.as_str())
        })
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    if pairs.is_empty() {
        parsed.set_query(None);
    } else {
        let mut ser = url::form_urlencoded::Serializer::new(String::new());
        for (k, v) in pairs {
            ser.append_pair(&k, &v);
        }
        parsed.set_query(Some(&ser.finish()));
    }
    parsed.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_tracking_query_params_cleanly() {
        assert_eq!(
            strip_tracking_params("https://example.com/post?id=42&utm_source=twitter&fbclid=abc"),
            "https://example.com/post?id=42"
        );
        assert_eq!(
            strip_tracking_params("https://youtu.be/dQw4w9WgXcQ?si=xyz123"),
            "https://youtu.be/dQw4w9WgXcQ"
        );
        assert_eq!(
            strip_tracking_params("https://www.youtube.com/watch?v=dQw4w9WgXcQ&t=30"),
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ&t=30"
        );
    }

    #[test]
    fn resolves_urls_and_searches() {
        assert_eq!(
            resolve_input("example.com", SearchEngine::Brave),
            "https://example.com"
        );
        assert_eq!(
            resolve_input("localhost:8080/test", SearchEngine::Brave),
            "http://localhost:8080/test"
        );
        assert_eq!(
            resolve_input("rust browser engine", SearchEngine::Brave),
            "https://search.brave.com/search?q=rust+browser+engine"
        );
        assert_eq!(
            resolve_input("rust browser", SearchEngine::Google),
            "https://www.google.com/search?q=rust+browser"
        );
        assert_eq!(
            resolve_input("samarium://history", SearchEngine::Brave),
            "samarium://history"
        );
    }

    #[test]
    fn resolves_relative_links() {
        assert_eq!(
            resolve_url("https://example.com/docs/intro.html", "guide.html"),
            Some("https://example.com/docs/guide.html".to_string())
        );
        assert_eq!(
            resolve_url("https://example.com/docs/intro.html", "/about"),
            Some("https://example.com/about".to_string())
        );
        assert_eq!(
            resolve_url("https://example.com/", "javascript:void(0)"),
            None
        );
    }
}
