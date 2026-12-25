use egui::Rect;
use engine_net::adblock::{AdBlocker, BLOCKED_PATH_PATTERNS, DEFAULT_BLOCKED_DOMAINS};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;
use wry::dpi::{LogicalPosition, LogicalSize};
#[cfg(target_os = "windows")]
use wry::WebViewBuilderExtWindows;
use wry::{Rect as WryRect, WebContext, WebView, WebViewBuilder};

/// Domains that are heavy client-side JS SPAs / video platforms where WebView2 mode shines.
const AUTO_WEBVIEW_DOMAINS: &[&str] = &[
    "youtube.com",
    "youtu.be",
    "music.youtube.com",
    "mail.google.com",
    "docs.google.com",
    "drive.google.com",
    "discord.com",
    "figma.com",
    "twitch.tv",
    "open.spotify.com",
    "x.com",
    "twitter.com",
    "instagram.com",
    "web.whatsapp.com",
    "web.telegram.org",
    "netflix.com",
    "reddit.com",
    "github.com",
    "chatgpt.com",
    "gemini.google.com",
];

/// Chromium low-memory flags for WebView2 to reduce multi-process RAM overhead without 16-bit color banding.
#[cfg(target_os = "windows")]
const LOW_RAM_ARGS: &str = "--process-per-site --renderer-process-limit=2 --disable-background-networking --disable-gpu-shader-disk-cache --js-flags=--max-old-space-size=256 --enable-features=ThirdPartyStoragePartitioning";

#[derive(Debug, Clone, Default)]
pub struct PersonaConfig {
    pub profile_name: String,
    pub proxy: String,
    pub timezone: String,
    pub anti_fingerprinting: bool,
    pub fingerprint_seed: u32,
    pub fp_randomized: bool,
    pub cdp_port: u16,
    pub block_webrtc_leak: bool,
    pub spoof_sec_ch_ua: bool,
    pub block_battery_api: bool,
    pub clipboard_prompt: bool,
    pub autoplay_mode: String,
    pub spoof_geo_enabled: bool,
    pub spoof_geo_lat: f64,
    pub spoof_geo_lon: f64,
    pub custom_hosts: Vec<(String, String)>,
}

impl PersonaConfig {
    pub fn effective_seed(&self) -> u32 {
        if self.fingerprint_seed != 0 {
            return self.fingerprint_seed;
        }
        // Deterministic FNV-1a 32-bit hash of profile name so each profile has a stable default seed
        let mut h: u32 = 2166136261;
        for b in self.profile_name.as_bytes() {
            h ^= *b as u32;
            h = h.wrapping_mul(16777619);
        }
        h.max(1)
    }

    pub fn sanitized_profile_dir(&self) -> String {
        let clean: String = self
            .profile_name
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
            .collect();
        if clean.is_empty() || clean.eq_ignore_ascii_case("default") {
            "webview2".to_string()
        } else {
            format!("webview2_{clean}")
        }
    }

    #[cfg(target_os = "windows")]
    pub fn build_browser_args(&self) -> String {
        let mut args = String::from(LOW_RAM_ARGS);
        let proxy = self.proxy.trim();
        if !proxy.is_empty() && !proxy.contains(['"', '\r', '\n', ' ']) {
            args.push_str(&format!(" --proxy-server={proxy}"));
        }
        if self.cdp_port > 0 {
            args.push_str(&format!(" --remote-debugging-port={}", self.cdp_port));
        }
        // #224 Custom Local Hosts File / Domain Override Rules
        if !self.custom_hosts.is_empty() {
            let mappings: Vec<String> = self
                .custom_hosts
                .iter()
                .filter(|(d, ip)| !d.trim().is_empty() && !ip.trim().is_empty() && !d.contains([' ', '"']) && !ip.contains([' ', '"']))
                .map(|(d, ip)| format!("MAP {} {}", d.trim(), ip.trim()))
                .collect();
            if !mappings.is_empty() {
                args.push_str(&format!(" --host-resolver-rules=\"{}\"", mappings.join(",")));
            }
        }
        args
    }
}

fn build_anti_fingerprint_script(persona: &PersonaConfig) -> String {
    let enabled = persona.anti_fingerprinting;
    let seed = if persona.fp_randomized {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| (d.subsec_nanos() ^ (d.as_secs() as u32)).max(1))
            .unwrap_or(persona.effective_seed())
    } else {
        persona.effective_seed()
    };
    let tz_clean = persona.timezone.trim();
    let tz_json = serde_json::to_string(tz_clean).unwrap_or_else(|_| "\"\"".to_string());
    let autoplay_json =
        serde_json::to_string(persona.autoplay_mode.as_str()).unwrap_or_else(|_| "\"allow\"".into());
    format!(
        r#"(function() {{
  if (window.__samariumFpInstalled) return;
  window.__samariumFpInstalled = true;
  const FP_ENABLED = {enabled};
  const TZ_OVERRIDE = {tz_json};
  const BLOCK_WEBRTC = {block_webrtc};
  const SPOOF_CH = {spoof_ch};
  const BLOCK_BATTERY = {block_battery};
  const AUTOPLAY_MODE = {autoplay_json};
  const GEO_ENABLED = {geo_enabled};
  const GEO_LAT = {geo_lat};
  const GEO_LON = {geo_lon};
  const CLIP_PROMPT = {clip_prompt};
  let s = ({seed} >>> 0) || 1337;
  function nextRand() {{
    s = (s + 0x6D2B79F5) >>> 0;
    let t = Math.imul(s ^ (s >>> 15), 1 | s);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  }}
  function maskNative(fn, name) {{
    try {{
      Object.defineProperty(fn, 'toString', {{
        value: function() {{ return 'function ' + name + '() {{ [native code] }}'; }},
        configurable: true
      }});
    }} catch (_) {{}}
    return fn;
  }}
  if (FP_ENABLED) {{
    try {{
      Object.defineProperty(navigator, 'webdriver', {{ get: maskNative(() => false, 'get webdriver'), configurable: true }});
      const cores = [4, 8, 8, 12][Math.floor(nextRand() * 4)];
      const mem = [4, 8, 8][Math.floor(nextRand() * 3)];
      Object.defineProperty(navigator, 'hardwareConcurrency', {{ get: maskNative(() => cores, 'get hardwareConcurrency'), configurable: true }});
      Object.defineProperty(navigator, 'deviceMemory', {{ get: maskNative(() => mem, 'get deviceMemory'), configurable: true }});
    }} catch (_) {{}}
    const noiseDelta = Math.floor(nextRand() * 3) + 1;
    try {{
      const origGetImageData = CanvasRenderingContext2D.prototype.getImageData;
      CanvasRenderingContext2D.prototype.getImageData = maskNative(function() {{
        const img = origGetImageData.apply(this, arguments);
        if (img && img.data && img.data.length >= 4) {{
          img.data[0] = (img.data[0] + noiseDelta) & 255;
        }}
        return img;
      }}, 'getImageData');
      const origToDataURL = HTMLCanvasElement.prototype.toDataURL;
      HTMLCanvasElement.prototype.toDataURL = maskNative(function() {{
        try {{
          const ctx = this.getContext && this.getContext('2d');
          if (ctx && this.width > 0 && this.height > 0) {{
            const d = origGetImageData.call(ctx, 0, 0, 1, 1);
            d.data[0] = (d.data[0] + noiseDelta) & 255;
            ctx.putImageData(d, 0, 0);
          }}
        }} catch (_) {{}}
        return origToDataURL.apply(this, arguments);
      }}, 'toDataURL');
    }} catch (_) {{}}
    try {{
      const origAudio = AudioBuffer.prototype.getChannelData;
      const audioEps = (nextRand() - 0.5) * 1e-6;
      AudioBuffer.prototype.getChannelData = maskNative(function() {{
        const buf = origAudio.apply(this, arguments);
        if (buf && buf.length > 0 && !this.__samariumAudioNoised) {{
          this.__samariumAudioNoised = true;
          buf[0] = buf[0] + audioEps;
        }}
        return buf;
      }}, 'getChannelData');
    }} catch (_) {{}}
  }}
  // #58 WebRTC IP Leak Guard
  if (BLOCK_WEBRTC && typeof window.RTCPeerConnection === 'function') {{
    try {{
      const OrigRTC = window.RTCPeerConnection;
      window.RTCPeerConnection = function(cfg) {{
        const nextCfg = Object.assign({{}}, cfg || {{}}, {{ iceTransportPolicy: 'relay' }});
        return new OrigRTC(nextCfg);
      }};
      window.RTCPeerConnection.prototype = OrigRTC.prototype;
    }} catch (_) {{}}
  }}
  // #203 Sec-CH-UA consistency spoofer (#99 cross-platform OS platform hint)
  if (SPOOF_CH) {{
    try {{
      const plat = navigator.platform && navigator.platform.includes('Mac')
        ? 'macOS'
        : (navigator.platform && navigator.platform.includes('Linux') ? 'Linux' : 'Windows');
      const uaData = {{
        brands: [{{ brand: 'Chromium', version: '134' }}, {{ brand: 'Google Chrome', version: '134' }}],
        mobile: false,
        platform: plat,
        getHighEntropyValues: function() {{
          return Promise.resolve({{ platform: plat, platformVersion: '15.0.0', architecture: 'x86', bitness: '64', mobile: false }});
        }}
      }};
      Object.defineProperty(navigator, 'userAgentData', {{ get: () => uaData, configurable: true }});
    }} catch (_) {{}}
  }}
  // #206 Battery Status API Blocker
  if (BLOCK_BATTERY && navigator && typeof navigator.getBattery === 'function') {{
    try {{
      navigator.getBattery = maskNative(() => Promise.reject(new DOMException('Battery API blocked by Samarium')), 'getBattery');
    }} catch (_) {{}}
  }}
  // #209 Per-Site Autoplay Policy
  if (AUTOPLAY_MODE !== 'allow' && typeof HTMLMediaElement !== 'undefined') {{
    try {{
      const origPlay = HTMLMediaElement.prototype.play;
      HTMLMediaElement.prototype.play = function() {{
        if (AUTOPLAY_MODE === 'block_all') return Promise.reject(new DOMException('Autoplay blocked by Samarium'));
        if (AUTOPLAY_MODE === 'block_audio' && !this.muted) {{ this.muted = true; }}
        return origPlay.apply(this, arguments);
      }};
    }} catch (_) {{}}
  }}
  // #210 Live Camera / Mic / Screen-Share Active Indicator + Kill Switch
  window.__samariumActiveStreams = [];
  window.__samariumKillMediaDevices = function() {{
    try {{
      for (const st of window.__samariumActiveStreams) {{
        st.getTracks().forEach(t => t.stop());
      }}
      window.__samariumActiveStreams = [];
      if (window.ipc) window.ipc.postMessage(JSON.stringify({{ type: 'media_device', active: false, kind: '' }}));
    }} catch (_) {{}}
  }};
  if (navigator && navigator.mediaDevices) {{
    ['getUserMedia', 'getDisplayMedia'].forEach(function(fnName) {{
      const orig = navigator.mediaDevices[fnName];
      if (typeof orig === 'function') {{
        navigator.mediaDevices[fnName] = function() {{
          return orig.apply(this, arguments).then(function(stream) {{
            window.__samariumActiveStreams.push(stream);
            if (window.ipc) window.ipc.postMessage(JSON.stringify({{ type: 'media_device', active: true, kind: fnName }}));
            stream.getTracks().forEach(function(tr) {{
              tr.addEventListener('ended', function() {{
                const anyLive = window.__samariumActiveStreams.some(s => s.getTracks().some(x => x.readyState === 'live'));
                if (!anyLive && window.ipc) window.ipc.postMessage(JSON.stringify({{ type: 'media_device', active: false, kind: '' }}));
              }});
            }});
            return stream;
          }});
        }};
      }}
    }});
  }}
  // #211 Geolocation Spoofing
  if (GEO_ENABLED && navigator && navigator.geolocation) {{
    try {{
      const fakePos = function() {{
        return {{ coords: {{ latitude: GEO_LAT, longitude: GEO_LON, accuracy: 25, altitude: null, heading: null, speed: null }}, timestamp: Date.now() }};
      }};
      navigator.geolocation.getCurrentPosition = function(ok) {{ if (ok) setTimeout(() => ok(fakePos()), 15); }};
      navigator.geolocation.watchPosition = function(ok) {{ if (ok) setTimeout(() => ok(fakePos()), 15); return 1; }};
    }} catch (_) {{}}
  }}
  // #208 Clipboard Read/Write Permission Prompt
  if (CLIP_PROMPT && navigator && navigator.clipboard) {{
    ['readText', 'writeText'].forEach(function(fnName) {{
      const orig = navigator.clipboard[fnName];
      if (typeof orig === 'function') {{
        navigator.clipboard[fnName] = function() {{
          if (!window.confirm('Allow ' + (location.hostname || 'this site') + ' to access clipboard (' + fnName + ')?')) {{
            return Promise.reject(new DOMException('Clipboard access denied by Samarium'));
          }}
          return orig.apply(this, arguments);
        }};
      }}
    }});
  }}
  if (TZ_OVERRIDE) {{
    try {{
      const origResolved = Intl.DateTimeFormat.prototype.resolvedOptions;
      Intl.DateTimeFormat.prototype.resolvedOptions = maskNative(function() {{
        const opts = origResolved.apply(this, arguments);
        opts.timeZone = TZ_OVERRIDE;
        return opts;
      }}, 'resolvedOptions');
    }} catch (_) {{}}
  }}
}})();"#,
        enabled = if enabled { "true" } else { "false" },
        tz_json = tz_json,
        block_webrtc = if persona.block_webrtc_leak { "true" } else { "false" },
        spoof_ch = if persona.spoof_sec_ch_ua { "true" } else { "false" },
        block_battery = if persona.block_battery_api { "true" } else { "false" },
        autoplay_json = autoplay_json,
        geo_enabled = if persona.spoof_geo_enabled { "true" } else { "false" },
        geo_lat = persona.spoof_geo_lat,
        geo_lon = persona.spoof_geo_lon,
        clip_prompt = if persona.clipboard_prompt { "true" } else { "false" },
        seed = seed
    )
}

