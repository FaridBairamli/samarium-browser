use crate::{Storage, StorageError};
use rusqlite::Connection;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct DetectedBrowser {
    pub name: String,
    pub bookmarks_path: Option<PathBuf>,
    pub history_path: Option<PathBuf>,
}

/// Auto-discovers Chrome, Brave, and Edge profile files on Windows (`%LOCALAPPDATA%`).
pub fn detect_installed_browsers() -> Vec<DetectedBrowser> {
    let mut found = Vec::new();
    let Some(local_app) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) else {
        return found;
    };
    let candidates = [
        ("Google Chrome", local_app.join("Google\\Chrome\\User Data\\Default")),
        (
            "Brave Browser",
            local_app.join("BraveSoftware\\Brave-Browser\\User Data\\Default"),
        ),
        (
            "Microsoft Edge",
            local_app.join("Microsoft\\Edge\\User Data\\Default"),
        ),
    ];
    for (name, dir) in candidates {
        let bm = dir.join("Bookmarks");
        let hist = dir.join("History");
        let bm_opt = bm.exists().then_some(bm);
        let hist_opt = hist.exists().then_some(hist);
        if bm_opt.is_some() || hist_opt.is_some() {
            found.push(DetectedBrowser {
                name: name.to_string(),
                bookmarks_path: bm_opt,
                history_path: hist_opt,
            });
        }
    }
    found
}

/// Imports Chromium-family (`Chrome`, `Brave`, `Edge`) `Bookmarks` JSON into Samarium's SQLite DB.
pub fn import_chromium_bookmarks_json(
    store: &Storage,
    json_str: &str,
) -> Result<usize, StorageError> {
    let val: serde_json::Value = serde_json::from_str(json_str)?;
    let Some(roots) = val.get("roots").and_then(|r| r.as_object()) else {
        return Ok(0);
    };
    let mut count = 0usize;
    for (root_key, node) in roots {
        let folder = match root_key.as_str() {
            "bookmark_bar" => "Imported Bar",
            "other" => "Imported Other",
            "synced" => "Imported Synced",
            other => other,
        };
        walk_chromium_bookmark_node(store, node, folder, &mut count)?;
    }
    Ok(count)
}

fn walk_chromium_bookmark_node(
    store: &Storage,
    node: &serde_json::Value,
    folder: &str,
    count: &mut usize,
) -> Result<(), StorageError> {
    let kind = node.get("type").and_then(|v| v.as_str()).unwrap_or("");
    if kind == "url" {
        if let Some(url) = node.get("url").and_then(|v| v.as_str()) {
            if url.starts_with("http://") || url.starts_with("https://") {
                let title = node
                    .get("name")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or(url);
                store.add_bookmark(url, title, folder)?;
                *count += 1;
            }
        }
    } else if let Some(children) = node.get("children").and_then(|c| c.as_array()) {
        let next_folder = node
            .get("name")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(folder);
        for child in children {
            walk_chromium_bookmark_node(store, child, next_folder, count)?;
        }
    }
    Ok(())
}

/// Imports standard Netscape HTML bookmark exports (`<A HREF="...">Title</A>`).
pub fn import_netscape_bookmarks_html(
    store: &Storage,
    html_str: &str,
) -> Result<usize, StorageError> {
    let mut count = 0usize;
    let lower = html_str.to_ascii_lowercase();
    let mut pos = 0usize;
    while let Some(a_rel) = lower[pos..].find("<a ") {
        let a_start = pos + a_rel;
        let Some(tag_end_rel) = lower[a_start..].find('>') else {
            break;
        };
        let tag_end = a_start + tag_end_rel;
        let tag_slice = &html_str[a_start..tag_end];
        let tag_lower = &lower[a_start..tag_end];
        if let Some(href_pos) = tag_lower.find("href=") {
            let after = &tag_slice[(href_pos + 5)..];
            let url = if let Some(rest) = after.strip_prefix('"') {
                rest.split('"').next().unwrap_or("")
            } else if let Some(rest) = after.strip_prefix('\'') {
                rest.split('\'').next().unwrap_or("")
            } else {
                after.split_whitespace().next().unwrap_or("")
            };
            if url.starts_with("http://") || url.starts_with("https://") {
                let close_pos = lower[tag_end + 1..]
                    .find("</a>")
                    .map(|r| tag_end + 1 + r)
                    .unwrap_or(html_str.len());
                let title = html_str[tag_end + 1..close_pos].trim();
                let final_title = if title.is_empty() { url } else { title };
                store.add_bookmark(url, final_title, "Imported HTML")?;
                count += 1;
            }
        }
        pos = tag_end + 1;
    }
    Ok(count)
}

/// Imports browsing history from a Chromium-family `History` SQLite database.
/// Copies the source DB to a temp path first so locked Chrome/Edge/Brave instances never fail.
pub fn import_chromium_history_db(
    store: &Storage,
    history_db_path: &Path,
    limit: usize,
) -> Result<usize, StorageError> {
    let tmp_path = std::env::temp_dir().join(format!(
        "samarium_import_hist_{}.sqlite",
        std::process::id()
    ));
    std::fs::copy(history_db_path, &tmp_path)?;
    let res = (|| -> Result<usize, StorageError> {
        let conn = Connection::open(&tmp_path)?;
        let mut stmt = conn.prepare(
            "SELECT url, title FROM urls WHERE url LIKE 'http%' ORDER BY last_visit_time DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map([limit as i64], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1).unwrap_or_default()))
        })?;
        let mut count = 0usize;
        for row in rows.flatten() {
            let title = if row.1.trim().is_empty() {
                row.0.as_str()
            } else {
                row.1.as_str()
            };
            store.record_visit(&row.0, title)?;
            count += 1;
        }
        Ok(count)
    })();
    let _ = std::fs::remove_file(&tmp_path);
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imports_chromium_json_html_and_history() {
        let store = Storage::open_in_memory().unwrap();
        let json = r#"{
            "roots": {
                "bookmark_bar": {
                    "type": "folder",
                    "name": "Bookmarks bar",
                    "children": [
                        { "type": "url", "name": "Rust", "url": "https://www.rust-lang.org/" },
                        { "type": "folder", "name": "Dev", "children": [
                            { "type": "url", "name": "GitHub", "url": "https://github.com/" }
                        ]}
                    ]
                }
            }
        }"#;
        assert_eq!(import_chromium_bookmarks_json(&store, json).unwrap(), 2);

        let html = r#"<!DOCTYPE NETSCAPE-Bookmark-file-1><DL><DT><A HREF="https://docs.rs/">Docs.rs</A></DL>"#;
        assert_eq!(import_netscape_bookmarks_html(&store, html).unwrap(), 1);
        assert_eq!(store.list_bookmarks().unwrap().len(), 3);

        // Synthetic Chromium History SQLite DB
        let src_db = std::env::temp_dir().join("samarium_test_chromium_hist.sqlite");
        {
            let c = Connection::open(&src_db).unwrap();
            c.execute_batch(
                "CREATE TABLE urls (id INTEGER PRIMARY KEY, url TEXT, title TEXT, last_visit_time INTEGER);
                 INSERT INTO urls (url, title, last_visit_time) VALUES ('https://crates.io', 'crates.io', 13300000000000000);",
            )
            .unwrap();
        }
        assert_eq!(import_chromium_history_db(&store, &src_db, 50).unwrap(), 1);
        assert_eq!(store.recent_history(10).unwrap().len(), 1);
        let _ = std::fs::remove_file(src_db);
    }
}
