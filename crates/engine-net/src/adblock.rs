use adblock::request::Request;
use adblock::Engine as BraveAdblockEngine;
use std::collections::HashSet;
use std::sync::Arc;
use url::Url;

/// Built-in high-signal ad, popup & tracker domain blocklist (EasyList / EasyPrivacy / uBlock inspired).
pub const DEFAULT_BLOCKED_DOMAINS: &[&str] = &[
    // Google / Alphabet Ads & Analytics
    "doubleclick.net",
    "googlesyndication.com",
    "googleadservices.com",
    "google-analytics.com",
    "googletagmanager.com",
    "googletagservices.com",
    "adservice.google.com",
    "pagead2.googlesyndication.com",
    "tpc.googlesyndication.com",
    "fundingchoicesmessages.google.com",
    "imasdk.googleapis.com",
    // Meta / Social Trackers & Ads (safe: never blocks connect.facebook.net or core CDNs)
    "pixel.facebook.com",
    "an.facebook.com",
    "ads.twitter.com",
    "analytics.twitter.com",
    "static.ads-twitter.com",
    "ads-api.twitter.com",
    "analytics.tiktok.com",
    "ads.tiktok.com",
    "business-api.tiktok.com",
    "tr.snapchat.com",
    "sc-static.net",
    "px.ads.linkedin.com",
    "snap.licdn.com",
    "ct.pinterest.com",
    "alb.reddit.com",
    "events.redditmedia.com",
    // Major Programmatic Ad Exchanges & SSPs/DSPs
    "amazon-adsystem.com",
    "aax.amazon-adsystem.com",
    "adnxs.com",
    "adsrvr.org",
    "criteo.com",
    "criteo.net",
    "pubmatic.com",
    "rubiconproject.com",
    "openx.net",
    "casalemedia.com",
    "indexww.com",
    "3lift.com",
    "bidswitch.net",
    "smartadserver.com",
    "lijit.com",
    "sovrn.com",
    "sharethrough.com",
    "teads.tv",
    "gumgum.com",
    "yieldmo.com",
    "kargo.com",
    "media.net",
    "contextual.media.net",
    "magnite.com",
    "spotxchange.com",
    "springserve.com",
    "richaudience.com",
    "adform.net",
    "adcolony.com",
    "adroll.com",
    "advertising.com",
    "adtechus.com",
    "adition.com",
    "undertone.com",
    "sonobi.com",
    "connatix.com",
    "primis.tech",
    "anyclip.com",
    "rhythmone.com",
    "emxdgt.com",
    "33across.com",
    "btloader.com",
    "ezoic.net",
    "ezodn.com",
    "mediavine.com",
    "adthrive.com",
    "cafemedia.com",
    "freestar.com",
    "snigelweb.com",
    "nitropay.com",
    "buysellads.com",
    "carbonads.com",
    "carbonads.net",
    // Native Content-Recommendation Ad Networks
    "outbrain.com",
    "taboola.com",
    "revcontent.com",
    "mgid.com",
    "adskeeper.co.uk",
    "adskeeper.com",
    "zergnet.com",
    "nativo.com",
    "dianomi.com",
    // Aggressive Pop-up / Pop-under / Banner Ad Networks
    "popads.net",
    "popcash.net",
    "propellerads.com",
    "onclickads.net",
    "acscdn.com",
    "adsterra.com",
    "highperformanceformat.com",
    "topcreativeformat.com",
    "effectivegatecpm.com",
    "profitablegatecpm.com",
    "exoclick.com",
    "exosrv.com",
    "realsrv.com",
    "trafficjunky.net",
    "trafficfactory.biz",
    "juicyads.com",
    "hilltopads.net",
    "adcash.com",
    "clickadu.com",
    "admaven.com",
    "monetag.com",
    "a-ads.com",
    "coinzilla.com",
    "bitmedia.io",
    "pushwoosh.com",
    "izooto.com",
    // Analytics, Telemetry & Session Recorders
    "scorecardresearch.com",
    "quantserve.com",
    "hotjar.com",
    "static.hotjar.com",
    "mixpanel.com",
    "api.mixpanel.com",
    "segment.io",
    "cdn.segment.com",
    "amplitude.com",
    "fullstory.com",
    "mouseflow.com",
    "crazyegg.com",
    "luckyorange.com",
    "moatads.com",
    "doubleverify.com",
    "adsafeprotected.com",
    "chartbeat.com",
    "omtrdc.net",
    "demdex.net",
    "krxd.net",
    "bluekai.com",
    "mathtag.com",
    "rlcdn.com",
    "tapad.com",
    "liadm.com",
    "id5-sync.com",
    "crwdcntrl.net",
    "eyeota.net",
    "permutive.com",
    "parsely.com",
    "newrelic.com",
    "bam.nr-data.net",
    // Microsoft / Yandex / Regional Ad Networks (safe: never blocks yastatic.net core CDN)
    "bat.bing.com",
    "clarity.ms",
    "ads.microsoft.com",
    "mc.yandex.ru",
    "an.yandex.ru",
    "ad.mail.ru",
    "top-fwz1.mail.ru",
    "ads.yahoo.com",
    "analytics.yahoo.com",
    // Anti-Adblock / Ad-Recovery Scripts
    "blockthrough.com",
    "admiral.com",
    "getadmiral.com",
    "script.4dex.io",
    "ad-shield.io",
];