#[derive(Debug, Clone)]
pub enum WebViewIpcEvent {
    AdBlocked { tab_id: u64, delta: usize },
    AudioState { tab_id: u64, playing: bool },
    FindCount { count: usize },
    OpenNewTab { tab_id: u64, url: String, background: bool },
    OpenInSplit { tab_id: u64, url: String },
    PipState {
        tab_id: u64,
        active: bool,
        paused: bool,
        muted: bool,
        rate: f32,
        current_time: f32,
        duration: f32,
        title: String,
    },
    DownloadStarted {
        url: String,
        filename: String,
        save_path: String,
    },
    DownloadCompleted {
        url: String,
        save_path: String,
        success: bool,
    },
    PageContextMenu {
        tab_id: u64,
        x: f32,
        y: f32,
        href: Option<String>,
        selection: String,
        img_src: Option<String>,
    },
    NavigationHop {
        tab_id: u64,
        url: String,
    },
    MediaDeviceActive {
        tab_id: u64,
        active: bool,
        kind: String,
    },
    CookieJarSnapshot {
        cookies: String,
    },
    ElementZapped {
        domain: String,
        selector: String,
    },
    RpcResult { req_id: u64, ok: bool, value: String },
    PageSummary { tab_id: u64, title: String, url: String, markdown: String, scroll_y: f32 },
}

