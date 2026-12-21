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
const LOW_RAM_ARGS: &str = "--process-per-site --renderer-process-limit=2 --disable-background-networking --disable-gpu-shader-disk-cache --js-flags=--max-old-space-size=256";

#[derive(Debug, Clone)]
pub enum WebViewIpcEvent {
    AdBlocked { tab_id: u64, delta: usize },
    AudioState { tab_id: u64, playing: bool },
    FindCount { count: usize },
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

  // 1. Intercept fetch()
  const origFetch = window.fetch;
  if (typeof origFetch === 'function') {{
    window.fetch = function(input, init) {{
      const url = typeof input === 'string' ? input : (input && input.url) || '';
      if (isBlockedUrl(url)) {{
        return Promise.resolve(new Response('', {{ status: 204, statusText: 'Blocked by Samarium' }}));
      }}
      return origFetch.apply(this, arguments);
    }};
  }}

  // 2. Intercept XMLHttpRequest
  const origXhrOpen = XMLHttpRequest.prototype.open;
  const origXhrSend = XMLHttpRequest.prototype.send;
  XMLHttpRequest.prototype.open = function(method, url) {{
    this.__samariumBlocked = isBlockedUrl(typeof url === 'string' ? url : String(url || ''));
    if (this.__samariumBlocked) return;
    return origXhrOpen.apply(this, arguments);
  }};
  XMLHttpRequest.prototype.send = function() {{
    if (this.__samariumBlocked) return;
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

  // 6. Surgical Cosmetic CSS Ad-Hiding (EasyList / uBlock Origin safe selectors —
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

  window.__samariumTogglePip = function() {{
    if (document.pictureInPictureElement) {{
      document.exitPictureInPicture().catch(function() {{}});
      return;
    }}
    const v = document.querySelector('video');
    if (v && typeof v.requestPictureInPicture === 'function') {{
      v.requestPictureInPicture().catch(function() {{}});
    }}
  }};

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

    format!(
        "window.__samariumAdblockEnabled = {};\nwindow.__samariumAutoRejectCookies = {};\nwindow.__samariumAllowlist = {};\nwindow.__samariumCustomRules = {};\n{}\n{}\n{}",
        if adblock_enabled { "true" } else { "false" },
        if auto_reject_cookies { "true" } else { "false" },
        allow_json,
        custom_json,
        zoom_css,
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
}

/// Manages native Windows Edge WebView2 child surfaces with aggressive RAM saving,
/// 3-layer Ad & Tracker Shield, IPC telemetry, cookie rejection, PiP, zoom, find, and autofill.
pub struct WebViewHost {
    web_context: WebContext,
    views: HashMap<u64, ManagedWebView>,
    adblock_enabled: Arc<AtomicBool>,
    auto_reject_cookies: Arc<AtomicBool>,
    allowlist: Arc<Mutex<Vec<String>>>,
    custom_rules: Arc<Mutex<Vec<String>>>,
    plugins: Arc<Mutex<Vec<browser_plugins::PluginManifest>>>,
    ipc_tx: Option<Sender<WebViewIpcEvent>>,
}

impl Default for WebViewHost {
    fn default() -> Self {
        Self::new(true, true, Vec::new(), Vec::new(), None)
    }
}

impl WebViewHost {
    pub fn new(
        adblock_enabled: bool,
        auto_reject_cookies: bool,
        allowlist: Vec<String>,
        custom_rules: Vec<String>,
        ipc_tx: Option<Sender<WebViewIpcEvent>>,
    ) -> Self {
        let data_dir = directories::ProjectDirs::from("dev", "Samarium", "SamariumBrowser")
            .map(|p| p.data_dir().join("webview2"));
        Self {
            web_context: WebContext::new(data_dir),
            views: HashMap::new(),
            adblock_enabled: Arc::new(AtomicBool::new(adblock_enabled)),
            auto_reject_cookies: Arc::new(AtomicBool::new(auto_reject_cookies)),
            allowlist: Arc::new(Mutex::new(allowlist)),
            custom_rules: Arc::new(Mutex::new(custom_rules)),
            plugins: Arc::new(Mutex::new(Vec::new())),
            ipc_tx,
        }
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

    /// Ensure a child WebView2 exists for `tab_id`, navigate if URL changed, sync bounds, and show it.
    pub fn show_for_tab(
        &mut self,
        tab_id: u64,
        url: &str,
        viewport_rect: Rect,
        zoom_percent: u32,
        frame: &eframe::Frame,
    ) -> Result<(), String> {
        let now = Instant::now();

        for (&id, managed) in &mut self.views {
            if id != tab_id && managed.visible {
                let _ = managed.webview.set_visible(false);
                managed.visible = false;
            }
        }

        let stale_ids: Vec<u64> = self
            .views
            .iter()
            .filter(|&(&id, m)| id != tab_id && m.last_active.elapsed().as_secs() >= 30)
            .map(|(&id, _)| id)
            .collect();
        for id in stale_ids {
            self.views.remove(&id);
        }

        let wry_rect = to_wry_rect(viewport_rect);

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
            }
            if !managed.visible {
                let _ = managed.webview.set_visible(true);
                managed.visible = true;
            }
            return Ok(());
        }

        if self.views.len() >= 2 {
            if let Some((&oldest_id, _)) = self
                .views
                .iter()
                .filter(|&(&id, _)| id != tab_id)
                .min_by_key(|(_, m)| m.last_active)
            {
                self.views.remove(&oldest_id);
            }
        }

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
        );
        let ipc_tx = self.ipc_tx.clone();

        let builder = WebViewBuilder::with_web_context(&mut self.web_context)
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
                true
            })
            .with_new_window_req_handler(move |popup_url| {
                if adblock_flag_popup.load(Ordering::Relaxed) {
                    let blocker = AdBlocker::new(true);
                    if blocker.should_block(&popup_url) {
                        return false;
                    }
                }
                true
            });