/// High-precision ad-only path patterns (never matches generic first-party paths).
pub const BLOCKED_PATH_PATTERNS: &[&str] = &[
    "/pagead/",
    "/pagead2.",
    "/gpt/pubads",
    "/adsbygoogle",
    "/youtubei/v1/player/ad_break",
    "/api/stats/ads",
    "/ptracking?",
    "google_vignette",
];

/// Curated EasyList / EasyPrivacy / uBlock Origin filter rules compiled into Brave's `adblock-rust` Engine.
fn build_brave_engine(custom_rules: &[String], subscription_rules: &[String]) -> Arc<BraveAdblockEngine> {
    let mut rules: Vec<String> = Vec::with_capacity(
        DEFAULT_BLOCKED_DOMAINS.len()
            + BLOCKED_PATH_PATTERNS.len()
            + custom_rules.len()
            + subscription_rules.len()
            + 16,
    );
    // Third-party ad/tracker domains in standard Adblock Plus / EasyList syntax
    for domain in DEFAULT_BLOCKED_DOMAINS {
        rules.push(format!("||{domain}^$third-party"));
    }
    // Surgical ad-only URL patterns (including YouTube ad endpoints)
    rules.push("||youtube.com/api/stats/ads".to_string());
    rules.push("||youtube.com/youtubei/v1/player/ad_break".to_string());
    rules.push("||youtube.com/pagead/".to_string());
    rules.push("||youtube.com/ptracking".to_string());
    rules.push("||doubleclick.net^".to_string());
    rules.push("||googlesyndication.com^".to_string());
    rules.push("||googleadservices.com^".to_string());
    rules.push("||taboola.com^".to_string());
    rules.push("||outbrain.com^".to_string());
    rules.push("||adnxs.com^".to_string());
    rules.push("||criteo.com^".to_string());
    rules.push("||popads.net^".to_string());
    rules.push("||adsterra.com^".to_string());
    rules.push("||propellerads.com^".to_string());
    // Allowlist exceptions so core sites/CDNs never break
    rules.push("@@||ytimg.com^".to_string());
    rules.push("@@||ggpht.com^".to_string());
    rules.push("@@||googlevideo.com^".to_string());
    rules.push("@@||cdninstagram.com^".to_string());
    rules.push("@@||fbcdn.net^".to_string());
    rules.push("@@||githubassets.com^".to_string());

    for raw in custom_rules {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with('!') {
            continue;
        }
        // Accept both raw domains ("ads.example.com") and full ABP/uBlock filter syntax ("||ads.example.com^")
        if trimmed.contains("||") || trimmed.contains('^') || trimmed.contains('$') || trimmed.starts_with("@@") {
            rules.push(trimmed.to_string());
        } else {
            rules.push(format!("||{trimmed}^"));
        }
    }

    for sub in subscription_rules {
        rules.push(sub.clone());
    }

    Arc::new(BraveAdblockEngine::new_with_list_text(rules.join("\n")))
}

#[derive(Clone)]
pub struct AdBlocker {
    pub enabled: bool,
    engine: Arc<BraveAdblockEngine>,
    blocked_domains: HashSet<String>,
    allowlist: HashSet<String>,
    custom_rules: Vec<String>,
    subscription_rules: Vec<String>,
}

impl std::fmt::Debug for AdBlocker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AdBlocker")
            .field("enabled", &self.enabled)
            .field("rules", &self.rule_count())
            .field("allowlist_len", &self.allowlist.len())
            .finish()
    }
}

impl Default for AdBlocker {
    fn default() -> Self {
        Self::new(true)
    }
}

impl AdBlocker {
    pub fn new(enabled: bool) -> Self {
        let blocked_domains = DEFAULT_BLOCKED_DOMAINS
            .iter()
            .map(|d| d.to_string())
            .collect();
        let engine = build_brave_engine(&[], &[]);
        Self {
            enabled,
            engine,
            blocked_domains,
            allowlist: HashSet::new(),
            custom_rules: Vec::new(),
            subscription_rules: Vec::new(),
        }
    }

    pub fn set_allowlist(&mut self, domains: &[String]) {
        self.allowlist = domains
            .iter()
            .map(|d| d.trim().to_ascii_lowercase())
            .filter(|d| !d.is_empty())
            .collect();
    }

    pub fn is_allowlisted(&self, host: &str) -> bool {
        let mut slice = host.trim().to_ascii_lowercase();
        loop {
            if self.allowlist.contains(&slice) {
                return true;
            }
            match slice.find('.') {
                Some(idx) => slice = slice[idx + 1..].to_string(),
                None => return false,
            }
        }
    }

