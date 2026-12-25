use browser_storage::CustomSearchEngine;
use egui::Pos2;
use std::path::{Path, PathBuf};

// ---------------------------------------------------------------------------
// #22 Native Mouse Gestures & #23 Rocker Gestures
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseGestureAction {
    Back,
    Forward,
    NewTab,
    CloseTab,
    ScrollTop,
    Reload,
    ReopenClosedTab,
}

impl MouseGestureAction {
    pub fn label(self) -> &'static str {
        match self {
            Self::Back => "← Back",
            Self::Forward => "→ Forward",
            Self::NewTab => "↓ New Tab",
            Self::CloseTab => "↓→ Close Tab",
            Self::ScrollTop => "↑ Top",
            Self::Reload => "↑↓ Reload",
            Self::ReopenClosedTab => "→← Reopen Tab",
        }
    }
}

#[derive(Debug, Default)]
pub struct MouseGestureTracker {
    pub active: bool,
    pub points: Vec<Pos2>,
    pub directions: Vec<char>,
    pub rocker_fired: bool,
}

impl MouseGestureTracker {
    pub fn start(&mut self, pos: Pos2) {
        self.active = true;
        self.points.clear();
        self.directions.clear();
        self.points.push(pos);
        self.rocker_fired = false;
    }

    pub fn push(&mut self, pos: Pos2) {
        if !self.active {
            return;
        }
        if let Some(&last) = self.points.last() {
            let dx = pos.x - last.x;
            let dy = pos.y - last.y;
            let dist = (dx * dx + dy * dy).sqrt();
            if dist >= 28.0 {
                self.points.push(pos);
                let dir = if dx.abs() > dy.abs() {
                    if dx > 0.0 { 'R' } else { 'L' }
                } else if dy > 0.0 {
                    'D'
                } else {
                    'U'
                };
                if self.directions.last().copied() != Some(dir) && self.directions.len() < 4 {
                    self.directions.push(dir);
                }
            }
        }
    }

    pub fn current_action(&self) -> Option<MouseGestureAction> {
        let sig: String = self.directions.iter().collect();
        match sig.as_str() {
            "L" => Some(MouseGestureAction::Back),
            "R" => Some(MouseGestureAction::Forward),
            "D" => Some(MouseGestureAction::NewTab),
            "DR" => Some(MouseGestureAction::CloseTab),
            "U" => Some(MouseGestureAction::ScrollTop),
            "UD" | "DU" => Some(MouseGestureAction::Reload),
            "RL" => Some(MouseGestureAction::ReopenClosedTab),
            _ => None,
        }
    }

    pub fn finish(&mut self) -> Option<MouseGestureAction> {
        let act = if self.rocker_fired {
            None
        } else {
            self.current_action()
        };
        self.active = false;
        self.points.clear();
        self.directions.clear();
        self.rocker_fired = false;
        act
    }
}

// ---------------------------------------------------------------------------
// #30 Pure-Rust QR Code Matrix Generator (ISO/IEC 18004 Byte Mode, V1-V6 ECC-L)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct QrMatrix {
    pub size: usize,
    pub modules: Vec<bool>,
}

impl QrMatrix {
    pub fn get(&self, x: usize, y: usize) -> bool {
        self.modules[y * self.size + x]
    }
}