/// Builds the cached `document_start` WebView2 Shield + Telemetry script once per process.
/// Includes:
/// - 3-layer Ad & Tracker Shield (fetch/XHR/sendBeacon/window.open/DOM + cosmetic CSS + YouTube skip)
/// - Live blocked-ad counter IPC (`window.ipc.postMessage`)
/// - Per-site AdBlock allowlist support
/// - Auto-Reject Cookie Consent Banners (OneTrust, Cookiebot, Didomi, Quantcast, Google, generic)
/// - Live Audio playback detection & tab mute enforcement
fn build_webview_init_script(
    adblock_enabled: bool,
    auto_reject_cookies: bool,
    allowlist: &[String],
    custom_rules: &[String],
    zoom_percent: u32,
    plugins: &[browser_plugins::PluginManifest],
    persona: &PersonaConfig,
) -> String {
    static BASE_SCRIPT: OnceLock<String> = OnceLock::new();
    let base = BASE_SCRIPT.get_or_init(|| {
        let domains_json =
            serde_json::to_string(DEFAULT_BLOCKED_DOMAINS).unwrap_or_else(|_| "[]".to_string());
        let paths_json =
            serde_json::to_string(BLOCKED_PATH_PATTERNS).unwrap_or_else(|_| "[]".to_string());

        format!(
            r#"(function() {{
  if (window.__samariumShieldInstalled) return;
  window.__samariumShieldInstalled = true;

  const BLOCKED_DOMAINS = new Set({domains_json});
  const BLOCKED_PATHS = {paths_json};
  let pendingAdCount = 0;
  let lastAudioPlaying = false;
  window.__samariumMuted = false;

  function postIpc(obj) {{
    try {{
      if (window.ipc && typeof window.ipc.postMessage === 'function') {{
        window.ipc.postMessage(JSON.stringify(obj));
      }}
    }} catch (_) {{}}
  }}

  function recordBlocked() {{
    pendingAdCount += 1;
  }}

  setInterval(function() {{
    if (pendingAdCount > 0) {{
      postIpc({{ type: 'ad_blocked', delta: pendingAdCount }});
      pendingAdCount = 0;
    }}
    // Live audio playback detection + mute enforcement
    const media = document.querySelectorAll('video, audio');
    let playing = false;
    for (let i = 0; i < media.length; i++) {{
      const m = media[i];
      if (window.__samariumMuted && !m.muted) m.muted = true;
      if (!m.paused && !m.ended && m.readyState > 2 && !m.muted && m.volume > 0) {{
        playing = true;
      }}
    }}
    if (playing !== lastAudioPlaying) {{
      lastAudioPlaying = playing;
      postIpc({{ type: 'audio', playing: playing }});
    }}
  }}, 900);

  function isSiteAllowlisted() {{
    const list = window.__samariumAllowlist || [];
    const h = (location.hostname || '').toLowerCase();
    for (let i = 0; i < list.length; i++) {{
      const d = String(list[i] || '').toLowerCase();
      if (d && (h === d || h.endsWith('.' + d))) return true;
    }}
    return false;
  }}

  function isBlockedUrl(raw) {{
    if (!window.__samariumAdblockEnabled || isSiteAllowlisted() || !raw || typeof raw !== 'string') return false;
    if (raw.startsWith('data:') || raw.startsWith('blob:') || raw.startsWith('javascript:')) return false;
    try {{
      const u = new URL(raw, location.href);
      let host = u.hostname.toLowerCase();
      const custom = window.__samariumCustomRules || [];
      while (host) {{
        if (BLOCKED_DOMAINS.has(host) || custom.includes(host)) {{
          recordBlocked();
          return true;
        }}
        const dot = host.indexOf('.');
        if (dot === -1) break;
        host = host.slice(dot + 1);
      }}
      const pq = (u.pathname + u.search).toLowerCase();
      for (let i = 0; i < BLOCKED_PATHS.length; i++) {{
        if (pq.includes(BLOCKED_PATHS[i])) {{
          recordBlocked();
          return true;
        }}
      }}
    }} catch (_) {{}}
    return false;
  }}

  // 1. Intercept fetch() (+ capture compact network log for MCP diagnostics)
  window.__samariumConsole = window.__samariumConsole || [];
  window.__samariumNet = window.__samariumNet || [];
  function pushRing(arr, item, max) {{
    arr.push(item);
    if (arr.length > max) arr.splice(0, arr.length - max);
  }}
  ['log', 'warn', 'error'].forEach(function(lvl) {{
    const orig = console[lvl];
    if (typeof orig === 'function') {{
      console[lvl] = function() {{
        try {{
          const msg = Array.prototype.slice.call(arguments).map(function(a) {{
            if (typeof a === 'string') return a;
            try {{ return JSON.stringify(a); }} catch (_) {{ return String(a); }}
          }}).join(' ').slice(0, 500);
          pushRing(window.__samariumConsole, {{ level: lvl, message: msg }}, 150);
        }} catch (_) {{}}
        return orig.apply(this, arguments);
      }};
    }}
  }});

  const origFetch = window.fetch;
  if (typeof origFetch === 'function') {{
    window.fetch = function(input, init) {{
      const url = typeof input === 'string' ? input : (input && input.url) || '';
      const method = (init && init.method) || (input && input.method) || 'GET';
      if (isBlockedUrl(url)) {{
        pushRing(window.__samariumNet, {{ kind: 'fetch', method: method, url: url.slice(0, 260), status: 0, blocked: true }}, 150);
        return Promise.resolve(new Response('', {{ status: 204, statusText: 'Blocked by Samarium' }}));
      }}
      const p = origFetch.apply(this, arguments);
      try {{
        p.then(function(r) {{
          pushRing(window.__samariumNet, {{ kind: 'fetch', method: method, url: url.slice(0, 260), status: r ? r.status : 0, blocked: false }}, 150);
        }}, function() {{
          pushRing(window.__samariumNet, {{ kind: 'fetch', method: method, url: url.slice(0, 260), status: -1, blocked: false }}, 150);
        }});
      }} catch (_) {{}}
      return p;
    }};
  }}

  // 2. Intercept XMLHttpRequest
  const origXhrOpen = XMLHttpRequest.prototype.open;
  const origXhrSend = XMLHttpRequest.prototype.send;
  XMLHttpRequest.prototype.open = function(method, url) {{
    const urlStr = typeof url === 'string' ? url : String(url || '');
    this.__samariumBlocked = isBlockedUrl(urlStr);
    this.__samariumReq = {{ method: String(method || 'GET'), url: urlStr.slice(0, 260) }};
    if (this.__samariumBlocked) {{
      pushRing(window.__samariumNet, {{ kind: 'xhr', method: this.__samariumReq.method, url: this.__samariumReq.url, status: 0, blocked: true }}, 150);
      return;
    }}
    return origXhrOpen.apply(this, arguments);
  }};
  XMLHttpRequest.prototype.send = function() {{
    if (this.__samariumBlocked) return;
    if (this.__samariumReq) {{
      const info = this.__samariumReq;
      this.addEventListener('loadend', function() {{
        pushRing(window.__samariumNet, {{ kind: 'xhr', method: info.method, url: info.url, status: this.status || 0, blocked: false }}, 150);
      }}, {{ once: true }});
    }}
    return origXhrSend.apply(this, arguments);
  }};

  // 3. Intercept navigator.sendBeacon
  if (navigator && typeof navigator.sendBeacon === 'function') {{
    const origBeacon = navigator.sendBeacon.bind(navigator);
    navigator.sendBeacon = function(url, data) {{
      if (isBlockedUrl(url)) return true;
      return origBeacon(url, data);
    }};
  }}

  // 4. Block popup ad windows via window.open
  const origOpen = window.open;
  window.open = function(url) {{
    if (url && isBlockedUrl(String(url))) return null;
    return origOpen.apply(this, arguments);
  }};

  // 5. Block dynamic ad <script>, <iframe>, and <img> insertion
  const origAppend = Node.prototype.appendChild;
  const origInsert = Node.prototype.insertBefore;
  function shouldBlockNode(node) {{
    if (!window.__samariumAdblockEnabled || isSiteAllowlisted() || !node || node.nodeType !== 1) return false;
    const tag = node.tagName;
    if (tag === 'SCRIPT' || tag === 'IFRAME' || tag === 'IMG') {{
      const src = node.src || (node.getAttribute && node.getAttribute('src')) || '';
      if (isBlockedUrl(src)) return true;
    }}
    return false;
  }}
  Node.prototype.appendChild = function(child) {{
    if (shouldBlockNode(child)) return child;
    return origAppend.call(this, child);
  }};
  Node.prototype.insertBefore = function(child, ref) {{
    if (shouldBlockNode(child)) return child;
    return origInsert.call(this, child, ref);
  }};

  // 6. Surgical Cosmetic CSS Ad-Hiding (EasyList / uBlock Origin safe selectors â€”
  // NEVER uses substring [id*="ad-container"] or [class*="ad-"] which break #masthead-container etc.)
  const COSMETIC_CSS = `
    ins.adsbygoogle, [id^="google_ads_iframe"], [id^="div-gpt-ad"], [data-google-query-id],
    [data-ad-slot], [data-ad-client], [data-ad-unit], [data-adtest],
    iframe[src*="doubleclick.net"], iframe[src*="googlesyndication.com"],
    iframe[src*="amazon-adsystem.com"], iframe[src*="adnxs.com"], iframe[src*="criteo."],
    iframe[src*="taboola.com"], iframe[src*="outbrain.com"], iframe[src*="adsterra.com"],
    iframe[src*="propellerads.com"], iframe[src*="exoclick.com"], iframe[src*="exosrv.com"],
    iframe[src*="mgid.com"], iframe[src*="revcontent.com"], iframe[src*="a-ads.com"],
    .adsbygoogle, .OUTBRAIN, .trc_rbox, [id^="taboola-"], [id^="mgid"], [id^="rc-widget"],
    amp-ad, amp-embed[type="taboola"], amp-embed[type="outbrain"],
    ytd-ad-slot-renderer, ytd-in-feed-ad-layout-renderer, ytd-banner-promo-renderer,
    ytd-promoted-sparkles-web-renderer, ytd-display-ad-renderer, ytd-companion-slot-renderer,
    ytd-action-companion-ad-renderer, ytd-promoted-video-renderer, ytd-enforcement-message-view-model,
    #masthead-ad, #player-ads, .ytp-ad-overlay-container, .ytp-ad-text-overlay, .ytp-ad-image-overlay {{
      display: none !important; visibility: hidden !important; height: 0 !important;
      min-height: 0 !important; max-height: 0 !important; opacity: 0 !important; pointer-events: none !important;
    }}
  `;

  function syncCosmeticStyle() {{
    let styleEl = document.getElementById('__samarium_adblock_css');
    const active = window.__samariumAdblockEnabled && !isSiteAllowlisted();
    if (active) {{
      if (!styleEl && document.documentElement) {{
        styleEl = document.createElement('style');
        styleEl.id = '__samarium_adblock_css';
        styleEl.textContent = COSMETIC_CSS;
        document.documentElement.appendChild(styleEl);
      }}
    }} else if (styleEl) {{
      styleEl.remove();
    }}
  }}

  window.__samariumSetAdblock = function(enabled, allowlist, customRules) {{
    window.__samariumAdblockEnabled = !!enabled;
    if (Array.isArray(allowlist)) window.__samariumAllowlist = allowlist;
    if (Array.isArray(customRules)) window.__samariumCustomRules = customRules;
  syncCosmeticStyle();
  }};

  window.__samariumSetMuted = function(muted) {{
    window.__samariumMuted = !!muted;
    const media = document.querySelectorAll('video, audio');
    for (let i = 0; i < media.length; i++) media[i].muted = window.__samariumMuted;
    postIpc({{ type: 'audio', playing: !window.__samariumMuted && lastAudioPlaying }});
  }};

  function reportPipState(v, active) {{
    try {{
      postIpc({{
        type: 'pip_state',
        active: !!active,
        paused: v ? !!v.paused : true,
        muted: v ? !!v.muted : false,
        rate: v && isFinite(v.playbackRate) ? v.playbackRate : 1.0,
        current_time: v && isFinite(v.currentTime) ? v.currentTime : 0,
        duration: v && isFinite(v.duration) ? v.duration : 0,
        title: String(document.title || '').slice(0, 120)
      }});
    }} catch (_) {{}}
  }}

  window.__samariumTogglePip = function() {{
    if (document.pictureInPictureElement) {{
      const v = document.pictureInPictureElement;
      document.exitPictureInPicture().then(function() {{ reportPipState(v, false); }}).catch(function() {{}});
      return;
    }}
    const v = document.querySelector('video');
    if (v && typeof v.requestPictureInPicture === 'function') {{
      v.requestPictureInPicture().then(function() {{
        reportPipState(v, true);
        if (!v.__samariumPipBound) {{
          v.__samariumPipBound = true;
          v.addEventListener('leavepictureinpicture', function() {{ reportPipState(v, false); }});
          v.addEventListener('play', function() {{ if (document.pictureInPictureElement === v) reportPipState(v, true); }});
          v.addEventListener('pause', function() {{ if (document.pictureInPictureElement === v) reportPipState(v, true); }});
          v.addEventListener('ratechange', function() {{ if (document.pictureInPictureElement === v) reportPipState(v, true); }});
        }}
      }}).catch(function() {{}});
    }}
  }};

  window.__samariumPipAction = function(action) {{
    const v = document.pictureInPictureElement || document.querySelector('video');
    if (!v) return;
    if (action === 'toggle_play') {{
      if (v.paused) v.play().catch(function() {{}});
      else v.pause();
    }} else if (action === 'seek_back') {{
      v.currentTime = Math.max(0, (v.currentTime || 0) - 10);
    }} else if (action === 'seek_fwd') {{
      const dur = isFinite(v.duration) ? v.duration : (v.currentTime || 0) + 10;
      v.currentTime = Math.min(dur, (v.currentTime || 0) + 10);
    }} else if (action === 'toggle_mute') {{
      v.muted = !v.muted;
    }} else if (action === 'cycle_rate') {{
      const rates = [1.0, 1.25, 1.5, 2.0];
      const idx = rates.findIndex(function(r) {{ return Math.abs(r - (v.playbackRate || 1.0)) < 0.05; }});
      v.playbackRate = rates[(idx + 1) % rates.length];
    }} else if (action === 'exit') {{
      if (document.pictureInPictureElement) {{
        document.exitPictureInPicture().then(function() {{ reportPipState(v, false); }}).catch(function() {{}});
      }} else {{
        reportPipState(v, false);
      }}
      return;
    }}
    reportPipState(v, !!document.pictureInPictureElement);
  }};

  setInterval(function() {{
    if (document.pictureInPictureElement) {{
      reportPipState(document.pictureInPictureElement, true);
    }}
  }}, 1200);

  window.__samariumFind = function(q, backwards) {{
    if (!q) {{
      postIpc({{ type: 'find_count', count: 0 }});
      return;
    }}
    const text = (document.body && document.body.innerText) || '';
    const lower = text.toLowerCase();
    const needle = q.toLowerCase();
    let count = 0, pos = 0;
    while ((pos = lower.indexOf(needle, pos)) !== -1) {{
      count++; pos += needle.length;
      if (count > 999) break;
    }}
    postIpc({{ type: 'find_count', count: count }});
    if (typeof window.find === 'function') {{
      window.find(q, false, !!backwards, true, false, false, false);
    }}
  }};

  // 7. Auto-Reject Cookie Consent Banners
  let cookieClicked = false;
  function rejectCookieBanners() {{
    if (!window.__samariumAutoRejectCookies || cookieClicked) return;
    const selectors = [
      '#onetrust-reject-all-handler',
      '#CybotCookiebotDialogBodyButtonDecline',
      '#didomi-notice-disagree-button',
      '.qc-cmp2-summary-buttons button[mode="secondary"]',
      'button[data-testid="reject-all"]'
    ];
    for (let i = 0; i < selectors.length; i++) {{
      const btn = document.querySelector(selectors[i]);
      if (btn && btn.offsetParent !== null) {{
        btn.click();
        cookieClicked = true;
        return;
      }}
    }}
  }}

  function cleanAdsAndYoutube() {{
    if (window.__samariumAdblockEnabled && !isSiteAllowlisted()) {{
  syncCosmeticStyle();
      const frames = document.querySelectorAll('iframe[src]');
      for (let i = 0; i < frames.length; i++) {{
        if (isBlockedUrl(frames[i].src)) frames[i].remove();
      }}
      if (location.hostname.includes('youtube.com')) {{
        const skipBtn = document.querySelector(
          '.ytp-skip-ad-button, .ytp-ad-skip-button, .ytp-ad-skip-button-modern, .ytp-ad-skip-button-container button'
        );
        if (skipBtn) skipBtn.click();
        const player = document.querySelector('#movie_player');
        if (player && player.classList.contains('ad-showing')) {{
          const video = player.querySelector('video');
          if (video) {{
            video.muted = true;
            if (isFinite(video.duration) && video.duration > 0) {{
              video.currentTime = video.duration;
            }}
          }}
        }}
      }}
    }}
    rejectCookieBanners();
  }}

  // 8. Stack-safe DOM-to-Markdown, ARIA Snapshot (e1/e2 refs) & Bidirectional MCP RPC Bridge
  function isNodeHidden(el) {{
    if (!el || el.nodeType !== 1) return false;
    if (el.hidden || el.getAttribute('aria-hidden') === 'true') return true;
    try {{
      const st = window.getComputedStyle(el);
      if (st && (st.display === 'none' || st.visibility === 'hidden' || st.opacity === '0')) return true;
    }} catch (_) {{}}
    return false;
  }}

  window.__samariumToMarkdown = function(maxChars) {{
    const cap = maxChars || 12000;
    function toMd(el, depth, children, cells) {{
      if (!el) return '';
      if (el.nodeType === 3) return el.textContent || '';
      if (el.nodeType !== 1) return '';
      if (depth === 128) {{
        const stack = [{{ node: el, kids: el.childNodes || [], index: 0, children: '', cells: [] }}];
        while (stack.length) {{
          const frame = stack[stack.length - 1];
          if (frame.index < frame.kids.length) {{
            const child = frame.kids[frame.index++];
            if (child.nodeType === 3) frame.children += child.textContent || '';
            else if (child.nodeType === 1) stack.push({{ node: child, kids: child.childNodes || [], index: 0, children: '', cells: [] }});
            continue;
          }}
          const out = toMd(frame.node, -1, frame.children, frame.cells);
          stack.pop();
          if (!stack.length) return out;
          const parent = stack[stack.length - 1];
          parent.children += out;
          parent.cells.push(out);
        }}
      }}
      const tag = (el.tagName || '').toLowerCase();
      if (tag === 'script' || tag === 'style' || tag === 'noscript' || tag === 'link' || tag === 'meta' || tag === 'template' || tag === 'svg') return '';
      if (isNodeHidden(el)) return '';
      if (depth !== -1) {{
        children = '';
        cells = tag === 'tr' ? [] : null;
        const cn = el.childNodes || [];
        for (let i = 0; i < cn.length; i++) {{
          const converted = toMd(cn[i], depth + 1);
          children += converted;
          if (cells && cn[i].nodeType === 1) cells.push(converted);
        }}
      }}
      children = children.replace(/\n{{3,}}/g, '\n\n');
      switch (tag) {{
        case 'h1': return '\n# ' + children.trim() + '\n\n';
        case 'h2': return '\n## ' + children.trim() + '\n\n';
        case 'h3': return '\n### ' + children.trim() + '\n\n';
        case 'h4': return '\n#### ' + children.trim() + '\n\n';
        case 'h5': return '\n##### ' + children.trim() + '\n\n';
        case 'h6': return '\n###### ' + children.trim() + '\n\n';
        case 'p': return '\n' + children.trim() + '\n\n';
        case 'br': return '\n';
        case 'hr': return '\n---\n\n';
        case 'strong': case 'b': return children.trim() ? '**' + children.trim() + '**' : '';
        case 'em': case 'i': return children.trim() ? '*' + children.trim() + '*' : '';
        case 'code': return children.trim() ? '`' + children.trim() + '`' : '';
        case 'pre': return '\n```\n' + children.trim() + '\n```\n\n';
        case 'blockquote': return '\n> ' + children.trim().replace(/\n/g, '\n> ') + '\n\n';
        case 'a': {{
          const href = el.href || el.getAttribute('href') || '';
          if (href && children.trim()) return '[' + children.trim() + '](' + href + ')';
          return children;
        }}
        case 'img': {{
          const w = el.naturalWidth || el.width || 0;
          const h = el.naturalHeight || el.height || 0;
          if (w > 0 && w <= 2 && h > 0 && h <= 2) return '';
          const src = el.getAttribute('src') || '';
          const alt = (el.getAttribute('alt') || '').trim();
          if (!src || (!alt && src.startsWith('data:'))) return '';
          return '![' + alt + '](' + src + ')';
        }}
        case 'ul': case 'ol': return '\n' + children + '\n';
        case 'li': {{
          const lp = el.parentNode;
          const ord = lp && lp.tagName && lp.tagName.toLowerCase() === 'ol';
          const t = children.trim();
          return t ? (ord ? '1. ' : '- ') + t + '\n' : '';
        }}
        case 'table': return '\n' + children + '\n';
        case 'tr': {{
          const clean = (cells || []).map(function(c) {{ return c.trim().replace(/\n/g, ' '); }}).filter(Boolean);
          return clean.length ? '| ' + clean.join(' | ') + ' |\n' : '';
        }}
        case 'div': case 'section': case 'article': case 'main': case 'aside': case 'nav': case 'header': case 'footer':
          return '\n' + children;
        default: return children;
      }}
    }}
    const body = document.body || document.documentElement;
    if (!body) return '';
    let md = toMd(body, 0).replace(/\n{{3,}}/g, '\n\n').trim();
    if (md.length > cap) md = md.slice(0, cap) + '\n...(truncated)';
    return md;
  }};

  window.__samariumSnapshot = function(maxChars) {{
    const cap = maxChars || 4000;
    const prev = document.querySelectorAll('[data-samarium-ref]');
    for (let i = 0; i < prev.length; i++) prev[i].removeAttribute('data-samarium-ref');
    const selector = 'a[href], button, input:not([type="hidden"]), textarea, select, [role="button"], [role="link"], [role="textbox"], [role="checkbox"], [role="tab"], [contenteditable="true"]';
    const els = document.querySelectorAll(selector);
    const lines = [];
    let idx = 0;
    for (let i = 0; i < els.length && idx < 150; i++) {{
      const el = els[i];
      if (isNodeHidden(el)) continue;
      const rect = el.getBoundingClientRect ? el.getBoundingClientRect() : null;
      if (rect && rect.width === 0 && rect.height === 0) continue;
      idx += 1;
      const refId = 'e' + idx;
      el.setAttribute('data-samarium-ref', refId);
      const tag = (el.tagName || '').toLowerCase();
      let role = el.getAttribute('role') || '';
      if (!role) {{
        if (tag === 'a') role = 'link';
        else if (tag === 'button') role = 'button';
        else if (tag === 'select') role = 'combobox';
        else if (tag === 'textarea') role = 'textbox';
        else if (tag === 'input') {{
          const ty = (el.type || 'text').toLowerCase();
          role = (ty === 'submit' || ty === 'button') ? 'button' : (ty === 'checkbox' ? 'checkbox' : (ty === 'radio' ? 'radio' : 'textbox'));
        }} else role = 'control';
      }}
      let name = el.getAttribute('aria-label') || el.getAttribute('placeholder') || '';
      if (!name && el.id) {{
        const lbl = document.querySelector('label[for="' + CSS.escape(el.id) + '"]');
        if (lbl) name = lbl.innerText || lbl.textContent || '';
      }}
      if (!name) name = el.innerText || el.textContent || el.getAttribute('title') || el.getAttribute('name') || '';
      name = String(name).replace(/\s+/g, ' ').trim().slice(0, 80);
      let state = '';
      if (tag === 'input' || tag === 'textarea') {{
        const ty = (el.type || 'text').toLowerCase();
        if (ty === 'password') state = ' (password)';
        else if (ty === 'checkbox' || ty === 'radio') state = el.checked ? ' [checked]' : ' [unchecked]';
        else if (el.value) state = ' val="' + String(el.value).slice(0, 60) + '"';
      }} else if (tag === 'a' && el.href) {{
        state = ' -> ' + String(el.href).slice(0, 80);
      }}
      lines.push('[' + refId + '] ' + role + ' "' + name + '"' + state);
    }}
    let out = 'Title: ' + String(document.title || '').slice(0, 256) + '\nURL: ' + String(location.href || '').slice(0, 256) + '\n\n';
    if (lines.length) {{
      out += 'Interactive Elements:\n';
      for (let i = 0; i < lines.length; i++) {{
        if (out.length + lines[i].length + 2 > cap) {{
          out += '...(elements truncated)\n';
          break;
        }}
        out += lines[i] + '\n';
      }}
      out += '\n';
    }}
    const rem = cap - out.length;
    if (rem > 40) {{
      const md = window.__samariumToMarkdown(rem);
      out += 'Page Content:\n' + md;
    }}
    return out;
  }};

  function resolveTarget(target) {{
    if (!target) return null;
    const t = String(target).trim();
    if (/^e\d+$/i.test(t)) {{
      return document.querySelector('[data-samarium-ref="' + t.toLowerCase() + '"]');
    }}
    return document.querySelector(t);
  }}

  function setInputVal(el, text, clearFirst) {{
    const tag = (el.tagName || '').toLowerCase();
    const nextVal = clearFirst ? text : (String(el.value || '') + text);
    if (tag === 'input' || tag === 'textarea') {{
      const proto = tag === 'textarea' ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
      const desc = Object.getOwnPropertyDescriptor(proto, 'value');
      if (desc && desc.set) desc.set.call(el, nextVal);
      else el.value = nextVal;
      el.dispatchEvent(new Event('input', {{ bubbles: true }}));
      el.dispatchEvent(new Event('change', {{ bubbles: true }}));
    }} else if (el.isContentEditable) {{
      if (clearFirst) el.innerText = text;
      else el.innerText = (el.innerText || '') + text;
      el.dispatchEvent(new Event('input', {{ bubbles: true }}));
    }}
  }}

  // Track in-flight network count for samarium_wait_network_idle (#78) + visual agent highlight (#80)
  window.__samariumInFlight = 0;
  window.__samariumLastNetActivity = Date.now();
  function flashAgentHighlight(el) {{
    try {{
      if (!el || !el.style) return;
      const prev = el.style.outline;
      const prevShadow = el.style.boxShadow;
      el.style.outline = '2px solid #10b981';
      el.style.boxShadow = '0 0 12px rgba(16, 185, 129, 0.55)';
      setTimeout(function() {{
        el.style.outline = prev;
        el.style.boxShadow = prevShadow;
      }}, 900);
    }} catch (_) {{}}
  }}

  window.__samariumRpc = function(reqId, kind, payload) {{
    function reply(ok, val) {{
      postIpc({{ type: 'rpc_result', id: reqId, ok: !!ok, value: String(val == null ? '' : val) }});
    }}
    try {{
      if (kind === 'snapshot') {{
        reply(true, window.__samariumSnapshot(payload && payload.max_chars));
      }} else if (kind === 'markdown') {{
        reply(true, window.__samariumToMarkdown(payload && payload.max_chars));
      }} else if (kind === 'console') {{
        reply(true, JSON.stringify(window.__samariumConsole || [], null, 2));
      }} else if (kind === 'network') {{
        reply(true, JSON.stringify(window.__samariumNet || [], null, 2));
      }} else if (kind === 'click') {{
        const el = resolveTarget(payload.target);
        if (!el) return reply(false, 'Element not found (take a fresh samarium_snapshot if page changed): ' + payload.target);
        if (el.scrollIntoView) el.scrollIntoView({{ block: 'center', behavior: 'instant' }});
        flashAgentHighlight(el);
        el.click();
        reply(true, 'Clicked ' + payload.target + ' (<' + (el.tagName || '').toLowerCase() + '>)');
      }} else if (kind === 'type') {{
        const el = resolveTarget(payload.target);
        if (!el) return reply(false, 'Element not found: ' + payload.target);
        if (el.scrollIntoView) el.scrollIntoView({{ block: 'center', behavior: 'instant' }});
        flashAgentHighlight(el);
        el.focus();
        setInputVal(el, String(payload.text || ''), payload.clear_first !== false);
        if (payload.submit) {{
          if (el.form && typeof el.form.requestSubmit === 'function') el.form.requestSubmit();
          else if (el.form) el.form.submit();
          else el.dispatchEvent(new KeyboardEvent('keydown', {{ key: 'Enter', code: 'Enter', bubbles: true }}));
        }}
        reply(true, 'Typed into ' + payload.target);
      }} else if (kind === 'fill_form') {{
        const fields = payload.fields || [];
        let lastEl = null;
        for (let i = 0; i < fields.length; i++) {{
          const el = resolveTarget(fields[i][0]);
          if (!el) return reply(false, 'Form field not found: ' + fields[i][0]);
          el.focus();
          setInputVal(el, String(fields[i][1] || ''), true);
          lastEl = el;
        }}
        if (payload.submit && lastEl) {{
          if (lastEl.form && typeof lastEl.form.requestSubmit === 'function') lastEl.form.requestSubmit();
          else if (lastEl.form) lastEl.form.submit();
        }}
        reply(true, 'Filled ' + fields.length + ' form field(s)');
      }} else if (kind === 'press_key') {{
        const el = payload.target ? resolveTarget(payload.target) : (document.activeElement || document.body);
        if (!el) return reply(false, 'Target element not found: ' + payload.target);
        if (el.focus) el.focus();
        const k = String(payload.key || 'Enter');
        el.dispatchEvent(new KeyboardEvent('keydown', {{ key: k, bubbles: true, cancelable: true }}));
        el.dispatchEvent(new KeyboardEvent('keyup', {{ key: k, bubbles: true, cancelable: true }}));
        if (k === 'Enter' && el.form) {{
          if (typeof el.form.requestSubmit === 'function') el.form.requestSubmit();
          else el.form.submit();
        }}
        reply(true, 'Pressed key: ' + k);
      }} else if (kind === 'select_option') {{
        const el = resolveTarget(payload.target);
        if (!el || (el.tagName || '').toLowerCase() !== 'select') return reply(false, '<select> not found: ' + payload.target);
        const want = String(payload.value || '');
        let matched = false;
        for (let i = 0; i < el.options.length; i++) {{
          const opt = el.options[i];
          if (opt.value === want || (opt.text || '').trim() === want) {{
            el.selectedIndex = i;
            matched = true;
            break;
          }}
        }}
        if (!matched) return reply(false, 'Option not found: ' + want);
        el.dispatchEvent(new Event('input', {{ bubbles: true }}));
        el.dispatchEvent(new Event('change', {{ bubbles: true }}));
        reply(true, 'Selected option: ' + want);
      }} else if (kind === 'wait_for') {{
        const deadline = Date.now() + (payload.timeout_ms || 10000);
        const check = function() {{
          const selOk = !payload.selector || !!document.querySelector(payload.selector);
          const txtOk = !payload.text || ((document.body && document.body.innerText) || '').includes(payload.text);
          if (selOk && txtOk) {{
            return reply(true, 'Condition matched');
          }}
          if (Date.now() >= deadline) {{
            return reply(false, 'Timed out waiting for condition');
          }}
          setTimeout(check, 100);
        }};
        check();
      }} else if (kind === 'wait_network_idle') {{
        const quietMs = (payload && payload.quiet_ms) || 500;
        const deadline = Date.now() + ((payload && payload.timeout_ms) || 10000);
        const pollIdle = function() {{
          const since = Date.now() - (window.__samariumLastNetActivity || 0);
          if ((window.__samariumInFlight || 0) <= 0 && since >= quietMs && document.readyState === 'complete') {{
            return reply(true, 'Network idle for ' + quietMs + 'ms');
          }}
          if (Date.now() >= deadline) {{
            return reply(true, 'Network idle timeout reached (proceeding)');
          }}
          setTimeout(pollIdle, 120);
        }};
        pollIdle();
      }} else if (kind === 'yt_transcript') {{
        try {{
          const segs = Array.from(document.querySelectorAll('ytd-transcript-segment-renderer')).slice(0, 120);
          if (segs.length) {{
            const txt = segs.map(function(s) {{
              const t = (s.querySelector('.segment-timestamp') && s.querySelector('.segment-timestamp').innerText || '').trim();
              const b = (s.querySelector('.segment-text') && s.querySelector('.segment-text').innerText || '').trim();
              return t + ' ' + b;
            }}).join('\n');
            return reply(true, txt);
          }}
          const title = document.title || '';
          const desc = (document.querySelector('#description-inline-expander, #description') && document.querySelector('#description-inline-expander, #description').innerText) || '';
          reply(true, 'Title: ' + title + '\n\nDescription/Chapters:\n' + desc.slice(0, 6000));
        }} catch (e) {{
          reply(false, String(e));
        }}
      }} else if (kind === 'eval_js') {{
        const code = String(payload.code || '');
        let settled = false;
        const timer = setTimeout(function() {{
          if (!settled) {{ settled = true; reply(false, 'JS evaluation timed out'); }}
        }}, payload.timeout_ms || 5000);
        const finish = function(ok, res) {{
          if (settled) return;
          settled = true;
          clearTimeout(timer);
          if (!ok) return reply(false, res && res.message ? res.message : String(res));
          if (res === undefined) return reply(true, 'undefined');
          if (res === null) return reply(true, 'null');
          if (typeof res === 'string') return reply(true, res);
          try {{ reply(true, JSON.stringify(res, null, 2)); }} catch (_) {{ reply(true, String(res)); }}
        }};
        try {{
          const val = (0, eval)(code);
          if (val && typeof val.then === 'function') {{
            val.then(function(v) {{ finish(true, v); }}, function(e) {{ finish(false, e); }});
          }} else {{
            finish(true, val);
          }}
        }} catch (e) {{
          finish(false, e);
        }}
      }} else {{
        reply(false, 'Unknown RPC kind: ' + kind);
      }}
    }} catch (err) {{
      reply(false, err && err.message ? err.message : String(err));
    }}
  }};

  // Periodically sync active page title/URL/Markdown/scrollY to Samarium for Multi-AI Sidebar, Web Clipper & Duplicate Scroll Clone
  let lastSummaryKey = '';
  function publishPageSummary() {{
    try {{
      const title = String(document.title || '').slice(0, 256);
      const href = String(location.href || '');
      const md = window.__samariumToMarkdown(12000);
      const scrollY = Math.max(0, Math.round(window.scrollY || window.pageYOffset || 0));
      const key = title + '|' + href + '|' + md.length + '|' + Math.round(scrollY / 40);
      if (key !== lastSummaryKey && href && !href.startsWith('about:')) {{
        lastSummaryKey = key;
        postIpc({{ type: 'page_summary', title: title, url: href, markdown: md, scroll_y: scrollY }});
      }}
    }} catch (_) {{}}
  }}
  setInterval(publishPageSummary, 2500);
  window.addEventListener('load', function() {{ setTimeout(publishPageSummary, 500); }}, {{ once: true }});

  // Intercept middle-click, Ctrl+Click (background tab), Alt+Shift+Click (Split-Screen), and Custom Right-Click Context Menu (#33)
  function findAnchorHref(target) {{
    if (!target || typeof target.closest !== 'function') return null;
    const a = target.closest('a[href]');
    if (!a || !a.href) return null;
    if (a.href.startsWith('http://') || a.href.startsWith('https://')) return a.href;
    return null;
  }}
  document.addEventListener('contextmenu', function(e) {{
    if (window.__samariumCustomCtxMenu === false || e.shiftKey) return;
    e.preventDefault();
    const href = findAnchorHref(e.target);
    const img = e.target && e.target.closest ? e.target.closest('img[src]') : null;
    const sel = (window.getSelection && String(window.getSelection() || '').trim()) || '';
    postIpc({{
      type: 'context_menu',
      x: e.clientX || 0,
      y: e.clientY || 0,
      href: href,
      selection: sel.slice(0, 600),
      img_src: img && img.src ? String(img.src) : null
    }});
  }}, true);
  document.addEventListener('auxclick', function(e) {{
    if (e.button === 1) {{
      const href = findAnchorHref(e.target);
      if (href) {{
        e.preventDefault();
        e.stopPropagation();
        postIpc({{ type: 'open_bg_tab', url: href }});
      }}
    }}
  }}, true);
  document.addEventListener('click', function(e) {{
    if (e.button === 0 && e.altKey && e.shiftKey) {{
      const href = findAnchorHref(e.target);
      if (href) {{
        e.preventDefault();
        e.stopPropagation();
        postIpc({{ type: 'open_split_tab', url: href }});
      }}
      return;
    }}
    if (e.button === 0 && (e.ctrlKey || e.metaKey) && !e.altKey) {{
      const href = findAnchorHref(e.target);
      if (href) {{
        e.preventDefault();
        e.stopPropagation();
        postIpc({{ type: 'open_bg_tab', url: href }});
      }}
    }}
  }}, true);

  syncCosmeticStyle();
  if (document.readyState === 'loading') {{
    document.addEventListener('DOMContentLoaded', cleanAdsAndYoutube, {{ once: true }});
  }} else {{
    cleanAdsAndYoutube();
  }}

  let scheduled = false;
  const observer = new MutationObserver(function() {{
    if (scheduled) return;
    scheduled = true;
    setTimeout(function() {{
      scheduled = false;
      cleanAdsAndYoutube();
    }}, 260);
  }});
  if (document.documentElement) {{
    observer.observe(document.documentElement, {{ childList: true, subtree: true }});
  }} else {{
    document.addEventListener('DOMContentLoaded', function() {{
      if (document.documentElement) {{
        observer.observe(document.documentElement, {{ childList: true, subtree: true }});
      }}
    }}, {{ once: true }});
  }}
}})();"#
        )
    });

    let allow_json = serde_json::to_string(allowlist).unwrap_or_else(|_| "[]".to_string());
    let custom_json = serde_json::to_string(custom_rules).unwrap_or_else(|_| "[]".to_string());
    let zoom_css = if zoom_percent != 100 {
        format!("document.addEventListener('DOMContentLoaded', function(){{ if(document.documentElement) document.documentElement.style.zoom = '{zoom_percent}%'; }}, {{once:true}});")
    } else {
        String::new()
    };

    let plugins_payload: Vec<serde_json::Value> = plugins
        .iter()
        .filter(|p| p.enabled)
        .map(|p| {
            serde_json::json!({
                "id": p.id,
                "match_urls": p.match_urls,
                "css": p.inject_css,
                "js": p.inject_js,
            })
        })
        .collect();
    let plugins_json = serde_json::to_string(&plugins_payload).unwrap_or_else(|_| "[]".to_string());
    let plugin_runner = format!(
        r#"(function(){{
  var plugins = {plugins_json};
  function urlMatches(pat, href) {{
    var p = (pat || '').trim().toLowerCase();
    if (!p || p === '*' || p === '*://*/*') return true;
    var h = (href || '').toLowerCase();
    if (p.indexOf('*') !== -1) {{
      var parts = p.split('*').filter(Boolean);
      var idx = 0;
      for (var i = 0; i < parts.length; i++) {{
        var pos = h.indexOf(parts[i], idx);
        if (pos === -1) return false;
        idx = pos + parts[i].length;
      }}
      return true;
    }}
    return h.indexOf(p) !== -1;
  }}
  function runPlugins() {{
    var href = window.location.href || '';
    for (var i = 0; i < plugins.length; i++) {{
      var pl = plugins[i];
      if (!pl || !Array.isArray(pl.match_urls)) continue;
      var matched = false;
      for (var j = 0; j < pl.match_urls.length; j++) {{
        if (urlMatches(pl.match_urls[j], href)) {{ matched = true; break; }}
      }}
      if (!matched) continue;
      if (pl.css && pl.css.trim()) {{
        var sid = 'samarium-plugin-css-' + pl.id;
        if (!document.getElementById(sid)) {{
          var st = document.createElement('style');
          st.id = sid;
          st.textContent = pl.css;
          (document.head || document.documentElement).appendChild(st);
        }}
      }}
      if (pl.js && pl.js.trim()) {{
        try {{
          (new Function(pl.js))();
        }} catch (e) {{
          console.warn('[Samarium Plugin]', pl.id, e);
        }}
      }}
    }}
  }}
  if (document.readyState === 'loading') {{
    document.addEventListener('DOMContentLoaded', runPlugins, {{ once: true }});
  }} else {{
    runPlugins();
  }}
}})();"#
    );

    let fp_script = build_anti_fingerprint_script(persona);

    format!(
        "window.__samariumAdblockEnabled = {};\nwindow.__samariumAutoRejectCookies = {};\nwindow.__samariumAllowlist = {};\nwindow.__samariumCustomRules = {};\n{}\n{}\n{}\n{}",
        if adblock_enabled { "true" } else { "false" },
        if auto_reject_cookies { "true" } else { "false" },
        allow_json,
        custom_json,
        zoom_css,
        fp_script,
        base,
        plugin_runner
    )
}

