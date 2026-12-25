mod html5ever_sink;

use serde::{Deserialize, Serialize};

pub type NodeId = usize;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ElementData {
    pub tag: String,
    pub attrs: Vec<(String, String)>,
}

impl ElementData {
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    pub fn id(&self) -> Option<&str> {
        self.attr("id")
    }

    pub fn classes(&self) -> Vec<&str> {
        self.attr("class")
            .map(|c| c.split_whitespace().collect())
            .unwrap_or_default()
    }

    pub fn has_class(&self, class: &str) -> bool {
        self.attr("class")
            .map(|c| c.split_whitespace().any(|item| item == class))
            .unwrap_or(false)
    }

    pub fn href(&self) -> Option<&str> {
        self.attr("href")
    }

    pub fn src(&self) -> Option<&str> {
        self.attr("src")
    }

    pub fn alt(&self) -> Option<&str> {
        self.attr("alt")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum NodeKind {
    Document,
    Element(ElementData),
    Text(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Node {
    pub id: NodeId,
    pub parent: Option<NodeId>,
    pub children: Vec<NodeId>,
    pub kind: NodeKind,
}

impl Node {
    pub fn as_element(&self) -> Option<&ElementData> {
        match &self.kind {
            NodeKind::Element(e) => Some(e),
            _ => None,
        }
    }

    pub fn as_text(&self) -> Option<&str> {
        match &self.kind {
            NodeKind::Text(t) => Some(t.as_str()),
            _ => None,
        }
    }
}

/// Arena-allocated DOM tree for minimal heap overhead and low RAM usage.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Document {
    pub nodes: Vec<Node>,
    pub root: NodeId,
}

impl Document {
    pub fn new() -> Self {
        let root = Node {
            id: 0,
            parent: None,
            children: Vec::new(),
            kind: NodeKind::Document,
        };
        Self {
            nodes: vec![root],
            root: 0,
        }
    }

    pub fn add_node(&mut self, parent: NodeId, kind: NodeKind) -> NodeId {
        let id = self.nodes.len();
        self.nodes.push(Node {
            id,
            parent: Some(parent),
            children: Vec::new(),
            kind,
        });
        self.nodes[parent].children.push(id);
        id
    }

    pub fn get(&self, id: NodeId) -> &Node {
        &self.nodes[id]
    }

    pub fn find_first_tag(&self, tag: &str) -> Option<NodeId> {
        self.nodes.iter().find_map(|n| match &n.kind {
            NodeKind::Element(el) if el.tag == tag => Some(n.id),
            _ => None,
        })
    }

    pub fn body(&self) -> NodeId {
        self.find_first_tag("body")
            .or_else(|| self.find_first_tag("html"))
            .unwrap_or(self.root)
    }

    pub fn title(&self) -> Option<String> {
        let id = self.find_first_tag("title")?;
        let text = self.text_content(id);
        let trimmed = text.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    }

    pub fn text_content(&self, node_id: NodeId) -> String {
        let mut out = String::new();
        self.collect_text(node_id, &mut out);
        out
    }

    fn collect_text(&self, node_id: NodeId, out: &mut String) {
        match &self.nodes[node_id].kind {
            NodeKind::Text(t) => out.push_str(t),
            NodeKind::Document | NodeKind::Element(_) => {
                for &child in &self.nodes[node_id].children {
                    self.collect_text(child, out);
                }
            }
        }
    }

    pub fn inline_stylesheets(&self) -> Vec<String> {
        let mut sheets = Vec::new();
        for node in &self.nodes {
            if let NodeKind::Element(el) = &node.kind {
                if el.tag == "style" {
                    let css = self.text_content(node.id);
                    if !css.trim().is_empty() {
                        sheets.push(css);
                    }
                }
            }
        }
        sheets
    }

    pub fn external_stylesheet_hrefs(&self) -> Vec<String> {
        let mut hrefs = Vec::new();
        for node in &self.nodes {
            if let NodeKind::Element(el) = &node.kind {
                if el.tag == "link" {
                    let is_stylesheet = el
                        .attr("rel")
                        .map(|r| {
                            r.split_whitespace()
                                .any(|tok| tok.eq_ignore_ascii_case("stylesheet"))
                        })
                        .unwrap_or(false);
                    if is_stylesheet {
                        if let Some(href) = el.href() {
                            if !href.trim().is_empty() {
                                hrefs.push(href.trim().to_string());
                            }
                        }
                    }
                }
            }
        }
        hrefs
    }

    pub fn image_urls(&self) -> Vec<String> {
        let mut urls = Vec::new();
        for node in &self.nodes {
            if let NodeKind::Element(el) = &node.kind {
                if el.tag == "img" {
                    if let Some(src) = el.src() {
                        if !src.trim().is_empty() {
                            urls.push(src.trim().to_string());
                        }
                    }
                }
            }
        }
        urls
    }

    pub fn ancestors(&self, mut node_id: NodeId) -> Vec<NodeId> {
        let mut out = Vec::new();
        while let Some(parent) = self.nodes[node_id].parent {
            out.push(parent);
            node_id = parent;
        }
        out
    }

    /// Walk up ancestors to find the nearest enclosing `<a href="...">`.
    pub fn enclosing_link(&self, mut node_id: NodeId) -> Option<String> {
        loop {
            if let NodeKind::Element(el) = &self.nodes[node_id].kind {
                if el.tag == "a" {
                    if let Some(href) = el.href() {
                        return Some(href.to_string());
                    }
                }
            }
            match self.nodes[node_id].parent {
                Some(p) => node_id = p,
                None => return None,
            }
        }
    }

    /// Convert the parsed DOM body into clean Markdown suitable for LLMs, Web Clipper, and MCP.
    /// Uses an explicit depth-capped walk so deeply nested documents cannot overflow the stack.
    pub fn to_markdown(&self) -> String {
        let body = self.body();
        let raw = self.node_to_markdown(body, 0);
        collapse_blank_lines(&raw)
    }

    fn node_to_markdown(&self, node_id: NodeId, depth: usize) -> String {
        if depth > 128 {
            return self.text_content(node_id);
        }
        match &self.nodes[node_id].kind {
            NodeKind::Text(t) => t.clone(),
            NodeKind::Document => {
                let mut out = String::new();
                for &child in &self.nodes[node_id].children {
                    out.push_str(&self.node_to_markdown(child, depth + 1));
                }
                out
            }
            NodeKind::Element(el) => {
                let tag = el.tag.as_str();
                if matches!(
                    tag,
                    "script" | "style" | "noscript" | "link" | "meta" | "head" | "template" | "svg"
                ) {
                    return String::new();
                }
                if el.attr("hidden").is_some()
                    || el.attr("aria-hidden").is_some_and(|v| v.eq_ignore_ascii_case("true"))
                {
                    return String::new();
                }
                let mut children = String::new();
                let mut cells: Vec<String> = Vec::new();
                let is_tr = tag == "tr";
                for &child in &self.nodes[node_id].children {
                    let piece = self.node_to_markdown(child, depth + 1);
                    if is_tr && matches!(self.nodes[child].kind, NodeKind::Element(_)) {
                        let trimmed = piece.trim().replace('\n', " ");
                        if !trimmed.is_empty() {
                            cells.push(trimmed);
                        }
                    }
                    children.push_str(&piece);
                }
                match tag {
                    "h1" => format!("\n# {}\n\n", children.trim()),
                    "h2" => format!("\n## {}\n\n", children.trim()),
                    "h3" => format!("\n### {}\n\n", children.trim()),
                    "h4" => format!("\n#### {}\n\n", children.trim()),
                    "h5" => format!("\n##### {}\n\n", children.trim()),
                    "h6" => format!("\n###### {}\n\n", children.trim()),
                    "p" => format!("\n{}\n\n", children.trim()),
                    "br" => "\n".to_string(),
                    "hr" => "\n---\n\n".to_string(),
                    "strong" | "b" => {
                        let t = children.trim();
                        if t.is_empty() { String::new() } else { format!("**{t}**") }
                    }
                    "em" | "i" => {
                        let t = children.trim();
                        if t.is_empty() { String::new() } else { format!("*{t}*") }
                    }
                    "code" => {
                        let t = children.trim();
                        if t.is_empty() { String::new() } else { format!("`{t}`") }
                    }
                    "pre" => format!("\n```\n{}\n```\n\n", children.trim()),
                    "blockquote" => {
                        let quoted = children
                            .trim()
                            .lines()
                            .map(|l| format!("> {l}"))
                            .collect::<Vec<_>>()
                            .join("\n");
                        format!("\n{quoted}\n\n")
                    }
                    "a" => {
                        let label = children.trim();
                        if let Some(href) = el.href().filter(|h| !h.trim().is_empty()) {
                            if !label.is_empty() {
                                return format!("[{label}]({})", href.trim());
                            }
                        }
                        children
                    }
                    "img" => {
                        let w = el.attr("width").and_then(|v| v.parse::<u32>().ok());
                        let h = el.attr("height").and_then(|v| v.parse::<u32>().ok());
                        if w.is_some_and(|px| px <= 2) && h.is_some_and(|px| px <= 2) {
                            return String::new();
                        }
                        let src = el.src().unwrap_or("").trim();
                        let alt = el.alt().unwrap_or("").trim();
                        if src.is_empty() || (alt.is_empty() && src.starts_with("data:")) {
                            String::new()
                        } else {
                            format!("![{alt}]({src})")
                        }
                    }
                    "ul" | "ol" => format!("\n{children}\n"),
                    "li" => {
                        let ordered = self.nodes[node_id]
                            .parent
                            .and_then(|pid| self.nodes[pid].as_element())
                            .is_some_and(|pe| pe.tag == "ol");
                        let prefix = if ordered { "1. " } else { "- " };
                        let t = children.trim();
                        if t.is_empty() { String::new() } else { format!("{prefix}{t}\n") }
                    }
                    "table" => format!("\n{children}\n"),
                    "tr" => {
                        if cells.is_empty() {
                            String::new()
                        } else {
                            format!("| {} |\n", cells.join(" | "))
                        }
                    }
                    "div" | "section" | "article" | "main" | "aside" | "nav" | "header" | "footer" => {
                        format!("\n{children}")
                    }
                    _ => children,
                }
            }
        }
    }

    /// Build a compact ARIA-like interactive snapshot (`[e1]`, `[e2]`, ...) for pure-Rust tabs.
    pub fn interactive_snapshot(&self, max_chars: usize) -> String {
        let mut controls = Vec::new();
        let mut ref_idx = 0usize;
        for node in &self.nodes {
            let Some(el) = node.as_element() else { continue };
            if el.attr("hidden").is_some()
                || el.attr("aria-hidden").is_some_and(|v| v.eq_ignore_ascii_case("true"))
            {
                continue;
            }
            let role = match el.tag.as_str() {
                "a" if el.href().is_some() => "link",
                "button" => "button",
                "input" => {
                    let ty = el.attr("type").unwrap_or("text");
                    if ty.eq_ignore_ascii_case("hidden") {
                        continue;
                    }
                    if ty.eq_ignore_ascii_case("submit") || ty.eq_ignore_ascii_case("button") {
                        "button"
                    } else if ty.eq_ignore_ascii_case("checkbox") {
                        "checkbox"
                    } else {
                        "textbox"
                    }
                }
                "textarea" => "textbox",
                "select" => "combobox",
                _ => continue,
            };
            ref_idx += 1;
            let raw_name = el
                .attr("aria-label")
                .or_else(|| el.attr("placeholder"))
                .or_else(|| el.attr("name"))
                .map(str::to_string)
                .unwrap_or_else(|| self.text_content(node.id));
            let label: String = raw_name
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .chars()
                .take(80)
                .collect();
            let extra = if el.tag == "a" {
                el.href()
                    .map(|h| format!(" -> {}", h.chars().take(80).collect::<String>()))
                    .unwrap_or_default()
            } else if el.tag == "input"
                && el.attr("type").is_some_and(|t| t.eq_ignore_ascii_case("password"))
            {
                " (password)".to_string()
            } else {
                String::new()
            };
            controls.push(format!("[e{ref_idx}] {role} \"{label}\"{extra}"));
            if controls.len() >= 120 {
                break;
            }
        }
        let mut out = String::new();
        if !controls.is_empty() {
            out.push_str("Interactive elements:\n");
            for line in controls {
                if out.len() + line.len() + 1 > max_chars {
                    out.push_str("...(elements truncated)\n");
                    break;
                }
                out.push_str(&line);
                out.push('\n');
            }
            out.push('\n');
        }
        let remaining = max_chars.saturating_sub(out.len());
        if remaining > 32 {
            let md = self.to_markdown();
            let snippet: String = md.chars().take(remaining).collect();
            out.push_str(&snippet);
            if md.chars().count() > remaining {
                out.push_str("\n...(content truncated)");
            }
        }
        out
    }
}

fn collapse_blank_lines(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut blank_run = 0usize;
    for line in raw.lines() {
        let trimmed = line.trim_end();
        if trimmed.is_empty() {
            blank_run += 1;
            if blank_run <= 1 && !out.is_empty() {
                out.push('\n');
            }
        } else {
            blank_run = 0;
            out.push_str(trimmed);
            out.push('\n');
        }
    }
    out.trim().to_string()
}

impl Document {
    /// #96 Serialize an element subtree (e.g. inline `<svg>...</svg>`) back into XML for `resvg`.
    pub fn serialize_subtree_xml(&self, node_id: NodeId) -> String {
        let mut out = String::new();
        self.serialize_xml_rec(node_id, 0, &mut out);
        out
    }

    fn serialize_xml_rec(&self, node_id: NodeId, depth: usize, out: &mut String) {
        if depth > 64 || node_id >= self.nodes.len() {
            return;
        }
        match &self.nodes[node_id].kind {
            NodeKind::Text(t) => out.push_str(t),
            NodeKind::Element(el) => {
                out.push('<');
                out.push_str(&el.tag);
                if el.tag == "svg" && el.attr("xmlns").is_none() {
                    out.push_str(" xmlns=\"http://www.w3.org/2000/svg\"");
                }
                for (k, v) in &el.attrs {
                    out.push(' ');
                    out.push_str(k);
                    out.push_str("=\"");
                    out.push_str(&v.replace('"', "&quot;"));
                    out.push('"');
                }
                out.push('>');
                for &c in &self.nodes[node_id].children {
                    self.serialize_xml_rec(c, depth + 1, out);
                }
                out.push_str("</");
                out.push_str(&el.tag);
                out.push('>');
            }
            NodeKind::Document => {
                for &c in &self.nodes[node_id].children {
                    self.serialize_xml_rec(c, depth + 1, out);
                }
            }
        }
    }
}

impl Default for Document {
    fn default() -> Self {
        Self::new()
    }
}

/// #92 Parse an HTML5 document string using WHATWG spec-compliant `html5ever` into our arena DOM tree.
pub fn parse_html(input: &str) -> Document {
    html5ever_sink::parse_html_spec(input)
}

#[allow(dead_code)]
fn parse_html_legacy(input: &str) -> Document {
    let mut parser = HtmlParser::new(input);
    parser.parse();
    parser.doc
}

#[allow(dead_code)]
fn is_void_element(tag: &str) -> bool {
    matches!(
        tag,
        "area"
            | "base"
            | "br"
            | "col"
            | "embed"
            | "hr"
            | "img"
            | "input"
            | "link"
            | "meta"
            | "param"
            | "source"
            | "track"
            | "wbr"
    )
}

#[allow(dead_code)]
fn is_raw_text_element(tag: &str) -> bool {
    matches!(tag, "script" | "style" | "textarea" | "title")
}

#[allow(dead_code)]
struct HtmlParser<'a> {
    input: &'a str,
    bytes: &'a [u8],
    pos: usize,
    doc: Document,
    stack: Vec<NodeId>,
}

#[allow(dead_code)]
impl<'a> HtmlParser<'a> {
    fn new(input: &'a str) -> Self {
        let doc = Document::new();
        let root = doc.root;
        Self {
            input,
            bytes: input.as_bytes(),
            pos: 0,
            doc,
            stack: vec![root],
        }
    }

    fn current_parent(&self) -> NodeId {
        *self.stack.last().unwrap_or(&self.doc.root)
    }

    fn eof(&self) -> bool {
        self.pos >= self.bytes.len()
    }

    fn starts_with_ignore_ascii_case(&self, pat: &str) -> bool {
        let end = self.pos + pat.len();
        if end > self.bytes.len() {
            return false;
        }
        self.bytes[self.pos..end].eq_ignore_ascii_case(pat.as_bytes())
    }

    fn parse(&mut self) {
        while !self.eof() {
            if self.bytes[self.pos] == b'<' {
                if self.starts_with_ignore_ascii_case("<!--") {
                    self.consume_comment();
                } else if self.starts_with_ignore_ascii_case("<!")
                    || self.starts_with_ignore_ascii_case("<?")
                {
                    self.consume_bang_or_pi();
                } else if self.pos + 1 < self.bytes.len() && self.bytes[self.pos + 1] == b'/' {
                    self.consume_end_tag();
                } else if self.pos + 1 < self.bytes.len()
                    && self.bytes[self.pos + 1].is_ascii_alphabetic()
                {
                    self.consume_start_tag();
                } else {
                    // Literal '<' in text
                    self.pos += 1;
                    self.append_text("<");
                }
            } else {
                let start = self.pos;
                while !self.eof() && self.bytes[self.pos] != b'<' {
                    self.pos += 1;
                }
                let raw = &self.input[start..self.pos];
                let decoded = decode_entities(raw);
                self.append_text(&decoded);
            }
        }
    }

    fn append_text(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        let parent = self.current_parent();
        if let Some(&last_child) = self.doc.nodes[parent].children.last() {
            if let NodeKind::Text(existing) = &mut self.doc.nodes[last_child].kind {
                existing.push_str(text);
                return;
            }
        }
        self.doc.add_node(parent, NodeKind::Text(text.to_string()));
    }

    fn consume_comment(&mut self) {
        self.pos += 4; // skip "<!--"
        if let Some(rel) = self.input[self.pos..].find("-->") {
            self.pos += rel + 3;
        } else {
            self.pos = self.bytes.len();
        }
    }

    fn consume_bang_or_pi(&mut self) {
        if let Some(rel) = self.input[self.pos..].find('>') {
            self.pos += rel + 1;
        } else {
            self.pos = self.bytes.len();
        }
    }

    fn consume_end_tag(&mut self) {
        self.pos += 2; // skip "</"
        let start = self.pos;
        while !self.eof()
            && !self.bytes[self.pos].is_ascii_whitespace()
            && self.bytes[self.pos] != b'>'
        {
            self.pos += 1;
        }
        let tag = self.input[start..self.pos].to_ascii_lowercase();
        while !self.eof() && self.bytes[self.pos] != b'>' {
            self.pos += 1;
        }
        if !self.eof() {
            self.pos += 1; // skip '>'
        }

        // Unwind stack to matching open tag if present.
        if let Some(idx) = self.stack.iter().rposition(|&nid| {
            matches!(&self.doc.nodes[nid].kind, NodeKind::Element(e) if e.tag == tag)
        }) {
            self.stack.truncate(idx);
        }
    }

    fn consume_start_tag(&mut self) {
        self.pos += 1; // skip '<'
        let tag_start = self.pos;
        while !self.eof()
            && !self.bytes[self.pos].is_ascii_whitespace()
            && self.bytes[self.pos] != b'>'
            && self.bytes[self.pos] != b'/'
        {
            self.pos += 1;
        }
        let tag = self.input[tag_start..self.pos].to_ascii_lowercase();
        let mut attrs = Vec::new();
        let mut self_closing = false;

        loop {
            self.skip_whitespace();
            if self.eof() {
                break;
            }
            if self.bytes[self.pos] == b'>' {
                self.pos += 1;
                break;
            }
            if self.bytes[self.pos] == b'/' {
                self.pos += 1;
                self_closing = true;
                if !self.eof() && self.bytes[self.pos] == b'>' {
                    self.pos += 1;
                }
                break;
            }

            // Parse attribute name
            let name_start = self.pos;
            while !self.eof()
                && !self.bytes[self.pos].is_ascii_whitespace()
                && self.bytes[self.pos] != b'='
                && self.bytes[self.pos] != b'>'
                && self.bytes[self.pos] != b'/'
            {
                self.pos += 1;
            }
            if self.pos == name_start {
                self.pos += 1;
                continue;
            }
            let attr_name = self.input[name_start..self.pos].to_ascii_lowercase();
            self.skip_whitespace();

            let attr_val = if !self.eof() && self.bytes[self.pos] == b'=' {
                self.pos += 1;
                self.skip_whitespace();
                self.consume_attr_value()
            } else {
                String::new()
            };
            attrs.push((attr_name, decode_entities(&attr_val)));
        }

        // Auto-close implicit <p> or <li> siblings for cleaner trees.
        if matches!(tag.as_str(), "p" | "div" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "ul" | "ol" | "section" | "article" | "header" | "footer") {
            if let Some(&top) = self.stack.last() {
                if matches!(&self.doc.nodes[top].kind, NodeKind::Element(e) if e.tag == "p") {
                    self.stack.pop();
                }
            }
        }
        if tag == "li" {
            if let Some(&top) = self.stack.last() {
                if matches!(&self.doc.nodes[top].kind, NodeKind::Element(e) if e.tag == "li") {
                    self.stack.pop();
                }
            }
        }

        let parent = self.current_parent();
        let node_id = self
            .doc
            .add_node(parent, NodeKind::Element(ElementData { tag: tag.clone(), attrs }));

        const MAX_PARSER_NESTING_DEPTH: usize = 511;
        if !self_closing && !is_void_element(&tag) {
            if is_raw_text_element(&tag) {
                self.consume_raw_text(&tag, node_id);
            } else if self.stack.len() < MAX_PARSER_NESTING_DEPTH {
                self.stack.push(node_id);
            }
        }
    }

    fn consume_raw_text(&mut self, tag: &str, node_id: NodeId) {
        let close_pat = format!("</{tag}");
        let pat_bytes = close_pat.as_bytes();
        let start = self.pos;
        let mut end = self.bytes.len();
        let mut scan = self.pos;
        while scan + pat_bytes.len() <= self.bytes.len() {
            if self.bytes[scan..scan + pat_bytes.len()].eq_ignore_ascii_case(pat_bytes) {
                end = scan;
                break;
            }
            scan += 1;
        }
        let content = &self.input[start..end];
        if !content.is_empty() {
            let text = if tag == "title" || tag == "textarea" {
                decode_entities(content)
            } else {
                content.to_string()
            };
            self.doc.add_node(node_id, NodeKind::Text(text));
        }
        self.pos = end;
        if !self.eof() {
            if let Some(gt) = self.input[self.pos..].find('>') {
                self.pos += gt + 1;
            } else {
                self.pos = self.bytes.len();
            }
        }
    }

    fn consume_attr_value(&mut self) -> String {
        if self.eof() {
            return String::new();
        }
        let quote = self.bytes[self.pos];
        if quote == b'"' || quote == b'\'' {
            self.pos += 1;
            let start = self.pos;
            while !self.eof() && self.bytes[self.pos] != quote {
                self.pos += 1;
            }
            let val = self.input[start..self.pos].to_string();
            if !self.eof() {
                self.pos += 1;
            }
            val
        } else {
            let start = self.pos;
            while !self.eof()
                && !self.bytes[self.pos].is_ascii_whitespace()
                && self.bytes[self.pos] != b'>'
            {
                self.pos += 1;
            }
            self.input[start..self.pos].to_string()
        }
    }

    fn skip_whitespace(&mut self) {
        while !self.eof() && self.bytes[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }
}

pub fn decode_entities(input: &str) -> String {
    if !input.contains('&') {
        return input.to_string();
    }
    let mut out = String::with_capacity(input.len());
    let mut chars = input.char_indices().peekable();
    while let Some((i, ch)) = chars.next() {
        if ch == '&' {
            let rest = &input[i + 1..];
            if let Some(semi) = rest.find(';') {
                if semi <= 12 {
                    let entity = &rest[..semi];
                    if let Some(decoded) = decode_single_entity(entity) {
                        out.push_str(&decoded);
                        let target = i + 1 + semi;
                        while let Some(&(idx, _)) = chars.peek() {
                            chars.next();
                            if idx == target {
                                break;
                            }
                        }
                        continue;
                    }
                }
            }
        }
        out.push(ch);
    }
    out
}

fn decode_single_entity(entity: &str) -> Option<String> {
    match entity {
        "amp" => Some("&".to_string()),
        "lt" => Some("<".to_string()),
        "gt" => Some(">".to_string()),
        "quot" => Some("\"".to_string()),
        "apos" => Some("'".to_string()),
        "nbsp" => Some(" ".to_string()),
        "mdash" => Some("—".to_string()),
        "ndash" => Some("–".to_string()),
        "copy" => Some("©".to_string()),
        "reg" => Some("®".to_string()),
        "trade" => Some("™".to_string()),
        "hellip" => Some("…".to_string()),
        "bull" => Some("•".to_string()),
        "middot" => Some("·".to_string()),
        "rarr" => Some("→".to_string()),
        "larr" => Some("←".to_string()),
        "laquo" => Some("«".to_string()),
        "raquo" => Some("»".to_string()),
        "lsquo" => Some("‘".to_string()),
        "rsquo" => Some("’".to_string()),
        "ldquo" => Some("“".to_string()),
        "rdquo" => Some("”".to_string()),
        _ if entity.starts_with("#x") || entity.starts_with("#X") => {
            u32::from_str_radix(&entity[2..], 16)
                .ok()
                .and_then(char::from_u32)
                .map(|c| c.to_string())
        }
        _ if entity.starts_with('#') => entity[1..]
            .parse::<u32>()
            .ok()
            .and_then(char::from_u32)
            .map(|c| c.to_string()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_document_and_extracts_metadata() {
        let html = r#"
            <!DOCTYPE html>
            <html>
              <head>
                <title>Samarium &amp; Rust</title>
                <link rel="stylesheet" href="/app.css">
                <style>body { color: #222; }</style>
              </head>
              <body>
                <div id="main" class="card primary">
                  <h1>Hello&#32;World</h1>
                  <p>Visit <a href="https://example.com">Example</a><br>Now!</p>
                </div>
              </body>
            </html>
        "#;
        let doc = parse_html(html);
        assert_eq!(doc.title().as_deref(), Some("Samarium & Rust"));
        assert_eq!(doc.external_stylesheet_hrefs(), vec!["/app.css"]);
        assert_eq!(doc.inline_stylesheets().len(), 1);
        let a_id = doc.find_first_tag("a").unwrap();
        assert_eq!(
            doc.enclosing_link(a_id).as_deref(),
            Some("https://example.com")
        );
    }

    #[test]
    fn handles_utf8_in_raw_text_elements() {
        let html = "<html><head><title>Azərbaycan · Rust</title><script>var s = 'ıə·🚀';</script><style>/* ·ıə */ body { color: #111; }</style></head><body><p>Salam dünya!</p></body></html>";
        let doc = parse_html(html);
        assert_eq!(doc.title().as_deref(), Some("Azərbaycan · Rust"));
        assert_eq!(doc.inline_stylesheets().len(), 1);
    }

    #[test]
    fn converts_dom_to_markdown_and_caps_deep_nesting() {
        let html = r#"<html><body><h1>Guide</h1><p>Read <strong>Samarium</strong> at <a href="https://example.com">Docs</a>.</p><ul><li>Fast</li><li>Safe</li></ul><img src="https://tracker/p.gif" width="1" height="1"></body></html>"#;
        let doc = parse_html(html);
        let md = doc.to_markdown();
        assert!(md.contains("# Guide"));
        assert!(md.contains("**Samarium**"));
        assert!(md.contains("[Docs](https://example.com)"));
        assert!(md.contains("- Fast"));
        assert!(!md.contains("tracker/p.gif"));

        // 700 nested divs must flatten safely without overflowing
        let deep = format!("{}{}{}", "<div>".repeat(700), "Deep Text", "</div>".repeat(700));
        let deep_doc = parse_html(&deep);
        assert!(deep_doc.to_markdown().contains("Deep Text"));
    }
}