/// Encodes a URL/string (up to 130 bytes) into a real, scannable QR Code (Error Correction Level L).
pub fn encode_qr_code(text: &str) -> QrMatrix {
    let bytes: Vec<u8> = text.as_bytes().iter().copied().take(130).collect();
    // Choose smallest QR version (1..=6, Level L capacity in bytes: 17, 32, 53, 78, 106, 134)
    let (ver, data_cw, ecc_cw, align_pos): (usize, usize, usize, &[usize]) = match bytes.len() {
        0..=17 => (1, 19, 7, &[]),
        18..=32 => (2, 34, 10, &[6, 18]),
        33..=53 => (3, 55, 15, &[6, 22]),
        54..=78 => (4, 80, 20, &[6, 26]),
        79..=106 => (5, 108, 26, &[6, 30]),
        _ => (6, 136, 18, &[6, 34]), // V6-L uses 2 blocks of 68+18, handle cleanly below
    };
    let size = 17 + ver * 4;

    // 1. Build bit stream: Mode 0100 (Byte) + 8-bit length + bytes + terminator + pad
    let mut bits: Vec<bool> = Vec::with_capacity(data_cw * 8);
    let push_bits = |b: &mut Vec<bool>, val: u32, len: usize| {
        for i in (0..len).rev() {
            b.push(((val >> i) & 1) != 0);
        }
    };
    push_bits(&mut bits, 0b0100, 4);
    push_bits(&mut bits, bytes.len() as u32, 8);
    for &byte in &bytes {
        push_bits(&mut bits, byte as u32, 8);
    }
    let max_bits = data_cw * 8;
    let term = (max_bits.saturating_sub(bits.len())).min(4);
    push_bits(&mut bits, 0, term);
    while bits.len() % 8 != 0 {
        bits.push(false);
    }
    let pad_bytes = [0xECu8, 0x11u8];
    let mut pad_i = 0usize;
    while bits.len() < max_bits {
        push_bits(&mut bits, pad_bytes[pad_i % 2] as u32, 8);
        pad_i += 1;
    }

    let mut data_codewords = Vec::with_capacity(data_cw);
    for chunk in bits.chunks(8) {
        let mut v = 0u8;
        for &bit in chunk {
            v = (v << 1) | (bit as u8);
        }
        data_codewords.push(v);
    }

    // 2. Compute Reed-Solomon ECC codewords (V1-V5 single block, V6 2 interleaved blocks)
    let final_codewords: Vec<u8> = if ver == 6 {
        let b1 = &data_codewords[..68];
        let b2 = &data_codewords[68..136];
        let e1 = rs_compute_ecc(b1, ecc_cw);
        let e2 = rs_compute_ecc(b2, ecc_cw);
        let mut out = Vec::with_capacity(136 + 36);
        for i in 0..68 {
            out.push(b1[i]);
            out.push(b2[i]);
        }
        for i in 0..ecc_cw {
            out.push(e1[i]);
            out.push(e2[i]);
        }
        out
    } else {
        let ecc = rs_compute_ecc(&data_codewords, ecc_cw);
        let mut out = data_codewords;
        out.extend(ecc);
        out
    };

    // 3. Place function patterns (finder, separators, timing, alignment, dark module, format reserve)
    let mut modules = vec![false; size * size];
    let mut is_func = vec![false; size * size];
    let set_fn = |mods: &mut [bool], func: &mut [bool], x: usize, y: usize, dark: bool| {
        mods[y * size + x] = dark;
        func[y * size + x] = true;
    };

    // Finder patterns + separators
    for &(fx, fy) in &[(0usize, 0usize), (size - 7, 0), (0, size - 7)] {
        for dy in -1i32..=7 {
            for dx in -1i32..=7 {
                let nx = fx as i32 + dx;
                let ny = fy as i32 + dy;
                if nx < 0 || ny < 0 || nx >= size as i32 || ny >= size as i32 {
                    continue;
                }
                let in_finder = dx >= 0 && dx <= 6 && dy >= 0 && dy <= 6;
                let dark = in_finder
                    && (dx == 0
                        || dx == 6
                        || dy == 0
                        || dy == 6
                        || ((2..=4).contains(&dx) && (2..=4).contains(&dy)));
                set_fn(&mut modules, &mut is_func, nx as usize, ny as usize, dark);
            }
        }
    }

    // Timing patterns
    for i in 8..(size - 8) {
        let dark = i % 2 == 0;
        if !is_func[6 * size + i] {
            set_fn(&mut modules, &mut is_func, i, 6, dark);
        }
        if !is_func[i * size + 6] {
            set_fn(&mut modules, &mut is_func, 6, i, dark);
        }
    }

    // Alignment patterns
    for &ay in align_pos {
        for &ax in align_pos {
            if is_func[ay * size + ax] {
                continue;
            }
            for dy in -2i32..=2 {
                for dx in -2i32..=2 {
                    let dark = dx.abs() == 2 || dy.abs() == 2 || (dx == 0 && dy == 0);
                    set_fn(
                        &mut modules,
                        &mut is_func,
                        (ax as i32 + dx) as usize,
                        (ay as i32 + dy) as usize,
                        dark,
                    );
                }
            }
        }
    }

    // Reserve format info strips + fixed dark module
    for i in 0..=8 {
        if i != 6 {
            is_func[8 * size + i] = true;
            is_func[i * size + 8] = true;
        }
    }
    for i in (size - 8)..size {
        is_func[8 * size + i] = true;
        is_func[i * size + 8] = true;
    }
    set_fn(&mut modules, &mut is_func, 8, size - 8, true);

    // 4. Zig-zag data bit placement with Mask Pattern 0 ((x + y) % 2 == 0)
    let mut bit_idx = 0usize;
    let total_bits = final_codewords.len() * 8;
    let mut col = (size as i32) - 1;
    let mut upward = true;
    while col > 0 {
        if col == 6 {
            col -= 1;
        }
        for step in 0..size {
            let y = if upward { size - 1 - step } else { step };
            for dx in 0..2 {
                let x = (col - dx) as usize;
                if is_func[y * size + x] {
                    continue;
                }
                let bit = if bit_idx < total_bits {
                    let byte = final_codewords[bit_idx / 8];
                    let shift = 7 - (bit_idx % 8);
                    bit_idx += 1;
                    ((byte >> shift) & 1) != 0
                } else {
                    false
                };
                // Mask pattern 0: invert when (x + y) % 2 == 0
                modules[y * size + x] = bit ^ ((x + y) % 2 == 0);
            }
        }
        col -= 2;
        upward = !upward;
    }

    // 5. Write Format Information for ECC Level L (01) + Mask 0 (000) -> 15-bit BCH + XOR mask = 0x77C4
    let fmt: u16 = 0b111011111000100;
    for i in 0..6 {
        let dark = ((fmt >> (14 - i)) & 1) != 0;
        modules[8 * size + i] = dark;
        modules[(size - 1 - i) * size + 8] = dark;
    }
    modules[8 * size + 7] = ((fmt >> 8) & 1) != 0;
    modules[8 * size + 8] = ((fmt >> 7) & 1) != 0;
    modules[7 * size + 8] = ((fmt >> 6) & 1) != 0;
    modules[(size - 7) * size + 8] = ((fmt >> 8) & 1) != 0;
    for i in 0..6 {
        let dark = ((fmt >> (5 - i)) & 1) != 0;
        modules[(5 - i) * size + 8] = dark;
    }
    for i in 0..8 {
        let dark = ((fmt >> (7 - i)) & 1) != 0;
        modules[8 * size + (size - 8 + i)] = dark;
    }

    QrMatrix { size, modules }
}