pub fn should_auto_webview(url: &str) -> bool {
    let Ok(parsed) = url::Url::parse(url) else {
        return false;
    };
    let Some(host) = parsed.host_str() else {
        return false;
    };
    let h = host.to_ascii_lowercase();
    AUTO_WEBVIEW_DOMAINS
        .iter()
        .any(|d| h == *d || h.ends_with(&format!(".{d}")))
}

struct ManagedWebView {
    webview: WebView,
    last_url: String,
    last_bounds: Option<Rect>,
    last_active: Instant,
    visible: bool,
    container: Option<String>,
}

/// Describes one WebView2 surface that should be visible in the current frame
/// (active tab, up to 3 extra split panes, or a persistent sidebar web panel).
pub struct WebViewSlot<'a> {
    pub tab_id: u64,
    pub url: &'a str,
    pub rect: Rect,
    pub zoom_percent: u32,
    pub container: Option<&'a str>,
}

/// Manages native Windows Edge WebView2 child surfaces with aggressive RAM saving,
/// multi-pane Split View, isolated Multi-Account Containers, 3-layer Ad & Tracker Shield,
/// IPC telemetry, cookie rejection, PiP, zoom, find, and autofill.
pub struct WebViewHost {
    web_context: WebContext,
    container_contexts: HashMap<String, WebContext>,
    views: HashMap<u64, ManagedWebView>,
    adblock_enabled: Arc<AtomicBool>,
    auto_reject_cookies: Arc<AtomicBool>,
    allowlist: Arc<Mutex<Vec<String>>>,
    custom_rules: Arc<Mutex<Vec<String>>>,
    plugins: Arc<Mutex<Vec<browser_plugins::PluginManifest>>>,
    download_dir: Arc<Mutex<std::path::PathBuf>>,
    persona: PersonaConfig,
    ipc_tx: Option<Sender<WebViewIpcEvent>>,
}