        #[cfg(target_os = "windows")]
        let builder = builder.with_additional_browser_args(LOW_RAM_ARGS);

        let webview = builder
            .build_as_child(frame)
            .map_err(|e| format!("WebView2 init failed: {e}"))?;

        self.views.insert(
            tab_id,
            ManagedWebView {
                webview,
                last_url: url.to_string(),
                last_bounds: Some(viewport_rect),
                last_active: now,
                visible: true,
            },
        );
        Ok(())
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

    pub fn click_selector(&self, tab_id: u64, selector: &str) {
        if let Some(managed) = self.views.get(&tab_id) {
            let s_json = serde_json::to_string(selector).unwrap_or_else(|_| "\"\"".to_string());
            let js = format!("var el=document.querySelector({s_json}); if(el){{ el.click(); }}");
            let _ = managed.webview.evaluate_script(&js);
        }
    }

    pub fn type_selector(&self, tab_id: u64, selector: &str, text: &str, submit: bool) {
        if let Some(managed) = self.views.get(&tab_id) {
            let s_json = serde_json::to_string(selector).unwrap_or_else(|_| "\"\"".to_string());
            let t_json = serde_json::to_string(text).unwrap_or_else(|_| "\"\"".to_string());
            let submit_js = if submit {
                "if(el.form) el.form.submit(); else el.dispatchEvent(new KeyboardEvent('keydown',{key:'Enter',bubbles:true}));"
            } else {
                ""
            };
            let js = format!(
                "var el=document.querySelector({s_json}); if(el){{ el.focus(); el.value={t_json}; el.dispatchEvent(new Event('input',{{bubbles:true}})); {submit_js} }}"
            );
            let _ = managed.webview.evaluate_script(&js);
        }
    }

    pub fn scroll_page(&self, tab_id: u64, delta_y: i32) {
        if let Some(managed) = self.views.get(&tab_id) {
            let js = format!("window.scrollBy({{ top: {delta_y}, behavior: 'smooth' }});");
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
