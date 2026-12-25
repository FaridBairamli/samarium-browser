use browser_storage::WorkspaceRouteRule;
use std::collections::{HashMap, HashSet};

/// Minimal tab metadata projection used by pure tab-management algorithms so they
/// can be thoroughly unit-tested without constructing full `eframe`/`egui` state.
#[derive(Debug, Clone)]
pub struct TabMeta {
    pub id: u64,
    pub url: String,
    pub pinned: bool,
    pub workspace_id: String,
}

/// Normalize a URL for duplicate-tab detection (lowercases scheme/host, trims trailing slash,
/// ignores empty fragment `#`).
pub fn normalize_url_for_dedup(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Ok(mut u) = url::Url::parse(trimmed) {
        u.set_fragment(None);
        let mut s = u.to_string();
        if s.ends_with('/') && u.path() == "/" && u.query().is_none() {
            s.pop();
        }
        s
    } else {
        trimmed.trim_end_matches('/').to_ascii_lowercase()
    }
}

/// Returns tab IDs to close for "Close Other Tabs" (all unpinned tabs in the same workspace except `keep_id`).
pub fn ids_other_tabs(tabs: &[TabMeta], workspace_id: &str, keep_id: u64) -> Vec<u64> {
    tabs.iter()
        .filter(|t| t.workspace_id == workspace_id && !t.pinned && t.id != keep_id)
        .map(|t| t.id)
        .collect()
}

/// Returns tab IDs to close for "Close Tabs Above" based on visual display order.
pub fn ids_tabs_above(ordered_ids: &[u64], tabs: &[TabMeta], target_id: u64) -> Vec<u64> {
    let Some(pos) = ordered_ids.iter().position(|&id| id == target_id) else {
        return Vec::new();
    };
    ordered_ids[..pos]
        .iter()
        .copied()
        .filter(|id| {
            tabs.iter()
                .find(|t| t.id == *id)
                .map(|t| !t.pinned)
                .unwrap_or(false)
        })
        .collect()
}

/// Returns tab IDs to close for "Close Tabs Below" based on visual display order.
pub fn ids_tabs_below(ordered_ids: &[u64], tabs: &[TabMeta], target_id: u64) -> Vec<u64> {
    let Some(pos) = ordered_ids.iter().position(|&id| id == target_id) else {
        return Vec::new();
    };
    ordered_ids[(pos + 1)..]
        .iter()
        .copied()
        .filter(|id| {
            tabs.iter()
                .find(|t| t.id == *id)
                .map(|t| !t.pinned)
                .unwrap_or(false)
        })
        .collect()
}

/// Returns duplicate unpinned tab IDs in `workspace_id`, preferring to keep `active_id`,
/// pinned tabs, and the earliest occurrence of each normalized URL.
pub fn ids_duplicate_tabs(tabs: &[TabMeta], workspace_id: &str, active_id: u64) -> Vec<u64> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut to_close = Vec::new();

    // First pass: register pinned tabs and the active tab so they are always kept.
    for t in tabs.iter().filter(|t| t.workspace_id == workspace_id) {
        if t.pinned || t.id == active_id {
            seen.insert(normalize_url_for_dedup(&t.url));
        }
    }

    // Second pass: keep the first non-pinned/non-active tab of any unseen URL, close the rest.
    for t in tabs.iter().filter(|t| t.workspace_id == workspace_id) {
        if t.pinned || t.id == active_id {
            continue;
        }
        let key = normalize_url_for_dedup(&t.url);
        if !seen.insert(key) {
            to_close.push(t.id);
        }
    }
    to_close
}

/// Updates an MRU list by moving `tab_id` to the front and pruning any IDs not in `live_ids`.
pub fn touch_mru(mru: &mut Vec<u64>, tab_id: u64, live_ids: &HashSet<u64>) {
    mru.retain(|id| *id != tab_id && live_ids.contains(id));
    mru.insert(0, tab_id);
}

