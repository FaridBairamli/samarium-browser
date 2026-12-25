use std::path::Path;

#[derive(Debug, Clone)]
pub struct FeedArticle {
    pub title: String,
    pub link: String,
    pub published: String,
    pub summary: String,
}

/// #81 Lightweight pure-Rust RSS 2.0 & Atom XML feed parser
pub fn parse_rss_or_atom(xml: &str) -> Vec<FeedArticle> {
    let mut articles = Vec::new();
    let is_atom = xml.contains("<entry") && !xml.contains("<item");
    let tag = if is_atom { "entry" } else { "item" };
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let mut pos = 0usize;
    while let Some(rel_start) = xml[pos..].find(&open) {
        let start = pos + rel_start;
        let Some(rel_end) = xml[start..].find(&close) else {
            break;
        };
        let block = &xml[start..start + rel_end];
        let title = extract_xml_tag(block, "title").unwrap_or_else(|| "Untitled".into());
        let link = if is_atom {
            extract_atom_href(block).or_else(|| extract_xml_tag(block, "link"))
        } else {
            extract_xml_tag(block, "link")
        }
        .unwrap_or_default();
        let published = extract_xml_tag(block, "pubDate")
            .or_else(|| extract_xml_tag(block, "updated"))
            .or_else(|| extract_xml_tag(block, "published"))
            .unwrap_or_default();
        let summary = extract_xml_tag(block, "description")
            .or_else(|| extract_xml_tag(block, "summary"))
            .unwrap_or_default();
        if !link.is_empty() || title != "Untitled" {
            articles.push(FeedArticle {
                title: strip_html_tags(&title),
                link: link.trim().to_string(),
                published: published.trim().to_string(),
                summary: strip_html_tags(&summary).chars().take(240).collect(),
            });
        }
        pos = start + rel_end + close.len();
        if articles.len() >= 40 {
            break;
        }
    }
    articles
}

fn extract_xml_tag(block: &str, name: &str) -> Option<String> {
    let open = format!("<{name}");
    let close = format!("</{name}>");
    let start = block.find(&open)?;
    let after_open = block[start..].find('>')? + start + 1;
    let end = block[after_open..].find(&close)? + after_open;
    let raw = block[after_open..end].trim();
    let cleaned = raw
        .strip_prefix("<![CDATA[")
        .and_then(|s| s.strip_suffix("]]>"))
        .unwrap_or(raw);
    Some(cleaned.trim().to_string())
}

fn extract_atom_href(block: &str) -> Option<String> {
    let idx = block.find("<link")?;
    let end = block[idx..].find('>')? + idx;
    let tag = &block[idx..end];
    let h = tag.find("href=")?;
    let after = &tag[h + 5..];
    if let Some(rest) = after.strip_prefix('"') {
        rest.split('"').next().map(str::to_string)
    } else if let Some(rest) = after.strip_prefix('\'') {
        rest.split('\'').next().map(str::to_string)
    } else {
        None
    }
}

fn strip_html_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for ch in s.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// #75 Extract clickable timestamps (`MM:SS` or `HH:MM:SS`) from AI summaries / YouTube transcripts
pub fn extract_timestamps(text: &str) -> Vec<(String, u64)> {
    let mut found = Vec::new();
    for token in text.split(|c: char| !c.is_ascii_digit() && c != ':') {
        if !token.contains(':') {
            continue;
        }
        let parts: Vec<&str> = token.split(':').collect();
        let secs_opt = match parts.as_slice() {
            [m, s] if m.len() <= 2 && s.len() == 2 => {
                match (m.parse::<u64>(), s.parse::<u64>()) {
                    (Ok(mm), Ok(ss)) if ss < 60 => Some(mm * 60 + ss),
                    _ => None,
                }
            }
            [h, m, s] if h.len() <= 2 && m.len() == 2 && s.len() == 2 => {
                match (h.parse::<u64>(), m.parse::<u64>(), s.parse::<u64>()) {
                    (Ok(hh), Ok(mm), Ok(ss)) if mm < 60 && ss < 60 => {
                        Some(hh * 3600 + mm * 60 + ss)
                    }
                    _ => None,
                }
            }
            _ => None,
        };
        if let Some(secs) = secs_opt {
            if !found.iter().any(|(_, s)| *s == secs) {
                found.push((token.to_string(), secs));
                if found.len() >= 12 {
                    break;
                }
            }
        }
    }
    found
}