fn gf_mul(mut a: u8, mut b: u8) -> u8 {
    let mut res = 0u8;
    for _ in 0..8 {
        if (b & 1) != 0 {
            res ^= a;
        }
        let hi = (a & 0x80) != 0;
        a <<= 1;
        if hi {
            a ^= 0x1D;
        }
        b >>= 1;
    }
    res
}

fn rs_compute_ecc(data: &[u8], ecc_len: usize) -> Vec<u8> {
    // Generator polynomial (x - a^0)(x - a^1)...(x - a^(ecc_len-1))
    let mut gen = vec![0u8; ecc_len];
    gen[ecc_len - 1] = 1;
    let mut root = 1u8;
    for _ in 0..ecc_len {
        for j in 0..ecc_len {
            let prod = gf_mul(gen[j], root);
            gen[j] = if j + 1 < ecc_len { prod ^ gen[j + 1] } else { prod };
        }
        root = gf_mul(root, 2);
    }
    let mut rem = vec![0u8; ecc_len];
    for &b in data {
        let factor = b ^ rem[0];
        rem.rotate_left(1);
        rem[ecc_len - 1] = 0;
        for j in 0..ecc_len {
            rem[j] ^= gf_mul(gen[j], factor);
        }
    }
    rem
}

// ---------------------------------------------------------------------------
// #36 Pure-Rust PDF 1.4 Exporter (for Rust-engine pages & offline archival)
// ---------------------------------------------------------------------------