/// Returns the contiguous range of tab IDs in `ordered_ids` between `anchor_id` and `target_id` (inclusive).
pub fn shift_select_range(ordered_ids: &[u64], anchor_id: u64, target_id: u64) -> Vec<u64> {
    let Some(a) = ordered_ids.iter().position(|&id| id == anchor_id) else {
        return vec![target_id];
    };
    let Some(b) = ordered_ids.iter().position(|&id| id == target_id) else {
        return vec![target_id];
    };
    let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
    ordered_ids[lo..=hi].to_vec()
}

/// Extracts a normalized lowercase hostname (without `www.`) from an HTTP(S) URL.
pub fn extract_host_clean(raw: &str) -> Option<String> {
    let parsed = url::Url::parse(raw.trim()).ok()?;
    let host = parsed.host_str()?.to_ascii_lowercase();
    Some(host.strip_prefix("www.").unwrap_or(&host).to_string())
}

/// Checks whether `raw_url` matches any domain entry in `rules` (exact host or subdomain match).
pub fn matches_domain_rule(raw_url: &str, rules: &[String]) -> bool {
    let Some(host) = extract_host_clean(raw_url) else {
        return false;
    };
    rules.iter().any(|rule| {
        let clean = rule
            .trim()
            .to_ascii_lowercase()
            .trim_start_matches("https://")
            .trim_start_matches("http://")
            .trim_start_matches("www.")
            .trim_end_matches('/')
            .to_string();
        !clean.is_empty() && (host == clean || host.ends_with(&format!(".{clean}")))
    })
}

/// Resolves a workspace auto-routing rule for `raw_url`, returning the target `workspace_id`
/// if the rule matches and references an existing workspace.
pub fn resolve_workspace_route(
    raw_url: &str,
    rules: &[WorkspaceRouteRule],
    valid_workspace_ids: &[String],
) -> Option<String> {
    let host = extract_host_clean(raw_url)?;
    for rule in rules {
        let clean = rule
            .domain
            .trim()
            .to_ascii_lowercase()
            .trim_start_matches("https://")
            .trim_start_matches("http://")
            .trim_start_matches("www.")
            .trim_end_matches('/')
            .to_string();
        if !clean.is_empty()
            && (host == clean || host.ends_with(&format!(".{clean}")))
            && valid_workspace_ids.iter().any(|w| w == &rule.workspace_id)
        {
            return Some(rule.workspace_id.clone());
        }
    }
    None
}

/// Returns a short display label for an automatic Tab Island from a URL (e.g. `github.com` -> `GitHub`).
pub fn domain_group_label(raw_url: &str) -> Option<String> {
    let host = extract_host_clean(raw_url)?;
    if host.is_empty() || host == "localhost" {
        return None;
    }
    let parts: Vec<&str> = host.split('.').collect();
    let core = if parts.len() >= 2 {
        parts[parts.len() - 2]
    } else {
        parts[0]
    };
    if core.is_empty() {
        return None;
    }
    let mut chars = core.chars();
    let first = chars.next()?.to_ascii_uppercase();
    let rest: String = chars.collect();
    Some(format!("{first}{rest}"))
}

/// Computes automatic Tab Island assignments for unpinned tabs in `workspace_id` when
/// 2 or more tabs share the same domain group label.
pub fn auto_group_tabs_by_domain(tabs: &[TabMeta], workspace_id: &str) -> Vec<(u64, String)> {
    let mut buckets: HashMap<String, Vec<u64>> = HashMap::new();
    for t in tabs {
        if t.workspace_id != workspace_id || t.pinned || t.url.starts_with("samarium://") {
            continue;
        }
        if let Some(lbl) = domain_group_label(&t.url) {
            buckets.entry(lbl).or_default().push(t.id);
        }
    }
    let mut assignments = Vec::new();
    for (lbl, ids) in buckets {
        if ids.len() >= 2 {
            for id in ids {
                assignments.push((id, lbl.clone()));
            }
        }
    }
    assignments
}