impl Default for WebViewHost {
    fn default() -> Self {
        Self::new(true, true, Vec::new(), Vec::new(), PersonaConfig::default(), None)
    }
}

impl WebViewHost {
    pub fn new(
        adblock_enabled: bool,
        auto_reject_cookies: bool,
        allowlist: Vec<String>,
        custom_rules: Vec<String>,
        persona: PersonaConfig,
        ipc_tx: Option<Sender<WebViewIpcEvent>>,
    ) -> Self {
        let subdir = persona.sanitized_profile_dir();
        let data_dir = directories::ProjectDirs::from("dev", "Samarium", "SamariumBrowser")
            .map(|p| p.data_dir().join(&subdir));
        Self {
            web_context: WebContext::new(data_dir),
            container_contexts: HashMap::new(),
            views: HashMap::new(),
            adblock_enabled: Arc::new(AtomicBool::new(adblock_enabled)),
            auto_reject_cookies: Arc::new(AtomicBool::new(auto_reject_cookies)),
            allowlist: Arc::new(Mutex::new(allowlist)),
            custom_rules: Arc::new(Mutex::new(custom_rules)),
            plugins: Arc::new(Mutex::new(Vec::new())),
            download_dir: Arc::new(Mutex::new(
                directories::UserDirs::new()
                    .and_then(|u| u.download_dir().map(|p| p.to_path_buf()))
                    .unwrap_or_else(|| std::path::PathBuf::from("C:\\Users\\Downloads")),
            )),
            persona,
            ipc_tx,
        }
    }