/// #72 Build a Perplexity Comet-style Cited Research prompt from numbered sources `[1]..[N]`
pub fn build_cited_research_context(sources: &[(String, String, String)]) -> String {
    let mut out = String::from(
        "CITED RESEARCH MODE: Answer thoroughly and cite sources inline using [1], [2], etc. Include a brief Sources list at the end.\n\n",
    );
    for (i, (title, url, excerpt)) in sources.iter().enumerate() {
        let clipped: String = excerpt.chars().take(1600).collect();
        out.push_str(&format!("[{}] {} ({})\n{}\n\n", i + 1, title, url, clipped));
    }
    out
}

/// #90 Offline Webpage Archiver — Single-File RFC 2557 MHTML Bundle
pub fn export_mhtml_archive(
    title: &str,
    url: &str,
    markdown_or_html: &str,
    out_path: &Path,
) -> Result<usize, String> {
    let boundary = "----=_Samarium_Archive_Boundary_001";
    let html_body = if markdown_or_html.trim_start().starts_with('<') {
        markdown_or_html.to_string()
    } else {
        let escaped = markdown_or_html
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        format!(
            "<!doctype html><html><head><meta charset=\"utf-8\"><title>{title}</title></head><body><h1>{title}</h1><p><a href=\"{url}\">{url}</a></p><pre style=\"white-space:pre-wrap;font-family:Segoe UI,sans-serif\">{escaped}</pre></body></html>"
        )
    };
    let mhtml = format!(
        "From: <Saved by Samarium Browser>\r\nSubject: {title}\r\nMIME-Version: 1.0\r\nContent-Type: multipart/related; type=\"text/html\"; boundary=\"{boundary}\"\r\n\r\n--{boundary}\r\nContent-Type: text/html; charset=\"utf-8\"\r\nContent-Location: {url}\r\n\r\n{html_body}\r\n--{boundary}--\r\n"
    );
    if let Some(parent) = out_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    std::fs::write(out_path, mhtml.as_bytes()).map_err(|e| e.to_string())?;
    Ok(mhtml.len())
}

/// #90 Offline Webpage Archiver — Single-File Markdown Bundle with YAML Frontmatter
pub fn export_markdown_bundle(
    title: &str,
    url: &str,
    markdown: &str,
    out_path: &Path,
) -> Result<usize, String> {
    let doc = format!("---\ntitle: \"{title}\"\nurl: \"{url}\"\narchived_by: Samarium Browser\n---\n\n# {title}\n\n{markdown}\n");
    if let Some(parent) = out_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    std::fs::write(out_path, doc.as_bytes()).map_err(|e| e.to_string())?;
    Ok(doc.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_rss_atom_timestamps_and_archives_mhtml() {
        let rss = r#"<rss><channel><item><title><![CDATA[Rust 1.90 Released]]></title><link>https://blog.rust-lang.org/1.90</link><pubDate>Mon, 24 Dec 2026</pubDate><description><p>Faster builds</p></description></item></channel></rss>"#;
        let items = parse_rss_or_atom(rss);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].title, "Rust 1.90 Released");
        assert_eq!(items[0].link, "https://blog.rust-lang.org/1.90");

        let atom = r#"<feed><entry><title>Atom Post</title><link href="https://example.com/atom"/><summary>Hello</summary></entry></feed>"#;
        let a_items = parse_rss_or_atom(atom);
        assert_eq!(a_items.len(), 1);
        assert_eq!(a_items[0].link, "https://example.com/atom");

        let ts = extract_timestamps("Intro at 00:45, demo at 12:30, recap 1:02:10");
        assert_eq!(ts, vec![("00:45".into(), 45), ("12:30".into(), 750), ("1:02:10".into(), 3730)]);

        let tmp = std::env::temp_dir().join("samarium_archive_test.mhtml");
        let n = export_mhtml_archive("Test", "https://example.com", "Hello archive", &tmp).unwrap();
        assert!(n > 100);
        let _ = std::fs::remove_file(tmp);
    }
}