/// Deterministic vibrant accent RGB color for a Tab Island / Stack name.
pub fn group_accent_rgb(group_name: &str) -> [u8; 3] {
    const PALETTE: [[u8; 3]; 8] = [
        [99, 102, 241],  // indigo
        [16, 185, 129],  // emerald
        [14, 165, 233],  // sky
        [249, 115, 22],  // orange
        [236, 72, 153],  // pink
        [168, 85, 247],  // violet
        [234, 179, 8],   // amber
        [20, 184, 166],  // teal
    ];
    let mut h: u32 = 2166136261;
    for b in group_name.to_ascii_lowercase().bytes() {
        h ^= b as u32;
        h = h.wrapping_mul(16777619);
    }
    PALETTE[(h as usize) % PALETTE.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_tabs() -> Vec<TabMeta> {
        vec![
            TabMeta {
                id: 1,
                url: "https://github.com/".into(),
                pinned: true,
                workspace_id: "personal".into(),
            },
            TabMeta {
                id: 2,
                url: "https://rust-lang.org".into(),
                pinned: false,
                workspace_id: "personal".into(),
            },
            TabMeta {
                id: 3,
                url: "https://github.com#top".into(),
                pinned: false,
                workspace_id: "personal".into(),
            },
            TabMeta {
                id: 4,
                url: "https://rust-lang.org/".into(),
                pinned: false,
                workspace_id: "personal".into(),
            },
            TabMeta {
                id: 5,
                url: "https://docs.rs".into(),
                pinned: false,
                workspace_id: "work".into(),
            },
        ]
    }

    #[test]
    fn bulk_cleanup_respects_pins_and_workspace() {
        let tabs = sample_tabs();
        let ordered = vec![1, 2, 3, 4];

        assert_eq!(ids_other_tabs(&tabs, "personal", 2), vec![3, 4]);
        assert_eq!(ids_tabs_above(&ordered, &tabs, 3), vec![2]);
        assert_eq!(ids_tabs_below(&ordered, &tabs, 2), vec![3, 4]);
        // Tab 1 is pinned (github.com), Tab 2 is active (rust-lang.org) -> 3 and 4 are duplicates.
        assert_eq!(ids_duplicate_tabs(&tabs, "personal", 2), vec![3, 4]);
    }

    #[test]
    fn mru_and_shift_selection_work() {
        let mut mru = vec![1, 2, 3];
        let live: HashSet<u64> = [1, 3, 4].into_iter().collect();
        touch_mru(&mut mru, 4, &live);
        assert_eq!(mru, vec![4, 1, 3]);

        let ordered = vec![10, 20, 30, 40, 50];
        assert_eq!(shift_select_range(&ordered, 40, 20), vec![20, 30, 40]);
    }

    #[test]
    fn domain_rules_routing_and_tab_islands_work() {
        let pin_rules = vec!["mail.google.com".to_string(), "github.com".to_string()];
        assert!(matches_domain_rule("https://www.github.com/rust-lang/rust", &pin_rules));
        assert!(matches_domain_rule("https://docs.github.com/en", &pin_rules));
        assert!(!matches_domain_rule("https://example.com", &pin_rules));

        let route_rules = vec![WorkspaceRouteRule {
            domain: "linear.app".into(),
            workspace_id: "work".into(),
        }];
        let ws = vec!["personal".into(), "work".into()];
        assert_eq!(
            resolve_workspace_route("https://linear.app/team/issue", &route_rules, &ws).as_deref(),
            Some("work")
        );

        let tabs = vec![
            TabMeta {
                id: 1,
                url: "https://github.com/a/b".into(),
                pinned: false,
                workspace_id: "personal".into(),
            },
            TabMeta {
                id: 2,
                url: "https://docs.github.com/en".into(),
                pinned: false,
                workspace_id: "personal".into(),
            },
            TabMeta {
                id: 3,
                url: "https://example.com".into(),
                pinned: false,
                workspace_id: "personal".into(),
            },
        ];
        let islands = auto_group_tabs_by_domain(&tabs, "personal");
        assert_eq!(islands.len(), 2);
        assert!(islands.iter().all(|(_, g)| g == "Github"));
    }
}