pub fn export_text_to_pdf(
    title: &str,
    url: &str,
    body_text: &str,
    out_path: &Path,
) -> Result<usize, String> {
    let mut lines: Vec<String> = Vec::new();
    lines.push(title.to_string());
    lines.push(url.to_string());
    lines.push("------------------------------------------------------------------------".into());
    for raw_line in body_text.lines() {
        let clean: String = raw_line
            .chars()
            .map(|c| if c.is_ascii() && !c.is_control() { c } else { ' ' })
            .collect();
        if clean.trim().is_empty() {
            lines.push(String::new());
            continue;
        }
        let mut cur = String::new();
        for word in clean.split_whitespace() {
            if !cur.is_empty() && cur.len() + 1 + word.len() > 84 {
                lines.push(std::mem::take(&mut cur));
            }
            if !cur.is_empty() {
                cur.push(' ');
            }
            cur.push_str(word);
        }
        if !cur.is_empty() {
            lines.push(cur);
        }
        if lines.len() >= 450 {
            break;
        }
    }

    let lines_per_page = 46usize;
    let pages: Vec<&[String]> = lines.chunks(lines_per_page).collect();
    let page_count = pages.len().max(1);

    // PDF object layout:
    // 1: Catalog, 2: Pages, 3: Helvetica Font, then pairs (Page obj, Content stream obj)
    let mut pdf = Vec::<u8>::new();
    pdf.extend_from_slice(b"%PDF-1.4\n");
    let mut offsets: Vec<usize> = vec![0];

    let mut push_obj = |buf: &mut Vec<u8>, body: &str| {
        offsets.push(buf.len());
        let id = offsets.len() - 1;
        buf.extend_from_slice(format!("{id} 0 obj\n{body}\nendobj\n").as_bytes());
    };

    push_obj(&mut pdf, "<< /Type /Catalog /Pages 2 0 R >>");
    let kids: Vec<String> = (0..page_count).map(|i| format!("{} 0 R", 4 + i * 2)).collect();
    push_obj(
        &mut pdf,
        &format!("<< /Type /Pages /Kids [{}] /Count {} >>", kids.join(" "), page_count),
    );
    push_obj(
        &mut pdf,
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
    );

    for (p_idx, chunk) in pages.iter().enumerate() {
        let content_id = 5 + p_idx * 2;
        push_obj(
            &mut pdf,
            &format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 3 0 R >> >> /Contents {content_id} 0 R >>"
            ),
        );
        let mut stream = String::from("BT\n/F1 10 Tf\n48 744 Td\n14 TL\n");
        for line in *chunk {
            let esc = line
                .replace('\\', "\\\\")
                .replace('(', "\\(")
                .replace(')', "\\)");
            stream.push_str(&format!("({esc}) Tj T*\n"));
        }
        stream.push_str("ET\n");
        push_obj(
            &mut pdf,
            &format!("<< /Length {} >>\nstream\n{}endstream", stream.len(), stream),
        );
    }

    let xref_pos = pdf.len();
    pdf.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len()).as_bytes());
    for &off in &offsets[1..] {
        pdf.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{}\n%%EOF\n",
            offsets.len(),
            xref_pos
        )
        .as_bytes(),
    );

    if let Some(parent) = out_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    std::fs::write(out_path, &pdf).map_err(|e| e.to_string())?;
    Ok(pdf.len())
}

// ---------------------------------------------------------------------------
// #142 Keyword Aliases, #145 Breadcrumbs, #154 Internal Autocomplete, #160 Highlight
// ---------------------------------------------------------------------------

pub fn resolve_omnibox_alias(
    input: &str,
    engines: &[CustomSearchEngine],
) -> Option<(String, String)> {
    let trimmed = input.trim();
    let (kw, rest) = trimmed.split_once(' ')?;
    let q = rest.trim();
    if q.is_empty() {
        return None;
    }
    let engine = engines
        .iter()
        .find(|e| e.keyword.eq_ignore_ascii_case(kw))?;
    let encoded: String = q
        .bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            b' ' => "+".to_string(),
            other => format!("%{other:02X}"),
        })
        .collect();
    let url = engine.url_template.replace("%s", &encoded);
    Some((engine.name.clone(), url))
}

pub fn split_url_breadcrumbs(raw_url: &str) -> Vec<(String, String)> {
    let Ok(parsed) = url::Url::parse(raw_url) else {
        return Vec::new();
    };
    let Some(host) = parsed.host_str() else {
        return Vec::new();
    };
    let origin = format!("{}://{}", parsed.scheme(), host);
    let mut out = vec![(host.to_string(), format!("{origin}/"))];
    let mut accum = origin;
    if let Some(segs) = parsed.path_segments() {
        for seg in segs {
            if seg.is_empty() {
                continue;
            }
            accum.push('/');
            accum.push_str(seg);
            out.push((seg.to_string(), accum.clone()));
            if out.len() >= 6 {
                break;
            }
        }
    }
    out
}

