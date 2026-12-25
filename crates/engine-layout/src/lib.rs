use engine_css::{
    Color, ComputedStyle, Dimension, Display, FlexDirection, GridTrack, StyledTree, TextAlign,
};
use engine_html::{Document, NodeId, NodeKind};
use taffy::prelude as tf;

#[derive(Debug, Clone, Copy, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x
            && px <= self.x + self.width
            && py >= self.y
            && py <= self.y + self.height
    }
}

#[derive(Debug, Clone)]
pub enum DisplayCommand {
    ShadowRect {
        rect: Rect,
        offset_x: f32,
        offset_y: f32,
        blur: f32,
        color: Color,
        radius: f32,
    },
    GradientRect {
        rect: Rect,
        from: Color,
        to: Color,
        vertical: bool,
        radius: f32,
    },
    SolidRect {
        rect: Rect,
        color: Color,
        radius: f32,
    },
    BorderRect {
        rect: Rect,
        color: Color,
        width: f32,
        radius: f32,
    },
    TextRun {
        rect: Rect,
        text: String,
        color: Color,
        font_size: f32,
        bold: bool,
        italic: bool,
        mono: bool,
        underline: bool,
        href: Option<String>,
    },
    ImageBox {
        rect: Rect,
        src: String,
        alt: String,
        href: Option<String>,
    },
    InputBox {
        rect: Rect,
        node_id: NodeId,
        input_type: String,
        name: String,
        placeholder: String,
        initial_value: String,
        form_action: String,
    },
    ButtonBox {
        rect: Rect,
        label: String,
        form_action: String,
    },
    HorizontalRule {
        rect: Rect,
        color: Color,
    },
}

#[derive(Debug, Clone)]
pub struct LayoutOutput {
    pub commands: Vec<DisplayCommand>,
    pub content_height: f32,
    pub page_bg: Color,
}

impl LayoutOutput {
    pub fn hit_test_link(&self, x: f32, y: f32) -> Option<&str> {
        for cmd in self.commands.iter().rev() {
            match cmd {
                DisplayCommand::TextRun {
                    rect,
                    href: Some(h),
                    ..
                } if rect.contains(x, y) => return Some(h.as_str()),
                DisplayCommand::ImageBox {
                    rect,
                    href: Some(h),
                    ..
                } if rect.contains(x, y) => return Some(h.as_str()),
                _ => {}
            }
        }
        None
    }
}

/// Compute layout and display commands for a styled DOM document at `viewport_width`.
pub fn layout_document(
    doc: &Document,
    styled: &StyledTree,
    viewport_width: f32,
) -> LayoutOutput {
    let body_id = doc.body();
    let body_style = styled.style(body_id);
    let page_bg = body_style.background.unwrap_or(Color::WHITE);

    let mut ctx = LayoutContext {
        doc,
        styled,
        commands: Vec::new(),
    };

    let total_height = ctx.layout_block(body_id, 0.0, 0.0, viewport_width.max(240.0), None);

    LayoutOutput {
        commands: ctx.commands,
        content_height: total_height.max(200.0),
        page_bg,
    }
}

struct InlineItem {
    text: String,
    color: Color,
    font_size: f32,
    bold: bool,
    italic: bool,
    mono: bool,
    underline: bool,
    line_height: f32,
    href: Option<String>,
    is_break: bool,
    image: Option<(String, String, f32, f32)>,
    input: Option<(NodeId, String, String, String, String, String, f32, f32)>,
    button: Option<(String, String, f32, f32)>,
}

struct LayoutContext<'a> {
    doc: &'a Document,
    styled: &'a StyledTree,
    commands: Vec<DisplayCommand>,
}