    pub fn set_download_dir(&self, dir: &str) {
        if let Ok(mut g) = self.download_dir.lock() {
            *g = std::path::PathBuf::from(dir);
        }
    }

    /// Switch to an isolated profile WebContext (cookies, localStorage, proxy, timezone, fingerprint seed, CDP port).
    pub fn switch_persona(&mut self, persona: PersonaConfig) {
        for (_, managed) in self.views.drain() {
            let _ = managed.webview.set_visible(false);
        }
        let subdir = persona.sanitized_profile_dir();
        let data_dir = directories::ProjectDirs::from("dev", "Samarium", "SamariumBrowser")
            .map(|p| p.data_dir().join(&subdir));
        self.web_context = WebContext::new(data_dir);
        self.container_contexts.clear();
        self.persona = persona;
    }

    pub fn sync_plugins(&self, plugins: &[browser_plugins::PluginManifest]) {
        if let Ok(mut g) = self.plugins.lock() {
            *g = plugins.to_vec();
        }
    }

    pub fn sync_privacy_settings(
        &self,
        adblock_enabled: bool,
        auto_reject_cookies: bool,
        allowlist: &[String],
        custom_rules: &[String],
    ) {
        self.adblock_enabled.store(adblock_enabled, Ordering::Relaxed);
        self.auto_reject_cookies
            .store(auto_reject_cookies, Ordering::Relaxed);
        if let Ok(mut g) = self.allowlist.lock() {
            *g = allowlist.to_vec();
        }
        if let Ok(mut g) = self.custom_rules.lock() {
            *g = custom_rules.to_vec();
        }
        let allow_json = serde_json::to_string(allowlist).unwrap_or_else(|_| "[]".to_string());
        let custom_json = serde_json::to_string(custom_rules).unwrap_or_else(|_| "[]".to_string());
        let js = format!(
            "window.__samariumAutoRejectCookies = {}; if (window.__samariumSetAdblock) window.__samariumSetAdblock({}, {}, {});",
            if auto_reject_cookies { "true" } else { "false" },
            if adblock_enabled { "true" } else { "false" },
            allow_json,
            custom_json
        );
        for managed in self.views.values() {
            let _ = managed.webview.evaluate_script(&js);
        }
    }

    pub fn live_count(&self) -> usize {
        self.views.len()
    }

    pub fn has_live_view(&self, tab_id: u64) -> bool {
        self.views.contains_key(&tab_id)
    }