    pub fn set_custom_rules(&mut self, rules: &[String]) {
        self.blocked_domains = DEFAULT_BLOCKED_DOMAINS
            .iter()
            .map(|d| d.to_string())
            .collect();
        self.custom_rules.clear();
        for r in rules {
            let clean = r.trim().to_ascii_lowercase();
            if !clean.is_empty() {
                if !clean.contains('/') && !clean.contains('$') && !clean.starts_with("@@") {
                    self.blocked_domains.insert(clean.clone());
                }
                self.custom_rules.push(clean);
            }
        }
        self.engine = build_brave_engine(&self.custom_rules, &self.subscription_rules);
    }

    pub fn add_custom_domain(&mut self, domain: &str) {
        let clean = domain.trim().to_ascii_lowercase();
        if !clean.is_empty() {
            self.blocked_domains.insert(clean.clone());
            self.custom_rules.push(clean);
            self.engine = build_brave_engine(&self.custom_rules, &self.subscription_rules);
        }
    }

    /// Load downloaded EasyList / EasyPrivacy / uBlock filter list texts into Brave's `adblock-rust` Engine.
    /// Caps total network filter lines at 60,000 to keep startup fast and memory low.
    pub fn set_subscription_lists(&mut self, raw_lists: &[String]) -> usize {
        const MAX_SUB_RULES: usize = 60_000;
        self.subscription_rules.clear();
        for text in raw_lists {
            for line in text.lines() {
                if self.subscription_rules.len() >= MAX_SUB_RULES {
                    break;
                }
                let trimmed = line.trim();
                if trimmed.is_empty()
                    || trimmed.starts_with('!')
                    || trimmed.starts_with('[')
                    || trimmed.contains("##")
                    || trimmed.contains("#@#")
                {
                    continue;
                }
                self.subscription_rules.push(trimmed.to_string());
            }
        }
        self.engine = build_brave_engine(&self.custom_rules, &self.subscription_rules);
        self.subscription_rules.len()
    }

    pub fn subscription_rule_count(&self) -> usize {
        self.subscription_rules.len()
    }

    pub fn rule_count(&self) -> usize {
        self.blocked_domains.len()
            + BLOCKED_PATH_PATTERNS.len()
            + self.custom_rules.len()
            + self.subscription_rules.len()
    }

    /// Context-aware network request check powered by Brave's `adblock-rust` Engine.
    pub fn should_block_request(&self, raw_url: &str, source_url: &str, request_type: &str) -> bool {
        if !self.enabled {
            return false;
        }
        if let Ok(src) = Url::parse(source_url) {
            if let Some(host) = src.host_str() {
                if self.is_allowlisted(host) {
                    return false;
                }
            }
        }
        if let Ok(req) = Request::new(raw_url, source_url, request_type, "GET") {
            let res = self.engine.check_network_request(&req);
            return res.filter.is_some() && res.exception.is_none();
        }
        false
    }

    /// Returns true if the URL matches a known ad or tracker domain/pattern via Brave's `adblock-rust` Engine.
    pub fn should_block(&self, raw_url: &str) -> bool {
        if !self.enabled {
            return false;
        }
        if self.should_block_request(raw_url, "https://samarium.invalid/", "script") {
            return true;
        }
        let Ok(parsed) = Url::parse(raw_url) else {
            return false;
        };
        let path_and_query = format!(
            "{}{}",
            parsed.path().to_ascii_lowercase(),
            parsed
                .query()
                .map(|q| format!("?{}", q.to_ascii_lowercase()))
                .unwrap_or_default()
        );
        for pat in BLOCKED_PATH_PATTERNS {
            if path_and_query.contains(pat) {
                return true;
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_known_trackers_and_allows_normal_sites() {
        let blocker = AdBlocker::new(true);
        assert!(blocker.should_block("https://stats.g.doubleclick.net/collect"));
        assert!(blocker.should_block("https://www.google-analytics.com/analytics.js"));
        assert!(blocker.should_block("https://cdn.taboola.com/libtrc/loader.js"));
        assert!(blocker.should_block("https://www.youtube.com/api/stats/ads?v=123"));
        assert!(blocker.should_block("https://www.youtube.com/youtubei/v1/player/ad_break"));
        // Core websites & CDNs must NEVER be broken
        assert!(!blocker.should_block("https://example.com/index.html"));
        assert!(!blocker.should_block("https://en.wikipedia.org/wiki/Rust"));
        assert!(!blocker.should_block("https://www.youtube.com/watch?v=dQw4w9WgXcQ"));
        assert!(!blocker.should_block("https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg"));
        assert!(!blocker.should_block("https://www.instagram.com/"));
        assert!(!blocker.should_block("https://github.com/FaridBairamli/samarium-browser"));

        // EasyList subscription import
        let mut sub_blocker = AdBlocker::new(true);
        let loaded = sub_blocker.set_subscription_lists(&[
            "! Title: Test List\n[Adblock Plus 2.0]\n||promo-tracker.example^\n##.ad-box\n".to_string(),
        ]);
        assert_eq!(loaded, 1);
        assert!(sub_blocker.should_block("https://promo-tracker.example/beacon.js"));
    }
}