impl<'a> LayoutContext<'a> {
    fn layout_block(
        &mut self,
        node_id: NodeId,
        avail_x: f32,
        start_y: f32,
        avail_width: f32,
        list_marker: Option<String>,
    ) -> f32 {
        let style = self.styled.style(node_id).clone();
        if style.display == Display::None {
            return 0.0;
        }

        // Special handling for <hr>
        if let Some(el) = self.doc.get(node_id).as_element() {
            if el.tag == "hr" {
                let y = start_y + style.margin.top;
                let w = (avail_width - style.margin.left - style.margin.right).max(10.0);
                self.commands.push(DisplayCommand::HorizontalRule {
                    rect: Rect {
                        x: avail_x + style.margin.left,
                        y,
                        width: w,
                        height: 1.5,
                    },
                    color: style.background.unwrap_or(Color::rgb(203, 213, 225)),
                });
                return style.margin.top + 2.0 + style.margin.bottom;
            }
        }

        let horizontal_margins = style.margin.left + style.margin.right;
        let mut box_width = (avail_width - horizontal_margins).max(40.0);

        if let Some(w_dim) = style.width {
            if let Some(resolved) = resolve_dim(w_dim, avail_width) {
                box_width = resolved.min(avail_width).max(20.0);
            }
        }
        if let Some(max_dim) = style.max_width {
            if let Some(resolved) = resolve_dim(max_dim, avail_width) {
                box_width = box_width.min(resolved).max(20.0);
            }
        }

        let box_x = if style.margin_auto_x && box_width < avail_width {
            avail_x + (avail_width - box_width) * 0.5
        } else {
            avail_x + style.margin.left
        };
        let box_y = start_y + style.margin.top;

        let inner_x = box_x + style.border_width + style.padding.left;
        let inner_y = box_y + style.border_width + style.padding.top;
        let inner_width = (box_width
            - 2.0 * style.border_width
            - style.padding.left
            - style.padding.right)
            .max(20.0);

        // Reserve command slots for shadow, gradient/background & border so they paint underneath children (#95).
        let shadow_slot = if let Some(sh) = style.box_shadow {
            let idx = self.commands.len();
            self.commands.push(DisplayCommand::ShadowRect {
                rect: Rect::default(),
                offset_x: sh.offset_x,
                offset_y: sh.offset_y,
                blur: sh.blur,
                color: sh.color,
                radius: style.border_radius,
            });
            Some(idx)
        } else {
            None
        };

        let grad_slot = if let Some(gr) = style.background_gradient {
            let idx = self.commands.len();
            self.commands.push(DisplayCommand::GradientRect {
                rect: Rect::default(),
                from: gr.from,
                to: gr.to,
                vertical: gr.vertical,
                radius: style.border_radius,
            });
            Some(idx)
        } else {
            None
        };

        let bg_slot = if grad_slot.is_none() && style.background.is_some() {
            let idx = self.commands.len();
            self.commands.push(DisplayCommand::SolidRect {
                rect: Rect::default(),
                color: style.background.unwrap(),
                radius: style.border_radius,
            });
            Some(idx)
        } else {
            None
        };

        let border_slot = if style.border_width > 0.0 && style.border_color.is_some() {
            let idx = self.commands.len();
            self.commands.push(DisplayCommand::BorderRect {
                rect: Rect::default(),
                color: style.border_color.unwrap(),
                width: style.border_width,
                radius: style.border_radius,
            });
            Some(idx)
        } else {
            None
        };

        let mut cursor_y = inner_y;

        if style.display == Display::Grid
            || (style.display == Display::Flex && style.flex_direction == FlexDirection::Row)
        {
            cursor_y += self.layout_taffy_container(node_id, &style, inner_x, cursor_y, inner_width);
        } else {
            let mut inline_buf: Vec<InlineItem> = Vec::new();
            if let Some(marker) = list_marker {
                inline_buf.push(InlineItem {
                    text: marker,
                    color: style.color,
                    font_size: style.font_size,
                    bold: true,
                    italic: false,
                    mono: false,
                    underline: false,
                    line_height: style.line_height,
                    href: None,
                    is_break: false,
                    image: None,
                    input: None,
                    button: None,
                });
            }

            let is_ordered_list = self
                .doc
                .get(node_id)
                .as_element()
                .map(|e| e.tag == "ol")
                .unwrap_or(false);
            let mut list_index = 1usize;

            let children = self.doc.get(node_id).children.clone();
            for child_id in children {
                let child_style = self.styled.style(child_id);
                if child_style.display == Display::None {
                    continue;
                }

                let is_block_child = matches!(
                    self.doc.get(child_id).kind,
                    NodeKind::Element(_)
                        if matches!(
                            child_style.display,
                            Display::Block | Display::Flex | Display::Grid | Display::ListItem
                        )
                );

                if is_block_child {
                    if !inline_buf.is_empty() {
                        cursor_y += self.flush_inline_items(
                            &mut inline_buf,
                            inner_x,
                            cursor_y,
                            inner_width,
                            style.text_align,
                        );
                    }
                    let marker = if child_style.display == Display::ListItem {
                        let m = if is_ordered_list {
                            format!("{list_index}. ")
                        } else {
                            "• ".to_string()
                        };
                        list_index += 1;
                        Some(m)
                    } else {
                        None
                    };
                    cursor_y +=
                        self.layout_block(child_id, inner_x, cursor_y, inner_width, marker);
                } else {
                    self.collect_inline(child_id, &mut inline_buf);
                }
            }

            if !inline_buf.is_empty() {
                cursor_y += self.flush_inline_items(
                    &mut inline_buf,
                    inner_x,
                    cursor_y,
                    inner_width,
                    style.text_align,
                );
            }
        }

        let content_h = cursor_y - inner_y;
        let mut box_height =
            content_h + style.padding.top + style.padding.bottom + 2.0 * style.border_width;

        if let Some(h_dim) = style.height {
            if let Some(resolved) = resolve_dim(h_dim, 600.0) {
                box_height = box_height.max(resolved);
            }
        }

        let final_rect = Rect {
            x: box_x,
            y: box_y,
            width: box_width,
            height: box_height,
        };

        if let Some(idx) = shadow_slot {
            if let DisplayCommand::ShadowRect { rect, .. } = &mut self.commands[idx] {
                *rect = final_rect;
            }
        }
        if let Some(idx) = grad_slot {
            if let DisplayCommand::GradientRect { rect, .. } = &mut self.commands[idx] {
                *rect = final_rect;
            }
        }
        if let Some(idx) = bg_slot {
            if let DisplayCommand::SolidRect { rect, .. } = &mut self.commands[idx] {
                *rect = final_rect;
            }
        }
        if let Some(idx) = border_slot {
            if let DisplayCommand::BorderRect { rect, .. } = &mut self.commands[idx] {
                *rect = final_rect;
            }
        }

        style.margin.top + box_height + style.margin.bottom
    }