    /// Ensure all requested WebView2 slots (1..=4 split panes + optional sidebar web panel)
    /// are created, positioned, and visible simultaneously, while hiding all other views.
    /// Returns `(errors, views_changed)` where `views_changed` is true if any child HWND was
    /// created, shown, hidden, or resized (requiring Win32 `SetWindowRgn` clip re-application).
    pub fn sync_visible_views(
        &mut self,
        slots: &[WebViewSlot<'_>],
        frame: &eframe::Frame,
    ) -> (Vec<(u64, String)>, bool) {
        let now = Instant::now();
        let wanted_ids: std::collections::HashSet<u64> = slots.iter().map(|s| s.tab_id).collect();
        let max_live = slots.len().max(2);
        let mut views_changed = false;

        for (&id, managed) in &mut self.views {
            if !wanted_ids.contains(&id) && managed.visible {
                let _ = managed.webview.set_visible(false);
                managed.visible = false;
                views_changed = true;
            }
        }

        let stale_ids: Vec<u64> = self
            .views
            .iter()
            .filter(|&(&id, m)| !wanted_ids.contains(&id) && m.last_active.elapsed().as_secs() >= 30)
            .map(|(&id, _)| id)
            .collect();
        for id in stale_ids {
            self.views.remove(&id);
        }

        let mut errors = Vec::new();
        for slot in slots {
            let tab_id = slot.tab_id;
            let url = slot.url;
            let viewport_rect = slot.rect;
            let zoom_percent = slot.zoom_percent;
            let container_opt = slot.container.map(|c| c.to_string());
            let wry_rect = to_wry_rect(viewport_rect);

            // If a tab's container changed, recreate its WebView under the isolated WebContext
            if let Some(existing) = self.views.get(&tab_id) {
                if existing.container != container_opt {
                    if let Some(old) = self.views.remove(&tab_id) {
                        let _ = old.webview.set_visible(false);
                    }
                }
            }

            if let Some(managed) = self.views.get_mut(&tab_id) {
                managed.last_active = now;
                if managed.last_url != url {
                    let _ = managed.webview.load_url(url);
                    managed.last_url = url.to_string();
                }
                let bounds_changed = managed
                    .last_bounds
                    .map(|r| {
                        (r.min - viewport_rect.min).length() > 0.5
                            || (r.size() - viewport_rect.size()).length() > 0.5
                    })
                    .unwrap_or(true);
                if bounds_changed {
                    let _ = managed.webview.set_bounds(wry_rect);
                    managed.last_bounds = Some(viewport_rect);
                    views_changed = true;
                }
                if !managed.visible {
                    let _ = managed.webview.set_visible(true);
                    managed.visible = true;
                    views_changed = true;
                }
                continue;
            }

            while self.views.len() >= max_live {
                if let Some((&oldest_id, _)) = self
                    .views
                    .iter()
                    .filter(|&(&id, _)| !wanted_ids.contains(&id))
                    .min_by_key(|(_, m)| m.last_active)
                {
                    self.views.remove(&oldest_id);
                    views_changed = true;
                } else {
                    break;
                }
            }

            match self.create_webview(tab_id, url, viewport_rect, zoom_percent, container_opt.as_deref(), frame) {
                Ok(managed) => {
                    self.views.insert(tab_id, managed);
                    views_changed = true;
                }
                Err(e) => errors.push((tab_id, e)),
            }
        }
        (errors, views_changed)
    }

    fn create_webview(
        &mut self,
        tab_id: u64,
        url: &str,
        viewport_rect: Rect,
        zoom_percent: u32,
        container: Option<&str>,
        frame: &eframe::Frame,
    ) -> Result<ManagedWebView, String> {
        let now = Instant::now();
        let wry_rect = to_wry_rect(viewport_rect);
        let adblock_flag_nav = Arc::clone(&self.adblock_enabled);
        let adblock_flag_popup = Arc::clone(&self.adblock_enabled);
        let allow_vec = self.allowlist.lock().map(|g| g.clone()).unwrap_or_default();
        let custom_vec = self
            .custom_rules
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default();
        let plugins_vec = self.plugins.lock().map(|g| g.clone()).unwrap_or_default();
        let init_script = build_webview_init_script(
            self.adblock_enabled.load(Ordering::Relaxed),
            self.auto_reject_cookies.load(Ordering::Relaxed),
            &allow_vec,
            &custom_vec,
            zoom_percent,
            &plugins_vec,
            &self.persona,
        );
        let ipc_tx = self.ipc_tx.clone();
        let ipc_tx_new_win = self.ipc_tx.clone();
        let ipc_tx_nav = self.ipc_tx.clone();
        let ipc_tx_dl_start = self.ipc_tx.clone();
        let ipc_tx_dl_done = self.ipc_tx.clone();
        let dl_dir_ref = Arc::clone(&self.download_dir);

        let web_ctx: &mut WebContext = if let Some(cid) = container.filter(|c| !c.trim().is_empty()) {
            let clean: String = cid
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
                .collect();
            let key = if clean.is_empty() { "default".to_string() } else { clean };
            let subdir = format!("{}_container_{}", self.persona.sanitized_profile_dir(), key);
            self.container_contexts.entry(key).or_insert_with(|| {
                let dir = directories::ProjectDirs::from("dev", "Samarium", "SamariumBrowser")
                    .map(|p| p.data_dir().join(&subdir));
                WebContext::new(dir)
            })
        } else {
            &mut self.web_context
        };

        let builder = WebViewBuilder::with_web_context(web_ctx)
            .with_url(url)
            .with_bounds(wry_rect)
            .with_autoplay(true)
            .with_devtools(true)
            .with_initialization_script(&init_script)
            .with_ipc_handler(move |req| {
                if let Some(tx) = &ipc_tx {
                    if let Ok(val) = serde_json::from_str::<serde_json::Value>(req.body()) {
                        match val["type"].as_str().unwrap_or("") {
                            "ad_blocked" => {
                                let delta = val["delta"].as_u64().unwrap_or(1) as usize;
                                let _ = tx.send(WebViewIpcEvent::AdBlocked { tab_id, delta });
                            }
                            "audio" => {
                                let playing = val["playing"].as_bool().unwrap_or(false);
                                let _ = tx.send(WebViewIpcEvent::AudioState { tab_id, playing });
                            }
                            "find_count" => {
                                let count = val["count"].as_u64().unwrap_or(0) as usize;
                                let _ = tx.send(WebViewIpcEvent::FindCount { count });
                            }
                            "rpc_result" => {
                                let req_id = val["id"].as_u64().unwrap_or(0);
                                let ok = val["ok"].as_bool().unwrap_or(false);
                                let value = val["value"].as_str().unwrap_or("").to_string();
                                let _ = tx.send(WebViewIpcEvent::RpcResult { req_id, ok, value });
                            }
                            "open_bg_tab" => {
                                let url = val["url"].as_str().unwrap_or("").to_string();
                                if url.starts_with("http://") || url.starts_with("https://") {
                                    let _ = tx.send(WebViewIpcEvent::OpenNewTab {
                                        tab_id,
                                        url,
                                        background: true,
                                    });
                                }
                            }
                            "open_split_tab" => {
                                let url = val["url"].as_str().unwrap_or("").to_string();
                                if url.starts_with("http://") || url.starts_with("https://") {
                                    let _ = tx.send(WebViewIpcEvent::OpenInSplit { tab_id, url });
                                }
                            }
                            "pip_state" => {
                                let _ = tx.send(WebViewIpcEvent::PipState {
                                    tab_id,
                                    active: val["active"].as_bool().unwrap_or(false),
                                    paused: val["paused"].as_bool().unwrap_or(false),
                                    muted: val["muted"].as_bool().unwrap_or(false),
                                    rate: val["rate"].as_f64().unwrap_or(1.0) as f32,
                                    current_time: val["current_time"].as_f64().unwrap_or(0.0) as f32,
                                    duration: val["duration"].as_f64().unwrap_or(0.0) as f32,
                                    title: val["title"].as_str().unwrap_or("").to_string(),
                                });
                            }
                            "context_menu" => {
                                let _ = tx.send(WebViewIpcEvent::PageContextMenu {
                                    tab_id,
                                    x: val["x"].as_f64().unwrap_or(0.0) as f32,
                                    y: val["y"].as_f64().unwrap_or(0.0) as f32,
                                    href: val["href"].as_str().map(str::to_string),
                                    selection: val["selection"].as_str().unwrap_or("").to_string(),
                                    img_src: val["img_src"].as_str().map(str::to_string),
                                });
                            }
                            "media_device" => {
                                let _ = tx.send(WebViewIpcEvent::MediaDeviceActive {
                                    tab_id,
                                    active: val["active"].as_bool().unwrap_or(false),
                                    kind: val["kind"].as_str().unwrap_or("").to_string(),
                                });
                            }
                            "cookie_jar" => {
                                let _ = tx.send(WebViewIpcEvent::CookieJarSnapshot {
                                    cookies: val["cookies"].as_str().unwrap_or("").to_string(),
                                });
                            }
                            "element_zapped" => {
                                let _ = tx.send(WebViewIpcEvent::ElementZapped {
                                    domain: val["domain"].as_str().unwrap_or("").to_string(),
                                    selector: val["selector"].as_str().unwrap_or("").to_string(),
                                });
                            }
                            "page_summary" => {
                                let title = val["title"].as_str().unwrap_or("").to_string();
                                let url = val["url"].as_str().unwrap_or("").to_string();
                                let markdown = val["markdown"].as_str().unwrap_or("").to_string();
                                let scroll_y = val["scroll_y"].as_f64().unwrap_or(0.0) as f32;
                                let _ = tx.send(WebViewIpcEvent::PageSummary {
                                    tab_id,
                                    title,
                                    url,
                                    markdown,
                                    scroll_y,
                                });
                            }
                            _ => {}
                        }
                    }
                }
            })
            .with_navigation_handler(move |nav_url| {
                if adblock_flag_nav.load(Ordering::Relaxed) {
                    let blocker = AdBlocker::new(true);
                    if blocker.should_block(&nav_url) {
                        return false;
                    }
                }
                if nav_url.starts_with("http://") || nav_url.starts_with("https://") {
                    if let Some(tx) = &ipc_tx_nav {
                        let _ = tx.send(WebViewIpcEvent::NavigationHop {
                            tab_id,
                            url: nav_url,
                        });
                    }
                }
                true
            })
            .with_download_started_handler(move |url, dest_path| {
                let filename = dest_path
                    .file_name()
                    .map(|f| f.to_string_lossy().to_string())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| {
                        url.rsplit('/')
                            .next()
                            .unwrap_or("download.bin")
                            .split('?')
                            .next()
                            .unwrap_or("download.bin")
                            .to_string()
                    });
                if let Ok(base_dir) = dl_dir_ref.lock() {
                    let _ = std::fs::create_dir_all(&*base_dir);
                    *dest_path = base_dir.join(&filename);
                }
                if let Some(tx) = &ipc_tx_dl_start {
                    let _ = tx.send(WebViewIpcEvent::DownloadStarted {
                        url,
                        filename,
                        save_path: dest_path.to_string_lossy().to_string(),
                    });
                }
                true
            })
            .with_download_completed_handler(move |url, path, success| {
                if let Some(tx) = &ipc_tx_dl_done {
                    let _ = tx.send(WebViewIpcEvent::DownloadCompleted {
                        url,
                        save_path: path
                            .map(|p| p.to_string_lossy().to_string())
                            .unwrap_or_default(),
                        success,
                    });
                }
            })
            .with_new_window_req_handler(move |popup_url| {
                if adblock_flag_popup.load(Ordering::Relaxed) {
                    let blocker = AdBlocker::new(true);
                    if blocker.should_block(&popup_url) {
                        return false;
                    }
                }
                if popup_url.starts_with("http://") || popup_url.starts_with("https://") {
                    if let Some(tx) = &ipc_tx_new_win {
                        let _ = tx.send(WebViewIpcEvent::OpenNewTab {
                            tab_id,
                            url: popup_url,
                            background: true,
                        });
                    }
                }
                false
            });

        #[cfg(target_os = "windows")]
        let browser_args = self.persona.build_browser_args();
        #[cfg(target_os = "windows")]
        let builder = builder.with_additional_browser_args(&browser_args);

        let webview = builder
            .build_as_child(frame)
            .map_err(|e| format!("WebView2 init failed: {e}"))?;

        Ok(ManagedWebView {
            webview,
            last_url: url.to_string(),
            last_bounds: Some(viewport_rect),
            last_active: now,
            visible: true,
            container: container.map(|c| c.to_string()),
        })
    }

    pub fn hide_all(&mut self) {
        for managed in self.views.values_mut() {
            if managed.visible {
                let _ = managed.webview.set_visible(false);
                managed.visible = false;
            }
        }
    }

    pub fn suspend_inactive(&mut self, keep_tab_id: Option<u64>) -> usize {
        let to_remove: Vec<u64> = self
            .views
            .keys()
            .copied()
            .filter(|&id| Some(id) != keep_tab_id)
            .collect();
        let count = to_remove.len();
        for id in to_remove {
            if let Some(m) = self.views.remove(&id) {
                let _ = m.webview.set_visible(false);
            }
        }
        count
    }

    pub fn navigate(&mut self, tab_id: u64, url: &str) {
        if let Some(managed) = self.views.get_mut(&tab_id) {
            managed.last_active = Instant::now();
            let _ = managed.webview.load_url(url);
            managed.last_url = url.to_string();
        }
    }

    pub fn go_back(&self, tab_id: u64) {
        if let Some(managed) = self.views.get(&tab_id) {
            let _ = managed.webview.evaluate_script("history.back()");
        }
    }

    pub fn go_forward(&self, tab_id: u64) {
        if let Some(managed) = self.views.get(&tab_id) {
            let _ = managed.webview.evaluate_script("history.forward()");
        }
    }

    pub fn reload(&self, tab_id: u64) {
        if let Some(managed) = self.views.get(&tab_id) {
            let _ = managed.webview.evaluate_script("location.reload()");
        }
    }

    pub fn print_page(&self, tab_id: u64) {
        if let Some(managed) = self.views.get(&tab_id) {
            let _ = managed.webview.evaluate_script("window.print()");
        }
    }

    pub fn kill_media_devices(&self, tab_id: u64) {
        if let Some(managed) = self.views.get(&tab_id) {
            let _ = managed.webview.evaluate_script(
                "if (window.__samariumKillMediaDevices) window.__samariumKillMediaDevices();",
            );
        }
    }

    pub fn clear_tab_site_data(&self, tab_id: u64) {
        if let Some(managed) = self.views.get(&tab_id) {
            let _ = managed.webview.evaluate_script(
                "try{localStorage.clear();sessionStorage.clear();document.cookie.split(';').forEach(c=>{const k=c.split('=')[0].trim();if(k)document.cookie=k+'=;expires=Thu, 01 Jan 1970 00:00:00 GMT;path=/';});}catch(_){}",
            );
        }
    }

    pub fn request_cookie_jar(&self, tab_id: u64) {
        if let Some(managed) = self.views.get(&tab_id) {
            let _ = managed.webview.evaluate_script(
                "if(window.ipc) window.ipc.postMessage(JSON.stringify({type:'cookie_jar', cookies: document.cookie || ''}));",
            );
        }
    }

