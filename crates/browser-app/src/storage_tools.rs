use crate::theme::Palette;
use egui::{Color32, CornerRadius, Pos2, Rect, Sense, Stroke, Vec2};
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Instant;

/// #181 History Timeline Grouping Modes
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryGroupMode {
    Timeline,
    Domain,
    Hour,
    Session,
}

/// #186 Auto-Categorize Downloads into Subfolders by file extension
pub fn categorize_download_subfolder(filename: &str) -> &'static str {
    let ext = Path::new(filename)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "bmp" | "ico" | "avif" => "Images",
        "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "txt" | "md" | "csv" | "epub" => {
            "Documents"
        }
        "zip" | "rar" | "7z" | "tar" | "gz" | "bz2" | "xz" => "Archives",
        "exe" | "msi" | "msix" | "appx" | "dmg" | "deb" | "rpm" => "Installers",
        "mp3" | "wav" | "flac" | "ogg" | "m4a" | "aac" | "opus" => "Audio",
        "mp4" | "mkv" | "webm" | "mov" | "avi" => "Video",
        "rs" | "py" | "js" | "ts" | "json" | "toml" | "yaml" | "yml" | "html" | "css" | "c" | "cpp" => {
            "Code"
        }
        _ => "Other",
    }
}

pub fn target_download_path(base_dir: &str, filename: &str, auto_categorize: bool) -> PathBuf {
    let base = PathBuf::from(base_dir);
    if auto_categorize {
        let sub = categorize_download_subfolder(filename);
        let dir = base.join(sub);
        let _ = std::fs::create_dir_all(&dir);
        dir.join(filename)
    } else {
        let _ = std::fs::create_dir_all(&base);
        base.join(filename)
    }
}

/// #189 Pure-Rust SHA-256 File Checksum Verifier
pub fn compute_file_sha256(path: &Path) -> Result<String, String> {
    let mut file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(64);
    for b in digest {
        hex.push_str(&format!("{b:02x}"));
    }
    Ok(hex)
}

/// #193 Windows Mark-of-the-Web (MOTW) Preservation via NTFS Zone.Identifier ADS
pub fn write_motw_zone_identifier(path: &Path, source_url: &str) {
    #[cfg(target_os = "windows")]
    {
        if source_url.starts_with("http://") || source_url.starts_with("https://") {
            let ads = format!("{}:Zone.Identifier", path.to_string_lossy());
            let body = format!("[ZoneTransfer]\r\nZoneId=3\r\nHostUrl={source_url}\r\n");
            let _ = std::fs::write(ads, body);
        }
    }
    #[cfg(not(target_os = "windows"))]
    let _ = (path, source_url);
}

/// #199 Download Notification Sound (native Win32 MessageBeep)
pub fn play_download_complete_sound() {
    #[cfg(target_os = "windows")]
    {
        extern "system" {
            fn MessageBeep(u_type: u32) -> i32;
        }
        unsafe {
            MessageBeep(0x0000_0040); // MB_ICONASTERISK
        }
    }
}

/// #200 Reveal downloaded file in system file manager (Explorer / Finder / xdg-open)
pub fn reveal_in_explorer(path: &str) {
    #[cfg(target_os = "windows")]
    {
        let _ = std::process::Command::new("explorer")
            .arg(format!("/select,{path}"))
            .spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open")
            .args(["-R", path])
            .spawn();
    }
    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    {
        let dir = std::path::Path::new(path)
            .parent()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_else(|| path.to_string());
        let _ = std::process::Command::new("xdg-open").arg(dir).spawn();
    }
}

/// #188 Live Download Progress + Speed Sparkline & ETA
#[derive(Debug, Clone)]
pub struct ActiveDownloadState {
    pub id: u64,
    pub filename: String,
    pub received: u64,
    pub total: u64,
    pub last_sample_at: Instant,
    pub last_sample_bytes: u64,
    pub speed_samples_kbps: Vec<f32>,
    pub completed: bool,
}

impl ActiveDownloadState {
    pub fn new(id: u64, _url: String, filename: String, _save_path: String) -> Self {
        let now = Instant::now();
        Self {
            id,
            filename,
            received: 0,
            total: 0,
            last_sample_at: now,
            last_sample_bytes: 0,
            speed_samples_kbps: Vec::new(),
            completed: false,
        }
    }