    /// Spec-compliant Flexbox & CSS Grid container layout powered by `taffy`.
    fn layout_taffy_container(
        &mut self,
        node_id: NodeId,
        container_style: &ComputedStyle,
        x: f32,
        y: f32,
        width: f32,
    ) -> f32 {
        let visible_children: Vec<NodeId> = self
            .doc
            .get(node_id)
            .children
            .iter()
            .copied()
            .filter(|&cid| {
                let s = self.styled.style(cid);
                if s.display == Display::None {
                    return false;
                }
                match &self.doc.get(cid).kind {
                    NodeKind::Text(t) => !t.trim().is_empty(),
                    _ => true,
                }
            })
            .collect();

        if visible_children.is_empty() {
            return 0.0;
        }

        let make_container_tf = || -> tf::Style {
            let mut s = tf::Style {
                size: tf::Size {
                    width: tf::length(width),
                    height: tf::auto(),
                },
                gap: tf::Size {
                    width: tf::length(container_style.gap),
                    height: tf::length(container_style.gap),
                },
                ..Default::default()
            };
            if container_style.display == Display::Grid {
                s.display = tf::Display::Grid;
                let tracks: Vec<tf::TrackSizingFunction> =
                    if !container_style.grid_template_columns.is_empty() {
                        container_style
                            .grid_template_columns
                            .iter()
                            .map(|t| match *t {
                                GridTrack::Fr(v) => tf::fr(v),
                                GridTrack::Px(px) => tf::length(px),
                                GridTrack::Auto => tf::auto(),
                            })
                            .collect()
                    } else {
                        vec![tf::fr(1.0_f32); visible_children.len().clamp(1, 4)]
                    };
                s.grid_template_columns = tracks;
            } else {
                s.display = tf::Display::Flex;
                s.flex_direction = tf::FlexDirection::Row;
                s.flex_wrap = if container_style.flex_wrap {
                    tf::FlexWrap::Wrap
                } else {
                    tf::FlexWrap::NoWrap
                };
            }
            s
        };

        let make_child_tf = |cid: NodeId, measured_h: Option<f32>| -> tf::Style {
            let cs = self.styled.style(cid);
            let w = match cs.width {
                Some(Dimension::Px(px)) => tf::length(px.max(20.0)),
                Some(Dimension::Percent(pct)) => tf::percent(pct / 100.0),
                _ => tf::auto(),
            };
            let h = match measured_h {
                Some(mh) => tf::length(mh.max(1.0)),
                None => tf::auto(),
            };
            tf::Style {
                size: tf::Size {
                    width: w,
                    height: h,
                },
                flex_grow: if container_style.display == Display::Flex && cs.width.is_none() {
                    1.0
                } else {
                    0.0
                },
                flex_shrink: 1.0,
                ..Default::default()
            }
        };

        // Pass 1: determine each child's track/flex width via taffy
        let mut tree: tf::TaffyTree<()> = tf::TaffyTree::new();
        let mut tf_children = Vec::with_capacity(visible_children.len());
        for &cid in &visible_children {
            if let Ok(leaf) = tree.new_leaf(make_child_tf(cid, None)) {
                tf_children.push(leaf);
            }
        }
        let Ok(root) = tree.new_with_children(make_container_tf(), &tf_children) else {
            return 0.0;
        };
        let avail = tf::Size {
            width: tf::AvailableSpace::Definite(width),
            height: tf::AvailableSpace::MaxContent,
        };
        let _ = tree.compute_layout(root, avail);

        // Measure each child's actual content height at its assigned taffy width
        let mut measured_heights = Vec::with_capacity(visible_children.len());
        for (idx, &cid) in visible_children.iter().enumerate() {
            let col_w = tree
                .layout(tf_children[idx])
                .map(|l| l.size.width)
                .unwrap_or(width)
                .max(40.0);
            let saved_len = self.commands.len();
            let h = self.layout_block(cid, 0.0, 0.0, col_w, None);
            self.commands.truncate(saved_len);
            measured_heights.push(h);
        }

        // Pass 2: re-run taffy with measured child heights so multi-row Grid & wrapped Flex never overlap
        let mut tree2: tf::TaffyTree<()> = tf::TaffyTree::new();
        let mut tf_children2 = Vec::with_capacity(visible_children.len());
        for (idx, &cid) in visible_children.iter().enumerate() {
            if let Ok(leaf) = tree2.new_leaf(make_child_tf(cid, Some(measured_heights[idx]))) {
                tf_children2.push(leaf);
            }
        }
        let Ok(root2) = tree2.new_with_children(make_container_tf(), &tf_children2) else {
            return 0.0;
        };
        let _ = tree2.compute_layout(root2, avail);

        let mut max_bottom = 0.0f32;
        for (idx, &cid) in visible_children.iter().enumerate() {
            if let Ok(lay) = tree2.layout(tf_children2[idx]) {
                let cx = x + lay.location.x;
                let cy = y + lay.location.y;
                let cw = lay.size.width.max(40.0);
                let h = self.layout_block(cid, cx, cy, cw, None);
                max_bottom = max_bottom.max(lay.location.y + h);
            }
        }
        if let Ok(root_lay) = tree2.layout(root2) {
            max_bottom.max(root_lay.size.height)
        } else {
            max_bottom
        }
    }