pub fn split_url_for_highlight(raw_url: &str) -> (String, String, String) {
    if let Ok(parsed) = url::Url::parse(raw_url) {
        if let Some(host) = parsed.host_str() {
            let prefix = format!("{}://", parsed.scheme());
            if let Some(rest) = raw_url.strip_prefix(&prefix) {
                if let Some(after_host) = rest.strip_prefix(host) {
                    return (prefix, host.to_string(), after_host.to_string());
                }
            }
        }
    }
    (String::new(), raw_url.to_string(), String::new())
}

pub fn match_internal_pages(input: &str) -> Vec<(&'static str, &'static str)> {
    const PAGES: &[(&str, &str)] = &[
        ("samarium://newtab", "New Tab & Instant Search"),
        ("samarium://settings", "Browser Settings"),
        ("samarium://settings/search", "Custom Search Engine Manager"),
        ("samarium://history", "Browsing History"),
        ("samarium://bookmarks", "Bookmarks Manager"),
        ("samarium://downloads", "Download Manager"),
        ("samarium://plugins", "Plugins & User Scripts"),
        ("samarium://tasks", "Task Manager & Memory"),
        ("samarium://privacy", "Privacy & Fingerprint Audit"),
        ("samarium://themes", "Boosts & Themes Marketplace"),
        ("samarium://feeds", "RSS / Atom Feed Reader"),
    ];
    let q = input.trim().to_ascii_lowercase();
    if !q.starts_with("samarium://") && !q.starts_with('/') {
        return Vec::new();
    }
    let needle = q.trim_start_matches("samarium://").trim_start_matches('/');
    PAGES
        .iter()
        .copied()
        .filter(|(url, desc)| {
            needle.is_empty()
                || url.to_ascii_lowercase().contains(needle)
                || desc.to_ascii_lowercase().contains(needle)
        })
        .collect()
}

// ---------------------------------------------------------------------------
// #35 Crash Recovery Sentinel
// ---------------------------------------------------------------------------

fn crash_sentinel_path() -> Option<PathBuf> {
    directories::ProjectDirs::from("dev", "Samarium", "SamariumBrowser")
        .map(|p| p.data_dir().join("session_running.lock"))
}

/// Checks if a previous session exited uncleanly, then writes a fresh lock sentinel.
pub fn check_and_arm_crash_sentinel() -> bool {
    let Some(path) = crash_sentinel_path() else {
        return false;
    };
    let unclean = path.exists();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(&path, format!("pid={}", std::process::id()));
    unclean
}

pub fn clear_crash_sentinel() {
    if let Some(path) = crash_sentinel_path() {
        let _ = std::fs::remove_file(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mouse_gestures_and_omnibox_helpers_work() {
        let mut g = MouseGestureTracker::default();
        g.start(Pos2::new(100.0, 100.0));
        g.push(Pos2::new(100.0, 160.0));
        g.push(Pos2::new(160.0, 160.0));
        assert_eq!(g.finish(), Some(MouseGestureAction::CloseTab));

        let engines = CustomSearchEngine::default_list();
        let (name, url) = resolve_omnibox_alias("gh rust wry", &engines).unwrap();
        assert_eq!(name, "GitHub");
        assert_eq!(url, "https://github.com/search?q=rust+wry");

        let crumbs = split_url_breadcrumbs("https://github.com/FaridBairamli/samarium-browser");
        assert_eq!(crumbs.len(), 3);
        assert_eq!(crumbs[0].0, "github.com");
        assert_eq!(crumbs[2].1, "https://github.com/FaridBairamli/samarium-browser");

        let (pre, host, suf) = split_url_for_highlight("https://docs.rs/egui/latest?q=1");
        assert_eq!(pre, "https://");
        assert_eq!(host, "docs.rs");
        assert_eq!(suf, "/egui/latest?q=1");

        assert!(!match_internal_pages("/set").is_empty());
    }

    #[test]
    fn qr_encoder_and_pdf_exporter_produce_valid_outputs() {
        let qr = encode_qr_code("https://github.com/FaridBairamli/samarium-browser");
        assert!(qr.size >= 29);
        // Top-left finder corner must be dark
        assert!(qr.get(0, 0));
        assert!(qr.get(3, 3));

        let tmp = std::env::temp_dir().join("samarium_pdf_test.pdf");
        let n = export_text_to_pdf("Samarium Test", "https://example.com", "Hello PDF world!", &tmp).unwrap();
        assert!(n > 200);
        let bytes = std::fs::read(&tmp).unwrap();
        assert!(bytes.starts_with(b"%PDF-1.4"));
        let _ = std::fs::remove_file(tmp);
    }
}