    pub fn update_progress(&mut self, received: u64, total: u64) {
        let dt = self.last_sample_at.elapsed().as_secs_f32().max(0.05);
        let delta = received.saturating_sub(self.last_sample_bytes);
        let kbps = (delta as f32 / 1024.0) / dt;
        self.speed_samples_kbps.push(kbps);
        if self.speed_samples_kbps.len() > 36 {
            self.speed_samples_kbps.remove(0);
        }
        self.received = received;
        self.total = total;
        self.last_sample_at = Instant::now();
        self.last_sample_bytes = received;
    }

    pub fn current_kbps(&self) -> f32 {
        self.speed_samples_kbps.last().copied().unwrap_or(0.0)
    }

    pub fn eta_label(&self) -> String {
        if self.completed {
            return "Done".to_string();
        }
        let speed_bps = (self.current_kbps() * 1024.0).max(1.0);
        if self.total > self.received {
            let secs = ((self.total - self.received) as f32 / speed_bps).round() as u64;
            if secs < 60 {
                format!("{secs}s left")
            } else {
                format!("{}m {}s left", secs / 60, secs % 60)
            }
        } else {
            "Calculating…".to_string()
        }
    }
}

pub fn paint_sparkline(ui: &mut egui::Ui, samples: &[f32], size: Vec2, color: Color32, p: Palette) {
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(4), p.sidebar_bg);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(4),
        Stroke::new(1.0_f32, p.border),
        egui::StrokeKind::Inside,
    );
    if samples.len() < 2 {
        return;
    }
    let max_val = samples
        .iter()
        .copied()
        .fold(1.0_f32, f32::max)
        * 1.25;
    let inner = rect.shrink2(Vec2::new(4.0, 3.0));
    let step_x = inner.width() / ((samples.len() - 1) as f32).max(1.0);
    let pts: Vec<Pos2> = samples
        .iter()
        .enumerate()
        .map(|(i, &v)| {
            let x = inner.min.x + i as f32 * step_x;
            let norm = (v / max_val).clamp(0.0, 1.0);
            let y = inner.max.y - norm * inner.height();
            Pos2::new(x, y)
        })
        .collect();
    for seg in pts.windows(2) {
        ui.painter().line_segment([seg[0], seg[1]], Stroke::new(1.5_f32, color));
    }
}

/// #182 Paints a 12-week (84-day) GitHub-style History Activity Calendar Heatmap
pub fn paint_history_heatmap(ui: &mut egui::Ui, daily_counts: &[(i64, usize)], p: Palette) {
    let cols = 12usize;
    let rows = 7usize;
    let cell = 11.0_f32;
    let gap = 3.0_f32;
    let total_w = cols as f32 * (cell + gap);
    let total_h = rows as f32 * (cell + gap);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(total_w, total_h), Sense::hover());
    let max_c = daily_counts
        .iter()
        .map(|(_, c)| *c)
        .max()
        .unwrap_or(1)
        .max(1);
    for (idx, &(_, count)) in daily_counts.iter().take(cols * rows).enumerate() {
        let col = idx / rows;
        let row = idx % rows;
        let x = rect.min.x + col as f32 * (cell + gap);
        let y = rect.min.y + row as f32 * (cell + gap);
        let c_rect = Rect::from_min_size(Pos2::new(x, y), Vec2::splat(cell));
        let fill = if count == 0 {
            p.surface
        } else {
            let ratio = (count as f32 / max_c as f32).clamp(0.15, 1.0);
            let alpha = (65.0 + ratio * 190.0).round() as u8;
            Color32::from_rgba_unmultiplied(p.success.r(), p.success.g(), p.success.b(), alpha)
        };
        ui.painter().rect_filled(c_rect, CornerRadius::same(2), fill);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn categorizes_downloads_and_computes_sha256() {
        assert_eq!(categorize_download_subfolder("photo.webp"), "Images");
        assert_eq!(categorize_download_subfolder("report.pdf"), "Documents");
        assert_eq!(categorize_download_subfolder("setup.exe"), "Installers");
        assert_eq!(categorize_download_subfolder("archive.tar.gz"), "Archives");

        let tmp = std::env::temp_dir().join("samarium_sha256_test.txt");
        std::fs::write(&tmp, b"samarium").unwrap();
        let hash = compute_file_sha256(&tmp).unwrap();
        assert_eq!(hash.len(), 64);
        assert!(hash.chars().all(|c| c.is_ascii_hexdigit()));
        let _ = std::fs::remove_file(tmp);
    }
}