    fn collect_inline(&self, node_id: NodeId, out: &mut Vec<InlineItem>) {
        let style = self.styled.style(node_id);
        if style.display == Display::None {
            return;
        }

        match &self.doc.get(node_id).kind {
            NodeKind::Text(raw) => {
                if style.preserve_whitespace {
                    let href = self.doc.enclosing_link(node_id);
                    for (idx, line) in raw.split('\n').enumerate() {
                        if idx > 0 {
                            out.push(make_break(style));
                        }
                        if !line.is_empty() {
                            out.push(InlineItem {
                                text: line.to_string(),
                                color: style.color,
                                font_size: style.font_size,
                                bold: style.font_bold,
                                italic: style.font_italic,
                                mono: style.font_mono,
                                underline: style.underline,
                                line_height: style.line_height,
                                href: href.clone(),
                                is_break: false,
                                image: None,
                                input: None,
                                button: None,
                            });
                        }
                    }
                } else {
                    let collapsed = collapse_whitespace(raw);
                    if !collapsed.is_empty() {
                        let href = self.doc.enclosing_link(node_id);
                        out.push(InlineItem {
                            text: collapsed,
                            color: style.color,
                            font_size: style.font_size,
                            bold: style.font_bold,
                            italic: style.font_italic,
                            mono: style.font_mono,
                            underline: style.underline,
                            line_height: style.line_height,
                            href,
                            is_break: false,
                            image: None,
                            input: None,
                            button: None,
                        });
                    }
                }
            }
            NodeKind::Element(el) => {
                if el.tag == "br" {
                    out.push(make_break(style));
                    return;
                }
                if el.tag == "svg" {
                    // #96 Inline `<svg>` Element Rendering via unified `data:image/svg+xml;utf8,...` pipeline
                    let w = el
                        .attr("width")
                        .and_then(|v| v.trim_end_matches("px").parse::<f32>().ok())
                        .unwrap_or(64.0)
                        .clamp(16.0, 512.0);
                    let h = el
                        .attr("height")
                        .and_then(|v| v.trim_end_matches("px").parse::<f32>().ok())
                        .unwrap_or(64.0)
                        .clamp(16.0, 512.0);
                    let xml = self.doc.serialize_subtree_xml(node_id);
                    let data_src = format!("data:image/svg+xml;utf8,{xml}");
                    let href = self.doc.enclosing_link(node_id);
                    out.push(InlineItem {
                        text: String::new(),
                        color: style.color,
                        font_size: style.font_size,
                        bold: false,
                        italic: false,
                        mono: false,
                        underline: false,
                        line_height: style.line_height,
                        href,
                        is_break: false,
                        image: Some((data_src, "SVG".to_string(), w, h)),
                        input: None,
                        button: None,
                    });
                    return;
                }
                if el.tag == "img" {
                    let src = el.src().unwrap_or("").to_string();
                    let alt = el.alt().unwrap_or("").to_string();
                    let w = el
                        .attr("width")
                        .and_then(|v| v.trim_end_matches("px").parse::<f32>().ok())
                        .unwrap_or(240.0)
                        .clamp(16.0, 720.0);
                    let h = el
                        .attr("height")
                        .and_then(|v| v.trim_end_matches("px").parse::<f32>().ok())
                        .unwrap_or(140.0)
                        .clamp(16.0, 540.0);
                    let href = self.doc.enclosing_link(node_id);
                    out.push(InlineItem {
                        text: String::new(),
                        color: style.color,
                        font_size: style.font_size,
                        bold: false,
                        italic: false,
                        mono: false,
                        underline: false,
                        line_height: style.line_height,
                        href,
                        is_break: false,
                        image: Some((src, alt, w, h)),
                        input: None,
                        button: None,
                    });
                    return;
                }
                if el.tag == "input" {
                    let input_type = el
                        .attr("type")
                        .unwrap_or("text")
                        .to_ascii_lowercase();
                    if input_type == "hidden" {
                        return;
                    }
                    let form_action = self.enclosing_form_action(node_id);
                    if input_type == "submit" || input_type == "button" {
                        let label = el
                            .attr("value")
                            .filter(|v| !v.trim().is_empty())
                            .unwrap_or("Submit")
                            .to_string();
                        let w = (estimate_text_width(&label, 14.0, false, false) + 28.0).clamp(74.0, 260.0);
                        out.push(InlineItem {
                            text: String::new(),
                            color: style.color,
                            font_size: 14.0,
                            bold: false,
                            italic: false,
                            mono: false,
                            underline: false,
                            line_height: 1.4,
                            href: None,
                            is_break: false,
                            image: None,
                            input: None,
                            button: Some((label, form_action, w, 34.0)),
                        });
                    } else {
                        let name = el.attr("name").unwrap_or("q").to_string();
                        let placeholder = el
                            .attr("placeholder")
                            .or_else(|| el.attr("title"))
                            .or_else(|| el.attr("aria-label"))
                            .unwrap_or("")
                            .to_string();
                        let value = el.attr("value").unwrap_or("").to_string();
                        out.push(InlineItem {
                            text: String::new(),
                            color: style.color,
                            font_size: 14.0,
                            bold: false,
                            italic: false,
                            mono: false,
                            underline: false,
                            line_height: 1.4,
                            href: None,
                            is_break: false,
                            image: None,
                            input: Some((node_id, input_type, name, placeholder, value, form_action, 380.0, 36.0)),
                            button: None,
                        });
                    }
                    return;
                }
                if el.tag == "button" {
                    let label = self.doc.text_content(node_id).trim().to_string();
                    let label = if label.is_empty() { "Button".to_string() } else { label };
                    let form_action = self.enclosing_form_action(node_id);
                    let w = (estimate_text_width(&label, 14.0, false, false) + 28.0).clamp(74.0, 260.0);
                    out.push(InlineItem {
                        text: String::new(),
                        color: style.color,
                        font_size: 14.0,
                        bold: false,
                        italic: false,
                        mono: false,
                        underline: false,
                        line_height: 1.4,
                        href: None,
                        is_break: false,
                        image: None,
                        input: None,
                        button: Some((label, form_action, w, 34.0)),
                    });
                    return;
                }
                for &child in &self.doc.get(node_id).children {
                    self.collect_inline(child, out);
                }
                // Add a small separator space after inline links so adjacent <a> tags don't glue together
                if el.tag == "a" {
                    if let Some(last) = out.last_mut() {
                        if !last.text.ends_with(' ') && !last.text.is_empty() {
                            last.text.push(' ');
                        }
                    }
                }
            }
            NodeKind::Document => {}
        }
    }