    pub fn delete_cookie(&self, tab_id: u64, name: &str) {
        if let Some(managed) = self.views.get(&tab_id) {
            let n = serde_json::to_string(name).unwrap_or_else(|_| "\"\"".into());
            let js = format!(
                "document.cookie = {n} + '=;expires=Thu, 01 Jan 1970 00:00:00 GMT;path=/'; if(window.ipc) window.ipc.postMessage(JSON.stringify({{type:'cookie_jar', cookies: document.cookie || ''}}));"
            );
            let _ = managed.webview.evaluate_script(&js);
        }
    }

    /// #61 Inject live Zen/Arc Boost CSS into a WebView2 tab
    pub fn apply_site_boost_css(&self, tab_id: u64, css: &str) {
        if let Some(managed) = self.views.get(&tab_id) {
            let c_json = serde_json::to_string(css).unwrap_or_else(|_| "\"\"".into());
            let js = format!(
                r#"(function(css){{
                  let el = document.getElementById('__samarium_boost_css');
                  if (!css) {{ if (el) el.remove(); return; }}
                  if (!el) {{ el = document.createElement('style'); el.id = '__samarium_boost_css'; (document.head || document.documentElement).appendChild(el); }}
                  el.textContent = css;
                }})({c_json});"#
            );
            let _ = managed.webview.evaluate_script(&js);
        }
    }

    /// #64 Auto-Dark Mode dynamic CSS inverter (preserves images & videos)
    pub fn set_auto_dark_mode(&self, tab_id: u64, enabled: bool) {
        if let Some(managed) = self.views.get(&tab_id) {
            let css = if enabled {
                "html { filter: invert(0.92) hue-rotate(180deg) !important; background: #111 !important; } img, video, picture, canvas, svg, iframe { filter: invert(1) hue-rotate(180deg) !important; }"
            } else {
                ""
            };
            let c_json = serde_json::to_string(css).unwrap_or_else(|_| "\"\"".into());
            let js = format!(
                r#"(function(css){{
                  let el = document.getElementById('__samarium_autodark_css');
                  if (!css) {{ if (el) el.remove(); return; }}
                  if (!el) {{ el = document.createElement('style'); el.id = '__samarium_autodark_css'; (document.head || document.documentElement).appendChild(el); }}
                  el.textContent = css;
                }})({c_json});"#
            );
            let _ = managed.webview.evaluate_script(&js);
        }
    }

    /// #62 Interactive Element Zapper (uBlock Picker Mode)
    pub fn start_element_zapper(&self, tab_id: u64) {
        if let Some(managed) = self.views.get(&tab_id) {
            let js = r#"(function(){
              if (window.__samariumZapperActive) return;
              window.__samariumZapperActive = true;
              let lastEl = null, prevOutline = '';
              function cssPath(el) {
                if (el.id) return '#' + CSS.escape(el.id);
                let tag = (el.tagName || 'div').toLowerCase();
                if (el.className && typeof el.className === 'string') {
                  const cls = el.className.trim().split(/\s+/).filter(Boolean).slice(0,2).map(c => '.' + CSS.escape(c)).join('');
                  if (cls) return tag + cls;
                }
                return tag;
              }
              function onMove(e) {
                if (lastEl) lastEl.style.outline = prevOutline;
                lastEl = e.target;
                if (lastEl && lastEl.style) {
                  prevOutline = lastEl.style.outline;
                  lastEl.style.outline = '2px solid #ef4444';
                }
              }
              function cleanup() {
                window.__samariumZapperActive = false;
                if (lastEl && lastEl.style) lastEl.style.outline = prevOutline;
                document.removeEventListener('mousemove', onMove, true);
                document.removeEventListener('click', onClick, true);
                document.removeEventListener('keydown', onKey, true);
              }
              function onKey(e) { if (e.key === 'Escape') cleanup(); }
              function onClick(e) {
                e.preventDefault(); e.stopPropagation();
                const el = e.target;
                const sel = cssPath(el);
                if (el && el.style) el.style.display = 'none';
                cleanup();
                if (window.ipc) window.ipc.postMessage(JSON.stringify({ type: 'element_zapped', domain: location.hostname || '', selector: sel }));
              }
              document.addEventListener('mousemove', onMove, true);
              document.addEventListener('click', onClick, true);
              document.addEventListener('keydown', onKey, true);
            })();"#;
            let _ = managed.webview.evaluate_script(js);
        }
    }

    /// #244 Autofill Identity (Name, Email, Phone, Address)
    pub fn autofill_identity(
        &self,
        tab_id: u64,
        full_name: &str,
        email: &str,
        phone: &str,
        address: &str,
    ) {
        if let Some(managed) = self.views.get(&tab_id) {
            let payload = serde_json::json!({
                "name": full_name,
                "email": email,
                "phone": phone,
                "address": address
            });
            let p_json = serde_json::to_string(&payload).unwrap_or_else(|_| "{}".into());
            let js = format!(
                r#"(function(d){{
                  function fill(sel, val){{
                    if (!val) return;
                    const el = document.querySelector(sel);
                    if (!el) return;
                    const desc = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value');
                    if (desc && desc.set) desc.set.call(el, val); else el.value = val;
                    el.dispatchEvent(new Event('input', {{ bubbles: true }}));
                    el.dispatchEvent(new Event('change', {{ bubbles: true }}));
                  }}
                  fill('input[autocomplete="name"], input[name*="name" i]:not([name*="user" i])', d.name);
                  fill('input[type="email"], input[autocomplete="email"], input[name*="email" i]', d.email);
                  fill('input[type="tel"], input[autocomplete="tel"], input[name*="phone" i]', d.phone);
                  fill('input[autocomplete="street-address"], input[name*="address" i]', d.address);
                }})({p_json});"#
            );
            let _ = managed.webview.evaluate_script(&js);
        }
    }

    pub fn eval_js(&self, tab_id: u64, code: &str) {
        if let Some(managed) = self.views.get(&tab_id) {
            let _ = managed.webview.evaluate_script(code);
        }
    }

    pub fn set_muted(&self, tab_id: u64, muted: bool) {
        if let Some(managed) = self.views.get(&tab_id) {
            let js = format!(
                "if (window.__samariumSetMuted) window.__samariumSetMuted({});",
                if muted { "true" } else { "false" }
            );
            let _ = managed.webview.evaluate_script(&js);
        }
    }

    pub fn toggle_pip(&self, tab_id: u64) {
        if let Some(managed) = self.views.get(&tab_id) {
            let _ = managed
                .webview
                .evaluate_script("if (window.__samariumTogglePip) window.__samariumTogglePip();");
        }
    }

    pub fn pip_action(&self, tab_id: u64, action: &str) {
        if let Some(managed) = self.views.get(&tab_id) {
            let act_json = serde_json::to_string(action).unwrap_or_else(|_| "\"\"".to_string());
            let js = format!(
                "if (window.__samariumPipAction) window.__samariumPipAction({act_json});"
            );
            let _ = managed.webview.evaluate_script(&js);
        }
    }

    pub fn set_zoom(&self, tab_id: u64, zoom_percent: u32) {
        if let Some(managed) = self.views.get(&tab_id) {
            let _ = managed.webview.zoom(zoom_percent as f64 / 100.0);
            let js = format!(
                "if (document.documentElement) document.documentElement.style.zoom = '{}%';",
                zoom_percent
            );
            let _ = managed.webview.evaluate_script(&js);
        }
    }

    pub fn find_in_page(&self, tab_id: u64, query: &str, backwards: bool) {
        if let Some(managed) = self.views.get(&tab_id) {
            let q_json = serde_json::to_string(query).unwrap_or_else(|_| "\"\"".to_string());
            let js = format!(
                "if (window.__samariumFind) window.__samariumFind({q_json}, {});",
                if backwards { "true" } else { "false" }
            );
            let _ = managed.webview.evaluate_script(&js);
        }
    }

    pub fn autofill_credentials(&self, tab_id: u64, username: &str, password: &str) {
        if let Some(managed) = self.views.get(&tab_id) {
            let u_json = serde_json::to_string(username).unwrap_or_else(|_| "\"\"".to_string());
            let p_json = serde_json::to_string(password).unwrap_or_else(|_| "\"\"".to_string());
            let js = format!(
                r#"(function(u, p) {{
                  function setVal(el, v) {{
                    const desc = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value');
                    if (desc && desc.set) desc.set.call(el, v); else el.value = v;
                    el.dispatchEvent(new Event('input', {{ bubbles: true }}));
                    el.dispatchEvent(new Event('change', {{ bubbles: true }}));
                  }}
                  const pwd = document.querySelector('input[type="password"]');
                  if (pwd) setVal(pwd, p);
                  const user = document.querySelector('input[type="email"], input[name*="user" i], input[name*="email" i], input[autocomplete="username"], input[type="text"]');
                  if (user && user !== pwd) setVal(user, u);
                }})({u_json}, {p_json});"#
            );
            let _ = managed.webview.evaluate_script(&js);
        }
    }

    pub fn dispatch_rpc(
        &self,
        tab_id: u64,
        req_id: u64,
        kind: &str,
        payload: &serde_json::Value,
    ) -> bool {
        let Some(managed) = self.views.get(&tab_id) else {
            return false;
        };
        let k_json = serde_json::to_string(kind).unwrap_or_else(|_| "\"\"".to_string());
        let p_json = serde_json::to_string(payload).unwrap_or_else(|_| "{}".to_string());
        let js = format!(
            "if (window.__samariumRpc) {{ window.__samariumRpc({req_id}, {k_json}, {p_json}); }} else if (window.ipc) {{ window.ipc.postMessage(JSON.stringify({{ type: 'rpc_result', id: {req_id}, ok: false, value: 'Samarium RPC bridge not initialized on this page yet' }})); }}"
        );
        managed.webview.evaluate_script(&js).is_ok()
    }

    pub fn scroll_page(&self, tab_id: u64, delta_y: i32) {
        if let Some(managed) = self.views.get(&tab_id) {
            let js = format!("window.scrollBy({{ top: {delta_y}, behavior: 'smooth' }});");
            let _ = managed.webview.evaluate_script(&js);
        }
    }

    pub fn scroll_to_y(&self, tab_id: u64, y: f32) {
        if let Some(managed) = self.views.get(&tab_id) {
            let y_i = y.max(0.0).round() as i32;
            let js = format!("window.scrollTo(0, {y_i});");
            let _ = managed.webview.evaluate_script(&js);
        }
    }

    pub fn seek_video_to(&self, tab_id: u64, seconds: u64) {
        if let Some(managed) = self.views.get(&tab_id) {
            let js = format!(
                "var v = document.querySelector('video'); if (v) {{ v.currentTime = {seconds}; v.play().catch(function(){{}}); }}"
            );
            let _ = managed.webview.evaluate_script(&js);
        }
    }

    pub fn close_tab(&mut self, tab_id: u64) {
        if let Some(managed) = self.views.remove(&tab_id) {
            let _ = managed.webview.set_visible(false);
        }
    }
}

fn to_wry_rect(r: Rect) -> WryRect {
    WryRect {
        position: LogicalPosition::new(r.min.x.max(0.0) as f64, r.min.y.max(0.0) as f64).into(),
        size: LogicalSize::new(r.width().max(10.0) as f64, r.height().max(10.0) as f64).into(),
    }
}
