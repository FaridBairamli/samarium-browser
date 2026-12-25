use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiskCacheEntry {
    pub url: String,
    pub final_url: String,
    pub status: u16,
    pub content_type: String,
    pub body: String,
    pub saved_at_secs: u64,
}

/// #44 Persistent Disk HTTP Cache surviving across browser restarts.
#[derive(Debug, Clone)]
pub struct DiskHttpCache {
    dir: PathBuf,
    ttl_secs: u64,
    max_entry_bytes: usize,
}

impl DiskHttpCache {
    pub fn new(dir: PathBuf, ttl_secs: u64) -> Self {
        let _ = std::fs::create_dir_all(&dir);
        Self {
            dir,
            ttl_secs,
            max_entry_bytes: 512 * 1024,
        }
    }

    pub fn default_dir() -> PathBuf {
        directories::ProjectDirs::from("dev", "Samarium", "SamariumBrowser")
            .map(|p| p.data_dir().join("http_cache"))
            .unwrap_or_else(|| std::env::temp_dir().join("samarium_http_cache"))
    }

    fn key_path(&self, url: &str) -> PathBuf {
        // Stable FNV-1a 64-bit hex filename
        let mut h: u64 = 0xcbf29ce484222325;
        for b in url.as_bytes() {
            h ^= *b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
        self.dir.join(format!("{h:016x}.json"))
    }

    pub fn get(&self, url: &str) -> Option<DiskCacheEntry> {
        let path = self.key_path(url);
        let raw = std::fs::read_to_string(&path).ok()?;
        let entry: DiskCacheEntry = serde_json::from_str(&raw).ok()?;
        let now = now_secs();
        if entry.url != url || now.saturating_sub(entry.saved_at_secs) > self.ttl_secs {
            let _ = std::fs::remove_file(&path);
            return None;
        }
        Some(entry)
    }

    pub fn put(&self, entry: &DiskCacheEntry) {
        if entry.body.len() > self.max_entry_bytes {
            return;
        }
        let _ = std::fs::create_dir_all(&self.dir);
        if let Ok(json) = serde_json::to_string(entry) {
            let _ = std::fs::write(self.key_path(&entry.url), json);
        }
    }

    pub fn clear(&self) -> usize {
        let mut removed = 0usize;
        if let Ok(entries) = std::fs::read_dir(&self.dir) {
            for e in entries.flatten() {
                if std::fs::remove_file(e.path()).is_ok() {
                    removed += 1;
                }
            }
        }
        removed
    }

    pub fn entry_count(&self) -> usize {
        std::fs::read_dir(&self.dir)
            .map(|rd| rd.flatten().count())
            .unwrap_or(0)
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }
}

pub fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn persists_and_reads_disk_http_cache_entries() {
        let tmp = std::env::temp_dir().join(format!("samarium_disk_cache_{}", std::process::id()));
        let cache = DiskHttpCache::new(tmp.clone(), 300);
        let entry = DiskCacheEntry {
            url: "https://example.com/".into(),
            final_url: "https://example.com/".into(),
            status: 200,
            content_type: "text/html".into(),
            body: "<h1>Cached</h1>".into(),
            saved_at_secs: now_secs(),
        };
        cache.put(&entry);
        let hit = cache.get("https://example.com/").expect("cache hit expected");
        assert_eq!(hit.body, "<h1>Cached</h1>");
        assert!(cache.entry_count() >= 1);
        cache.clear();
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