    fn flush_inline_items(
        &mut self,
        items: &mut Vec<InlineItem>,
        x: f32,
        start_y: f32,
        max_width: f32,
        align: TextAlign,
    ) -> f32 {
        // Split inline items into wrapped lines of DisplayCommands.
        struct Line {
            cmds: Vec<DisplayCommand>,
            width: f32,
            height: f32,
        }

        let mut lines: Vec<Line> = Vec::new();
        let mut cur_cmds: Vec<DisplayCommand> = Vec::new();
        let mut cur_x = 0.0f32;
        let mut cur_h = 0.0f32;

        let commit_line =
            |lines: &mut Vec<Line>, cur_cmds: &mut Vec<DisplayCommand>, cur_x: &mut f32, cur_h: &mut f32| {
                if !cur_cmds.is_empty() || *cur_h > 0.0 {
                    lines.push(Line {
                        cmds: std::mem::take(cur_cmds),
                        width: *cur_x,
                        height: cur_h.max(18.0),
                    });
                    *cur_x = 0.0;
                    *cur_h = 0.0;
                }
            };

        for item in items.drain(..) {
            if item.is_break {
                cur_h = cur_h.max(item.font_size * item.line_height);
                commit_line(&mut lines, &mut cur_cmds, &mut cur_x, &mut cur_h);
                continue;
            }

            if let Some((src, alt, img_w, img_h)) = item.image {
                let clamped_w = img_w.min(max_width);
                let scale = clamped_w / img_w.max(1.0);
                let clamped_h = img_h * scale;
                if cur_x > 0.0 && cur_x + clamped_w > max_width {
                    commit_line(&mut lines, &mut cur_cmds, &mut cur_x, &mut cur_h);
                }
                cur_cmds.push(DisplayCommand::ImageBox {
                    rect: Rect {
                        x: cur_x,
                        y: 0.0,
                        width: clamped_w,
                        height: clamped_h,
                    },
                    src,
                    alt,
                    href: item.href,
                });
                cur_x += clamped_w + 6.0;
                cur_h = cur_h.max(clamped_h + 4.0);
                continue;
            }

            if let Some((node_id, input_type, name, placeholder, initial_value, form_action, w, h)) = item.input {
                let clamped_w = w.min((max_width - 12.0).max(120.0));
                if cur_x > 0.0 && cur_x + clamped_w > max_width {
                    commit_line(&mut lines, &mut cur_cmds, &mut cur_x, &mut cur_h);
                }
                cur_cmds.push(DisplayCommand::InputBox {
                    rect: Rect {
                        x: cur_x,
                        y: 0.0,
                        width: clamped_w,
                        height: h,
                    },
                    node_id,
                    input_type,
                    name,
                    placeholder,
                    initial_value,
                    form_action,
                });
                cur_x += clamped_w + 8.0;
                cur_h = cur_h.max(h + 8.0);
                continue;
            }

            if let Some((label, form_action, w, h)) = item.button {
                let clamped_w = w.min(max_width);
                if cur_x > 0.0 && cur_x + clamped_w > max_width {
                    commit_line(&mut lines, &mut cur_cmds, &mut cur_x, &mut cur_h);
                }
                cur_cmds.push(DisplayCommand::ButtonBox {
                    rect: Rect {
                        x: cur_x,
                        y: 0.0,
                        width: clamped_w,
                        height: h,
                    },
                    label,
                    form_action,
                });
                cur_x += clamped_w + 8.0;
                cur_h = cur_h.max(h + 8.0);
                continue;
            }

            // Word-wrap text into runs
            let line_h = item.font_size * item.line_height;
            let words = split_keeping_spaces(&item.text);
            let mut run_text = String::new();
            let mut run_start_x = cur_x;

            let flush_run = |run_text: &mut String,
                             run_start_x: f32,
                             run_end_x: f32,
                             cur_cmds: &mut Vec<DisplayCommand>,
                             item: &InlineItem,
                             line_h: f32| {
                if run_text.is_empty() {
                    return;
                }
                cur_cmds.push(DisplayCommand::TextRun {
                    rect: Rect {
                        x: run_start_x,
                        y: 0.0,
                        width: (run_end_x - run_start_x).max(4.0),
                        height: line_h,
                    },
                    text: std::mem::take(run_text),
                    color: item.color,
                    font_size: item.font_size,
                    bold: item.bold,
                    italic: item.italic,
                    mono: item.mono,
                    underline: item.underline,
                    href: item.href.clone(),
                });
            };

            for word in words {
                if cur_x == 0.0 && word == " " && run_text.is_empty() {
                    continue;
                }
                let word_w = estimate_text_width(word, item.font_size, item.bold, item.mono);
                if cur_x > 0.0 && cur_x + word_w > max_width && word != " " {
                    flush_run(&mut run_text, run_start_x, cur_x, &mut cur_cmds, &item, line_h);
                    cur_h = cur_h.max(line_h);
                    commit_line(&mut lines, &mut cur_cmds, &mut cur_x, &mut cur_h);
                    run_start_x = 0.0;
                }
                run_text.push_str(word);
                cur_x += word_w;
                cur_h = cur_h.max(line_h);
            }

            flush_run(&mut run_text, run_start_x, cur_x, &mut cur_cmds, &item, line_h);
        }

        commit_line(&mut lines, &mut cur_cmds, &mut cur_x, &mut cur_h);

        let mut y = start_y;
        for line in lines {
            let offset_x = match align {
                TextAlign::Left => x,
                TextAlign::Center => x + ((max_width - line.width).max(0.0)) * 0.5,
                TextAlign::Right => x + (max_width - line.width).max(0.0),
            };
            for mut cmd in line.cmds {
                match &mut cmd {
                    DisplayCommand::TextRun { rect, .. } => {
                        rect.x += offset_x;
                        rect.y = y;
                    }
                    DisplayCommand::ImageBox { rect, .. } => {
                        rect.x += offset_x;
                        rect.y = y;
                    }
                    DisplayCommand::InputBox { rect, .. } => {
                        rect.x += offset_x;
                        rect.y = y + 2.0;
                    }
                    DisplayCommand::ButtonBox { rect, .. } => {
                        rect.x += offset_x;
                        rect.y = y + 3.0;
                    }
                    _ => {}
                }
                self.commands.push(cmd);
            }
            y += line.height;
        }

        y - start_y
    }

