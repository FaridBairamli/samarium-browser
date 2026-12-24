use engine_html::{Document, ElementData, NodeId, NodeKind};
use std::sync::OnceLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    pub const TRANSPARENT: Self = Self::rgba(0, 0, 0, 0);
    pub const BLACK: Self = Self::rgb(0, 0, 0);
    pub const WHITE: Self = Self::rgb(255, 255, 255);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Display {
    Block,
    Inline,
    Flex,
    Grid,
    ListItem,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GridTrack {
    Fr(f32),
    Px(f32),
    Auto,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlexDirection {
    Row,
    Column,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextAlign {
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Dimension {
    Px(f32),
    Percent(f32),
    Auto,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct EdgeSizes {
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub left: f32,
}

#[derive(Debug, Clone)]
pub struct ComputedStyle {
    pub display: Display,
    pub color: Color,
    pub background: Option<Color>,
    pub font_size: f32,
    pub font_bold: bool,
    pub font_italic: bool,
    pub font_mono: bool,
    pub underline: bool,
    pub text_align: TextAlign,
    pub line_height: f32,
    pub margin: EdgeSizes,
    pub margin_auto_x: bool,
    pub padding: EdgeSizes,
    pub border_width: f32,
    pub border_color: Option<Color>,
    pub border_radius: f32,
    pub width: Option<Dimension>,
    pub max_width: Option<Dimension>,
    pub height: Option<Dimension>,
    pub flex_direction: FlexDirection,
    pub flex_wrap: bool,
    pub grid_template_columns: Vec<GridTrack>,
    pub gap: f32,
    pub preserve_whitespace: bool,
}

impl Default for ComputedStyle {
    fn default() -> Self {
        Self {
            display: Display::Inline,
            color: Color::rgb(28, 30, 35),
            background: None,
            font_size: 16.0,
            font_bold: false,
            font_italic: false,
            font_mono: false,
            underline: false,
            text_align: TextAlign::Left,
            line_height: 1.48,
            margin: EdgeSizes::default(),
            margin_auto_x: false,
            padding: EdgeSizes::default(),
            border_width: 0.0,
            border_color: None,
            border_radius: 0.0,
            width: None,
            max_width: None,
            height: None,
            flex_direction: FlexDirection::Row,
            flex_wrap: false,
            grid_template_columns: Vec::new(),
            gap: 0.0,
            preserve_whitespace: false,
        }
    }
}

impl ComputedStyle {
    fn inherit_from(parent: &ComputedStyle) -> Self {
        Self {
            color: parent.color,
            font_size: parent.font_size,
            font_bold: parent.font_bold,
            font_italic: parent.font_italic,
            font_mono: parent.font_mono,
            underline: parent.underline,
            text_align: parent.text_align,
            line_height: parent.line_height,
            preserve_whitespace: parent.preserve_whitespace,
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone)]
pub struct StyledTree {
    pub styles: Vec<ComputedStyle>,
}

impl StyledTree {
    pub fn style(&self, id: NodeId) -> &ComputedStyle {
        &self.styles[id]
    }
}

#[derive(Debug, Clone)]
pub struct Stylesheet {
    pub rules: Vec<Rule>,
}

#[derive(Debug, Clone)]
pub struct Rule {
    pub selectors: Vec<Selector>,
    pub declarations: Vec<Declaration>,
}

#[derive(Debug, Clone)]
pub struct Declaration {
    pub property: String,
    pub value: String,
}

#[derive(Debug, Clone)]
pub struct Selector {
    /// Parts from left (ancestor) to right (subject), with direct-child flag on each step.
    pub parts: Vec<(SimpleSelector, bool)>,
    pub unsupported_pseudo: bool,
}

#[derive(Debug, Clone, Default)]
pub struct SimpleSelector {
    pub tag: Option<String>,
    pub id: Option<String>,
    pub classes: Vec<String>,
    pub universal: bool,
}

impl Selector {
    pub fn specificity(&self) -> (u32, u32, u32) {
        let mut ids = 0;
        let mut classes = 0;
        let mut tags = 0;
        for (part, _) in &self.parts {
            if part.id.is_some() {
                ids += 1;
            }
            classes += part.classes.len() as u32;
            if part.tag.is_some() {
                tags += 1;
            }
        }
        (ids, classes, tags)
    }
}

pub const USER_AGENT_CSS: &str = r#"
head, script, style, meta, link, title, noscript, template, svg { display: none; }
html, body { display: block; margin: 0; padding: 0; font-size: 16px; color: #1c1e23; background-color: #ffffff; }
body { padding: 16px 24px; }
div, section, article, main, header, footer, nav, aside, figure, figcaption, form, fieldset, details, summary, address, dl, dt, dd { display: block; }
center { display: block; text-align: center; }
h1 { display: block; font-size: 30px; font-weight: bold; margin: 18px 0 12px 0; }
h2 { display: block; font-size: 24px; font-weight: bold; margin: 16px 0 10px 0; }
h3 { display: block; font-size: 20px; font-weight: bold; margin: 14px 0 8px 0; }
h4 { display: block; font-size: 17px; font-weight: bold; margin: 12px 0 6px 0; }
h5 { display: block; font-size: 15px; font-weight: bold; margin: 10px 0 6px 0; }
h6 { display: block; font-size: 14px; font-weight: bold; margin: 10px 0 6px 0; }
p { display: block; margin: 0 0 12px 0; }
ul, ol { display: block; margin: 8px 0 12px 0; padding: 0 0 0 24px; }
li { display: list-item; margin: 3px 0; }
a { color: #2563eb; text-decoration: underline; }
strong, b { font-weight: bold; }
em, i { font-style: italic; }
code, kbd, samp { font-family: monospace; background-color: #f1f5f9; padding: 1px 4px; border-radius: 4px; font-size: 14px; }
pre { display: block; font-family: monospace; background-color: #f1f5f9; padding: 12px; border-radius: 6px; margin: 10px 0; font-size: 14px; }
blockquote { display: block; margin: 12px 0; padding: 8px 16px; border: 3px solid #cbd5e1; color: #475569; background-color: #f8fafc; }
hr { display: block; margin: 16px 0; height: 1px; background-color: #e2e8f0; }
table { display: block; margin: 10px 0; }
tr { display: flex; gap: 12px; }
td, th { display: block; padding: 4px 8px; }
th { font-weight: bold; }
button { display: inline; background-color: #e2e8f0; padding: 4px 10px; border-radius: 4px; }
"#;

pub fn parse_stylesheet(css: &str) -> Stylesheet {
    let cleaned = strip_comments(css);
    let mut rules = Vec::new();
    let bytes = cleaned.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }

        // Skip @-rules cleanly
        if bytes[i] == b'@' {
            let start = i;
            while i < bytes.len() && bytes[i] != b'{' && bytes[i] != b';' {
                i += 1;
            }
            let header = cleaned[start..i].to_ascii_lowercase();
            if i < bytes.len() && bytes[i] == b';' {
                i += 1;
                continue;
            }
            if i < bytes.len() && bytes[i] == b'{' {
                let block_start = i + 1;
                let mut depth = 1usize;
                i += 1;
                while i < bytes.len() && depth > 0 {
                    if bytes[i] == b'{' {
                        depth += 1;
                    } else if bytes[i] == b'}' {
                        depth -= 1;
                    }
                    i += 1;
                }
                let block_end = i.saturating_sub(1);
                // Allow basic @media screen / all blocks without max-width mobile overrides.
                if header.starts_with("@media")
                    && !header.contains("print")
                    && !header.contains("max-width")
                    && block_start < block_end
                {
                    let inner = parse_stylesheet(&cleaned[block_start..block_end]);
                    rules.extend(inner.rules);
                }
            }
            continue;
        }

        let sel_start = i;
        while i < bytes.len() && bytes[i] != b'{' {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let sel_str = cleaned[sel_start..i].trim();
        i += 1; // skip '{'

        let decl_start = i;
        let mut depth = 1usize;
        while i < bytes.len() && depth > 0 {
            if bytes[i] == b'{' {
                depth += 1;
            } else if bytes[i] == b'}' {
                depth -= 1;
            }
            i += 1;
        }
        let decl_end = i.saturating_sub(1);
        if decl_start > decl_end {
            continue;
        }
        let decl_str = &cleaned[decl_start..decl_end];

        let selectors: Vec<Selector> = sel_str
            .split(',')
            .filter_map(|s| parse_selector(s.trim()))
            .collect();
        let declarations = parse_declarations(decl_str);

        if !selectors.is_empty() && !declarations.is_empty() {
            rules.push(Rule {
                selectors,
                declarations,
            });
        }
    }

    Stylesheet { rules }
}

pub fn parse_declarations(input: &str) -> Vec<Declaration> {
    let mut out = Vec::new();
    for part in input.split(';') {
        let trimmed = part.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some((prop, val)) = trimmed.split_once(':') {
            let property = prop.trim().to_ascii_lowercase();
            let value = val
                .trim()
                .trim_end_matches("!important")
                .trim()
                .to_string();
            if !property.is_empty() && !value.is_empty() {
                out.push(Declaration { property, value });
            }
        }
    }
    out
}

fn parse_selector(raw: &str) -> Option<Selector> {
    if raw.is_empty() {
        return None;
    }
    // Tokenize combinators: whitespace (descendant) and '>' (direct child)
    let normalized = raw.replace('>', " > ").replace('+', " + ").replace('~', " ~ ");
    let mut parts = Vec::new();
    let mut direct_child = false;
    let mut unsupported_pseudo = false;

    for token in normalized.split_whitespace() {
        if token == ">" {
            direct_child = true;
            continue;
        }
        if token == "+" || token == "~" {
            // Unsupported sibling combinators: mark selector non-matching
            return None;
        }

        let (base, pseudo_bad) = strip_pseudos(token);
        if pseudo_bad {
            unsupported_pseudo = true;
        }
        let simple = parse_simple_selector(base);
        parts.push((simple, direct_child));
        direct_child = false;
    }

    if parts.is_empty() {
        None
    } else {
        Some(Selector {
            parts,
            unsupported_pseudo,
        })
    }
}

fn strip_pseudos(token: &str) -> (&str, bool) {
    // Strip attribute selectors [...] and pseudo-classes :...
    let base = token.split('[').next().unwrap_or(token);
    if let Some((before, pseudo)) = base.split_once(':') {
        let p = pseudo.to_ascii_lowercase();
        let bad = !(p == "link" || p == "visited" || p == "root");
        (before, bad)
    } else {
        (base, false)
    }
}

fn parse_simple_selector(token: &str) -> SimpleSelector {
    let mut sel = SimpleSelector::default();
    if token == "*" {
        sel.universal = true;
        return sel;
    }

    let mut cur = String::new();
    let mut mode = 't'; // 't' tag, '#' id, '.' class

    let flush = |mode: char, cur: &mut String, sel: &mut SimpleSelector| {
        if cur.is_empty() {
            return;
        }
        match mode {
            't' => sel.tag = Some(cur.to_ascii_lowercase()),
            '#' => sel.id = Some(cur.clone()),
            '.' => sel.classes.push(cur.clone()),
            _ => {}
        }
        cur.clear();
    };

    for ch in token.chars() {
        if ch == '#' || ch == '.' {
            flush(mode, &mut cur, &mut sel);
            mode = ch;
        } else {
            cur.push(ch);
        }
    }
    flush(mode, &mut cur, &mut sel);
    sel
}

fn strip_comments(css: &str) -> String {
    let mut out = String::with_capacity(css.len());
    let bytes = css.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(bytes.len());
        } else {
            let ch = css[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

fn cached_ua_stylesheet() -> &'static Stylesheet {
    static UA: OnceLock<Stylesheet> = OnceLock::new();
    UA.get_or_init(|| parse_stylesheet(USER_AGENT_CSS))
}

pub fn compute_styles(doc: &Document, author_stylesheets: &[Stylesheet]) -> StyledTree {
    let ua_sheet = cached_ua_stylesheet();
    let mut styles = vec![ComputedStyle::default(); doc.nodes.len()];
    style_subtree(doc, doc.root, &ComputedStyle::default(), ua_sheet, author_stylesheets, &mut styles);
    StyledTree { styles }
}

fn style_subtree(
    doc: &Document,
    node_id: NodeId,
    parent_style: &ComputedStyle,
    ua_sheet: &Stylesheet,
    author_sheets: &[Stylesheet],
    out: &mut [ComputedStyle],
) {
    let mut style = ComputedStyle::inherit_from(parent_style);

    if let NodeKind::Element(el) = &doc.nodes[node_id].kind {
        if el.tag == "pre" {
            style.preserve_whitespace = true;
        }

        // Gather matching rules: (origin, specificity, order, declarations)
        let mut matched: Vec<(u8, (u32, u32, u32), usize, &[Declaration])> = Vec::new();
        let mut order = 0usize;

        for rule in &ua_sheet.rules {
            if let Some(spec) = best_matching_specificity(doc, node_id, &rule.selectors) {
                matched.push((0, spec, order, &rule.declarations));
            }
            order += 1;
        }

        for sheet in author_sheets {
            for rule in &sheet.rules {
                if let Some(spec) = best_matching_specificity(doc, node_id, &rule.selectors) {
                    matched.push((1, spec, order, &rule.declarations));
                }
                order += 1;
            }
        }

        matched.sort_by_key(|&(origin, spec, ord, _)| (origin, spec, ord));

        let parent_font = parent_style.font_size;
        for (_, _, _, decls) in matched {
            for decl in decls {
                apply_declaration(&mut style, decl, parent_font);
            }
        }

        // Inline style="..." has highest precedence.
        if let Some(inline_css) = el.attr("style") {
            for decl in parse_declarations(inline_css) {
                apply_declaration(&mut style, &decl, parent_font);
            }
        }

        // HTML legacy attributes like bgcolor / align / width
        if let Some(bg) = el.attr("bgcolor") {
            if let Some(c) = parse_color(bg) {
                style.background = Some(c);
            }
        }
        if let Some(align) = el.attr("align") {
            match align.to_ascii_lowercase().as_str() {
                "center" => style.text_align = TextAlign::Center,
                "right" => style.text_align = TextAlign::Right,
                _ => {}
            }
        }
    }

    out[node_id] = style.clone();

    if style.display == Display::None {
        return;
    }

    for &child in &doc.nodes[node_id].children {
        style_subtree(doc, child, &style, ua_sheet, author_sheets, out);
    }
}

fn best_matching_specificity(
    doc: &Document,
    node_id: NodeId,
    selectors: &[Selector],
) -> Option<(u32, u32, u32)> {
    let mut best: Option<(u32, u32, u32)> = None;
    for sel in selectors {
        if !sel.unsupported_pseudo && selector_matches(doc, node_id, sel) {
            let spec = sel.specificity();
            best = Some(match best {
                Some(prev) => prev.max(spec),
                None => spec,
            });
        }
    }
    best
}

fn selector_matches(doc: &Document, node_id: NodeId, selector: &Selector) -> bool {
    if selector.parts.is_empty() {
        return false;
    }
    let last_idx = selector.parts.len() - 1;
    if !simple_matches(doc, node_id, &selector.parts[last_idx].0) {
        return false;
    }

    let mut cur_node = node_id;
    let mut idx = last_idx;
    while idx > 0 {
        let direct_child = selector.parts[idx].1;
        idx -= 1;
        let target = &selector.parts[idx].0;

        if direct_child {
            match doc.nodes[cur_node].parent {
                Some(p) if simple_matches(doc, p, target) => cur_node = p,
                _ => return false,
            }
        } else {
            let mut found = None;
            let mut walk = doc.nodes[cur_node].parent;
            while let Some(p) = walk {
                if simple_matches(doc, p, target) {
                    found = Some(p);
                    break;
                }
                walk = doc.nodes[p].parent;
            }
            match found {
                Some(p) => cur_node = p,
                None => return false,
            }
        }
    }
    true
}

fn simple_matches(doc: &Document, node_id: NodeId, simple: &SimpleSelector) -> bool {
    let Some(el): Option<&ElementData> = doc.nodes[node_id].as_element() else {
        return false;
    };
    if simple.universal {
        return true;
    }
    if let Some(tag) = &simple.tag {
        if el.tag != *tag {
            return false;
        }
    }
    if let Some(id) = &simple.id {
        if el.id() != Some(id.as_str()) {
            return false;
        }
    }
    for class in &simple.classes {
        if !el.has_class(class) {
            return false;
        }
    }
    simple.tag.is_some() || simple.id.is_some() || !simple.classes.is_empty()
}

fn apply_declaration(style: &mut ComputedStyle, decl: &Declaration, parent_font: f32) {
    let val = decl.value.trim();
    match decl.property.as_str() {
        "display" => match val.to_ascii_lowercase().as_str() {
            "none" => style.display = Display::None,
            "block" | "table" => style.display = Display::Block,
            "grid" | "inline-grid" => style.display = Display::Grid,
            "inline" | "inline-block" => style.display = Display::Inline,
            "flex" | "inline-flex" => style.display = Display::Flex,
            "list-item" => style.display = Display::ListItem,
            _ => {}
        },
        "color" => {
            if let Some(c) = parse_color(val) {
                style.color = c;
            }
        }
        "background-color" | "background" => {
            for tok in val.split_whitespace() {
                if let Some(c) = parse_color(tok) {
                    if c.a > 0 {
                        style.background = Some(c);
                    } else {
                        style.background = None;
                    }
                    break;
                }
            }
        }
        "font-size" => {
            if let Some(px) = parse_font_size(val, parent_font) {
                style.font_size = px.clamp(9.0, 72.0);
            }
        }
        "font-weight" => {
            let lower = val.to_ascii_lowercase();
            style.font_bold = lower == "bold"
                || lower == "bolder"
                || lower.parse::<u32>().map(|w| w >= 600).unwrap_or(false);
        }
        "font-style" => {
            let lower = val.to_ascii_lowercase();
            style.font_italic = lower == "italic" || lower == "oblique";
        }
        "font-family" => {
            let lower = val.to_ascii_lowercase();
            style.font_mono = lower.contains("mono")
                || lower.contains("consolas")
                || lower.contains("courier");
        }
        "text-decoration" | "text-decoration-line" => {
            let lower = val.to_ascii_lowercase();
            if lower.contains("underline") {
                style.underline = true;
            } else if lower.contains("none") {
                style.underline = false;
            }
        }
        "text-align" => match val.to_ascii_lowercase().as_str() {
            "center" => style.text_align = TextAlign::Center,
            "right" | "end" => style.text_align = TextAlign::Right,
            "left" | "start" => style.text_align = TextAlign::Left,
            _ => {}
        },
        "line-height" => {
            if let Ok(mult) = val.parse::<f32>() {
                style.line_height = mult.clamp(1.0, 3.0);
            } else if let Some(px) = parse_length(val, style.font_size) {
                style.line_height = (px / style.font_size.max(1.0)).clamp(1.0, 3.0);
            }
        }
        "margin" => {
            let (edges, auto_x) = parse_edge_shorthand(val, style.font_size);
            style.margin = edges;
            style.margin_auto_x = auto_x;
        }
        "margin-top" => {
            if let Some(v) = parse_length(val, style.font_size) {
                style.margin.top = v;
            }
        }
        "margin-right" => {
            if val.eq_ignore_ascii_case("auto") {
                style.margin_auto_x = true;
            } else if let Some(v) = parse_length(val, style.font_size) {
                style.margin.right = v;
            }
        }
        "margin-bottom" => {
            if let Some(v) = parse_length(val, style.font_size) {
                style.margin.bottom = v;
            }
        }
        "margin-left" => {
            if val.eq_ignore_ascii_case("auto") {
                style.margin_auto_x = true;
            } else if let Some(v) = parse_length(val, style.font_size) {
                style.margin.left = v;
            }
        }
        "padding" => {
            let (edges, _) = parse_edge_shorthand(val, style.font_size);
            style.padding = edges;
        }
        "padding-top" => {
            if let Some(v) = parse_length(val, style.font_size) {
                style.padding.top = v.max(0.0);
            }
        }
        "padding-right" => {
            if let Some(v) = parse_length(val, style.font_size) {
                style.padding.right = v.max(0.0);
            }
        }
        "padding-bottom" => {
            if let Some(v) = parse_length(val, style.font_size) {
                style.padding.bottom = v.max(0.0);
            }
        }
        "padding-left" => {
            if let Some(v) = parse_length(val, style.font_size) {
                style.padding.left = v.max(0.0);
            }
        }
        "border" => {
            for tok in val.split_whitespace() {
                if tok.eq_ignore_ascii_case("none") {
                    style.border_width = 0.0;
                    style.border_color = None;
                } else if let Some(w) = parse_length(tok, style.font_size) {
                    style.border_width = w.max(0.0);
                } else if let Some(c) = parse_color(tok) {
                    style.border_color = Some(c);
                }
            }
        }
        "border-width" => {
            if let Some(w) = parse_length(val, style.font_size) {
                style.border_width = w.max(0.0);
            }
        }
        "border-color" => {
            if let Some(c) = parse_color(val) {
                style.border_color = Some(c);
            }
        }
        "border-radius" => {
            if let Some(r) = parse_length(val.split_whitespace().next().unwrap_or(val), style.font_size) {
                style.border_radius = r.max(0.0);
            }
        }
        "width" => style.width = parse_dimension(val, style.font_size),
        "max-width" => style.max_width = parse_dimension(val, style.font_size),
        "height" => style.height = parse_dimension(val, style.font_size),
        "flex-direction" => match val.to_ascii_lowercase().as_str() {
            "column" | "column-reverse" => style.flex_direction = FlexDirection::Column,
            "row" | "row-reverse" => style.flex_direction = FlexDirection::Row,
            _ => {}
        },
        "flex-wrap" => {
            let lower = val.to_ascii_lowercase();
            style.flex_wrap = lower.starts_with("wrap");
        }
        "grid-template-columns" => {
            style.grid_template_columns = parse_grid_tracks(val, style.font_size);
        }
        "gap" | "column-gap" | "row-gap" => {
            if let Some(v) = parse_length(val.split_whitespace().next().unwrap_or(val), style.font_size) {
                style.gap = v.max(0.0);
            }
        }
        "white-space" => {
            let lower = val.to_ascii_lowercase();
            style.preserve_whitespace = lower.starts_with("pre");
        }
        _ => {}
    }
}

fn parse_edge_shorthand(val: &str, font_size: f32) -> (EdgeSizes, bool) {
    let parts: Vec<&str> = val.split_whitespace().collect();
    let mut auto_x = false;
    let parse_one = |s: &str, is_x: bool, auto_flag: &mut bool| -> f32 {
        if s.eq_ignore_ascii_case("auto") {
            if is_x {
                *auto_flag = true;
            }
            0.0
        } else {
            parse_length(s, font_size).unwrap_or(0.0)
        }
    };

    let edges = match parts.len() {
        1 => {
            let v = parse_one(parts[0], true, &mut auto_x);
            EdgeSizes {
                top: v,
                right: v,
                bottom: v,
                left: v,
            }
        }
        2 => {
            let tb = parse_one(parts[0], false, &mut auto_x);
            let lr = parse_one(parts[1], true, &mut auto_x);
            EdgeSizes {
                top: tb,
                right: lr,
                bottom: tb,
                left: lr,
            }
        }
        3 => {
            let t = parse_one(parts[0], false, &mut auto_x);
            let lr = parse_one(parts[1], true, &mut auto_x);
            let b = parse_one(parts[2], false, &mut auto_x);
            EdgeSizes {
                top: t,
                right: lr,
                bottom: b,
                left: lr,
            }
        }
        4 => {
            let t = parse_one(parts[0], false, &mut auto_x);
            let r = parse_one(parts[1], true, &mut auto_x);
            let b = parse_one(parts[2], false, &mut auto_x);
            let l = parse_one(parts[3], true, &mut auto_x);
            EdgeSizes {
                top: t,
                right: r,
                bottom: b,
                left: l,
            }
        }
        _ => EdgeSizes::default(),
    };
    (edges, auto_x)
}

fn parse_font_size(val: &str, parent_font: f32) -> Option<f32> {
    match val.to_ascii_lowercase().as_str() {
        "xx-small" => Some(10.0),
        "x-small" => Some(12.0),
        "small" => Some(13.5),
        "medium" => Some(16.0),
        "large" => Some(19.0),
        "x-large" => Some(24.0),
        "xx-large" => Some(32.0),
        _ => {
            if let Some(pct) = val.strip_suffix('%') {
                pct.trim().parse::<f32>().ok().map(|p| parent_font * p / 100.0)
            } else {
                parse_length(val, parent_font)
            }
        }
    }
}

pub fn parse_dimension(val: &str, font_size: f32) -> Option<Dimension> {
    let trimmed = val.trim().to_ascii_lowercase();
    if trimmed == "auto" {
        return Some(Dimension::Auto);
    }
    if let Some(pct) = trimmed.strip_suffix('%') {
        return pct.trim().parse::<f32>().ok().map(Dimension::Percent);
    }
    parse_length(&trimmed, font_size).map(Dimension::Px)
}

pub fn parse_length(val: &str, font_size: f32) -> Option<f32> {
    let s = val.trim().to_ascii_lowercase();
    if s == "0" {
        return Some(0.0);
    }
    if let Some(v) = s.strip_suffix("px") {
        return v.trim().parse::<f32>().ok();
    }
    if let Some(v) = s.strip_suffix("rem") {
        return v.trim().parse::<f32>().ok().map(|n| n * 16.0);
    }
    if let Some(v) = s.strip_suffix("em") {
        return v.trim().parse::<f32>().ok().map(|n| n * font_size);
    }
    if let Some(v) = s.strip_suffix("pt") {
        return v.trim().parse::<f32>().ok().map(|n| n * 1.333);
    }
    if let Some(v) = s.strip_suffix("vh") {
        return v.trim().parse::<f32>().ok().map(|n| n * 7.2);
    }
    if let Some(v) = s.strip_suffix("vw") {
        return v.trim().parse::<f32>().ok().map(|n| n * 12.0);
    }
    s.parse::<f32>().ok()
}

pub fn parse_color(val: &str) -> Option<Color> {
    let s = val.trim().to_ascii_lowercase();
    if let Some(hex) = s.strip_prefix('#') {
        return match hex.len() {
            3 => {
                let r = u8::from_str_radix(&hex[0..1], 16).ok()? * 17;
                let g = u8::from_str_radix(&hex[1..2], 16).ok()? * 17;
                let b = u8::from_str_radix(&hex[2..3], 16).ok()? * 17;
                Some(Color::rgb(r, g, b))
            }
            6 => {
                let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
                let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
                let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
                Some(Color::rgb(r, g, b))
            }
            8 => {
                let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
                let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
                let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
                let a = u8::from_str_radix(&hex[6..8], 16).ok()?;
                Some(Color::rgba(r, g, b, a))
            }
            _ => None,
        };
    }

    if let Some(inner) = s.strip_prefix("rgb(").and_then(|x| x.strip_suffix(')')) {
        let nums: Vec<u8> = inner
            .split([',', ' '])
            .filter(|t| !t.is_empty())
            .filter_map(|t| t.trim().parse::<f32>().ok().map(|n| n.clamp(0.0, 255.0) as u8))
            .collect();
        if nums.len() >= 3 {
            return Some(Color::rgb(nums[0], nums[1], nums[2]));
        }
    }

    if let Some(inner) = s.strip_prefix("rgba(").and_then(|x| x.strip_suffix(')')) {
        let nums: Vec<f32> = inner
            .split([',', ' ', '/'])
            .filter(|t| !t.is_empty())
            .filter_map(|t| t.trim().parse::<f32>().ok())
            .collect();
        if nums.len() >= 4 {
            let a = if nums[3] <= 1.0 {
                (nums[3].clamp(0.0, 1.0) * 255.0) as u8
            } else {
                nums[3].clamp(0.0, 255.0) as u8
            };
            return Some(Color::rgba(
                nums[0].clamp(0.0, 255.0) as u8,
                nums[1].clamp(0.0, 255.0) as u8,
                nums[2].clamp(0.0, 255.0) as u8,
                a,
            ));
        }
    }

    match s.as_str() {
        "transparent" => Some(Color::TRANSPARENT),
        "black" => Some(Color::rgb(0, 0, 0)),
        "white" => Some(Color::rgb(255, 255, 255)),
        "red" => Some(Color::rgb(220, 38, 38)),
        "green" => Some(Color::rgb(22, 163, 74)),
        "blue" => Some(Color::rgb(37, 99, 235)),
        "yellow" => Some(Color::rgb(234, 179, 8)),
        "orange" => Some(Color::rgb(249, 115, 22)),
        "purple" => Some(Color::rgb(147, 51, 234)),
        "rebeccapurple" => Some(Color::rgb(102, 51, 153)),
        "pink" => Some(Color::rgb(236, 72, 153)),
        "cyan" | "aqua" => Some(Color::rgb(6, 182, 212)),
        "teal" => Some(Color::rgb(13, 148, 136)),
        "navy" => Some(Color::rgb(30, 58, 138)),
        "gray" | "grey" => Some(Color::rgb(128, 128, 128)),
        "lightgray" | "lightgrey" => Some(Color::rgb(211, 211, 211)),
        "darkgray" | "darkgrey" => Some(Color::rgb(105, 105, 105)),
        "silver" => Some(Color::rgb(192, 192, 192)),
        "whitesmoke" => Some(Color::rgb(245, 245, 245)),
        "slategray" | "slategrey" => Some(Color::rgb(112, 128, 144)),
        "inherit" | "initial" => None,
        _ => None,
    }
}

fn parse_grid_tracks(raw: &str, font_size: f32) -> Vec<GridTrack> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("none") {
        return Vec::new();
    }
    let lower = trimmed.to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix("repeat(").and_then(|s| s.strip_suffix(')')) {
        if let Some((count_str, track_str)) = rest.split_once(',') {
            if let Ok(count) = count_str.trim().parse::<usize>() {
                let count = count.clamp(1, 24);
                let single = parse_single_grid_track(track_str.trim(), font_size);
                return vec![single; count];
            }
        }
    }
    lower
        .split_whitespace()
        .take(24)
        .map(|tok| parse_single_grid_track(tok, font_size))
        .collect()
}

fn parse_single_grid_track(tok: &str, font_size: f32) -> GridTrack {
    if let Some(fr_str) = tok.strip_suffix("fr") {
        if let Ok(v) = fr_str.trim().parse::<f32>() {
            if v > 0.0 {
                return GridTrack::Fr(v);
            }
        }
    }
    if let Some(px) = parse_length(tok, font_size) {
        if px > 0.0 {
            return GridTrack::Px(px);
        }
    }
    if tok.starts_with("minmax(") {
        return GridTrack::Fr(1.0);
    }
    GridTrack::Auto
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine_html::parse_html;

    #[test]
    fn cascades_specificity_and_inline_styles() {
        let html = r#"
            <html><body>
              <div id="hero" class="box" style="padding: 20px;">
                <p>Hello</p>
              </div>
            </body></html>
        "#;
        let doc = parse_html(html);
        let sheet = parse_stylesheet(
            r#"
            div { background-color: #111111; color: #ffffff; }
            .box { background-color: #222222; }
            #hero { background-color: #333333; margin: 0 auto; width: 600px; }
        "#,
        );
        let tree = compute_styles(&doc, &[sheet]);
        let div_id = doc.find_first_tag("div").unwrap();
        let div_style = tree.style(div_id);
        assert_eq!(div_style.background, Some(Color::rgb(0x33, 0x33, 0x33)));
        assert_eq!(div_style.padding.top, 20.0);
        assert!(div_style.margin_auto_x);

        let p_id = doc.find_first_tag("p").unwrap();
        assert_eq!(tree.style(p_id).color, Color::rgb(255, 255, 255));
    }
}