    fn enclosing_form_action(&self, mut node_id: NodeId) -> String {
        while let Some(parent) = self.doc.get(node_id).parent {
            if let Some(el) = self.doc.get(parent).as_element() {
                if el.tag == "form" {
                    return el.attr("action").unwrap_or("").to_string();
                }
            }
            node_id = parent;
        }
        String::new()
    }
}

fn make_break(style: &ComputedStyle) -> InlineItem {
    InlineItem {
        text: String::new(),
        color: style.color,
        font_size: style.font_size,
        bold: false,
        italic: false,
        mono: false,
        underline: false,
        line_height: style.line_height,
        href: None,
        is_break: true,
        image: None,
        input: None,
        button: None,
    }
}

fn resolve_dim(dim: Dimension, container: f32) -> Option<f32> {
    match dim {
        Dimension::Px(v) => Some(v),
        Dimension::Percent(p) => Some(container * (p / 100.0)),
        Dimension::Auto => None,
    }
}

fn collapse_whitespace(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut prev_ws = false;
    for ch in s.chars() {
        if ch.is_whitespace() {
            if !prev_ws {
                out.push(' ');
                prev_ws = true;
            }
        } else {
            out.push(ch);
            prev_ws = false;
        }
    }
    out
}

fn split_keeping_spaces(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    for (idx, ch) in s.char_indices() {
        if ch == ' ' {
            if idx > start {
                out.push(&s[start..idx]);
            }
            out.push(" ");
            start = idx + 1;
        }
    }
    if start < s.len() {
        out.push(&s[start..]);
    }
    out
}

/// Fast proportional width heuristic tuned for egui's default sans/mono fonts.
fn estimate_text_width(text: &str, font_size: f32, bold: bool, mono: bool) -> f32 {
    if mono {
        return text.chars().count() as f32 * font_size * 0.60;
    }
    let scale = if bold { 1.06 } else { 1.0 };
    let mut sum = 0.0f32;
    for ch in text.chars() {
        let factor = match ch {
            ' ' => 0.28,
            'i' | 'l' | 'I' | '!' | '.' | ',' | ':' | ';' | '|' | '\'' => 0.28,
            'f' | 'j' | 'r' | 't' | '(' | ')' | '[' | ']' | '-' => 0.36,
            'm' | 'w' | 'M' | 'W' => 0.80,
            'A'..='Z' => 0.64,
            _ => 0.53,
        };
        sum += factor * font_size * scale;
    }
    sum
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine_css::{compute_styles, parse_stylesheet};
    use engine_html::parse_html;

    #[test]
    fn lays_out_centered_box_and_clickable_link() {
        let html = r#"
            <html><body>
              <div style="width: 400px; margin: 20px auto; padding: 16px;">
                <h1>Example</h1>
                <p>Click <a href="https://example.org">here</a> now.</p>
              </div>
            </body></html>
        "#;
        let doc = parse_html(html);
        let styled = compute_styles(&doc, &[parse_stylesheet("")]);
        let layout = layout_document(&doc, &styled, 1000.0);
        assert!(layout.content_height > 60.0);
        let link_cmd = layout.commands.iter().find(|c| {
            matches!(c, DisplayCommand::TextRun { href: Some(h), .. } if h == "https://example.org")
        });
        assert!(link_cmd.is_some());
    }

    #[test]
    fn lays_out_css_grid_columns_via_taffy() {
        let html = r#"
            <html><body>
              <div style="display: grid; grid-template-columns: repeat(2, 1fr); gap: 20px; width: 600px;">
                <div>LeftCol</div>
                <div>RightCol</div>
              </div>
            </body></html>
        "#;
        let doc = parse_html(html);
        let styled = compute_styles(&doc, &[parse_stylesheet("")]);
        let layout = layout_document(&doc, &styled, 800.0);
        let left = layout.commands.iter().find_map(|c| match c {
            DisplayCommand::TextRun { rect, text, .. } if text.contains("LeftCol") => Some(*rect),
            _ => None,
        });
        let right = layout.commands.iter().find_map(|c| match c {
            DisplayCommand::TextRun { rect, text, .. } if text.contains("RightCol") => Some(*rect),
            _ => None,
        });
        let (l, r) = (left.expect("LeftCol"), right.expect("RightCol"));
        assert!(r.x > l.x + 200.0, "RightCol should sit in column 2 (l.x={}, r.x={})", l.x, r.x);
    }
}
