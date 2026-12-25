use base64::Engine as _;
use egui::{
    Color32, ColorImage, CornerRadius, CursorIcon, FontFamily, FontId, Key, Pos2,
    Rect as EguiRect, Sense, Stroke, StrokeKind, TextEdit, TextureHandle, TextureOptions, Ui, Vec2,
};
use engine_css::Color;
use engine_layout::{DisplayCommand, LayoutOutput, Rect};
use std::collections::HashMap;

#[derive(Debug, Default)]
pub struct RenderInteraction {
    pub clicked_link: Option<String>,
    pub middle_clicked_link: Option<String>,
    pub ctrl_clicked_link: Option<String>,
    pub split_clicked_link: Option<String>,
    pub hovered_link: Option<String>,
    pub form_submit: Option<String>,
}

pub fn to_color32(c: Color) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r, c.g, c.b, c.a)
}

fn to_egui_rect(r: Rect, origin: Pos2) -> EguiRect {
    EguiRect::from_min_size(
        Pos2::new(origin.x + r.x, origin.y + r.y),
        Vec2::new(r.width, r.height),
    )
}

/// #96 Decode inline `data:image/...;base64,...` and `data:image/svg+xml;utf8,...` URIs.
pub fn decode_data_uri_image(src: &str) -> Option<ColorImage> {
    let rest = src.strip_prefix("data:")?;
    let (meta, payload) = rest.split_once(',')?;
    if meta.to_ascii_lowercase().contains(";base64") {
        let cleaned: String = payload.chars().filter(|c| !c.is_whitespace()).collect();
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(cleaned.as_bytes())
            .ok()?;
        decode_image_to_color_image(&bytes)
    } else if meta.to_ascii_lowercase().contains("svg") {
        decode_svg_to_color_image(payload.as_bytes())
    } else {
        None
    }
}

/// #97 Optional `cosmic-text` font shaping helper (enabled with `--features cosmic-text`).
#[cfg(feature = "cosmic-text")]
pub fn shape_text_width_cosmic(text: &str, font_size: f32) -> f32 {
    let mut font_system = cosmic_text::FontSystem::new();
    let metrics = cosmic_text::Metrics::new(font_size, font_size * 1.4);
    let mut buffer = cosmic_text::Buffer::new(&mut font_system, metrics);
    buffer.set_text(&mut font_system, text, cosmic_text::Attrs::new(), cosmic_text::Shaping::Advanced);
    buffer.shape_until_scroll(&mut font_system, false);
    buffer
        .layout_runs()
        .map(|r| r.line_w)
        .fold(0.0_f32, f32::max)
}

#[cfg(not(feature = "cosmic-text"))]
pub fn shape_text_width_cosmic(text: &str, font_size: f32) -> f32 {
    text.chars().count() as f32 * font_size * 0.54
}

/// Decode raw image bytes (PNG/JPEG/WebP/GIF/ICO/BMP/SVG) into an egui ColorImage on a worker thread.
pub fn decode_image_to_color_image(bytes: &[u8]) -> Option<ColorImage> {
    if is_svg_bytes(bytes) {
        if let Some(svg_img) = decode_svg_to_color_image(bytes) {
            return Some(svg_img);
        }
    }
    if let Ok(img) = image::load_from_memory(bytes) {
        let rgba = img.to_rgba8();
        let size = [rgba.width() as usize, rgba.height() as usize];
        return Some(ColorImage::from_rgba_unmultiplied(size, rgba.as_raw()));
    }
    decode_svg_to_color_image(bytes)
}

fn is_svg_bytes(bytes: &[u8]) -> bool {
    let head = std::str::from_utf8(&bytes[..bytes.len().min(256)]).unwrap_or("");
    let trimmed = head.trim_start();
    trimmed.starts_with("<svg") || (trimmed.starts_with("<?xml") && trimmed.contains("<svg"))
}

/// Pure-Rust SVG rasterizer powered by `resvg`/`usvg` (clamped safely to 1024px max dimension).
pub fn decode_svg_to_color_image(bytes: &[u8]) -> Option<ColorImage> {
    let opts = resvg::usvg::Options::default();
    let tree = resvg::usvg::Tree::from_data(bytes, &opts).ok()?;
    let size = tree.size();
    let raw_w = size.width().max(1.0);
    let raw_h = size.height().max(1.0);
    let scale = (1024.0 / raw_w.max(raw_h)).min(1.0);
    let w = (raw_w * scale).round().max(1.0) as u32;
    let h = (raw_h * scale).round().max(1.0) as u32;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(w, h)?;
    let transform = resvg::tiny_skia::Transform::from_scale(scale, scale);
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    Some(ColorImage::from_rgba_premultiplied(
        [w as usize, h as usize],
        pixmap.data(),
    ))
}

/// Paint a laid-out web page with interactive links, inputs, and buttons.
pub fn paint_page(
    ui: &mut Ui,
    layout: &LayoutOutput,
    textures: &HashMap<String, TextureHandle>,
    form_values: &mut HashMap<usize, String>,
    viewport_width: f32,
) -> RenderInteraction {
    let desired_size = Vec2::new(
        viewport_width.max(200.0),
        layout.content_height.max(ui.available_height()),
    );
    let (response, painter) = ui.allocate_painter(desired_size, Sense::click());
    let origin = response.rect.min;
    let clip = painter.clip_rect();

    painter.rect_filled(response.rect, CornerRadius::ZERO, to_color32(layout.page_bg));

    let pointer_local = response.hover_pos().map(|p| (p.x - origin.x, p.y - origin.y));
    let hovered_link =
        pointer_local.and_then(|(x, y)| layout.hit_test_link(x, y).map(str::to_string));

    if hovered_link.is_some() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    let mut form_submit: Option<String> = None;

    // Collect input boxes by form_action so pressing Submit/Enter serializes all fields in that form.
    let mut form_fields: HashMap<String, Vec<(usize, String)>> = HashMap::new();
    for cmd in &layout.commands {
        if let DisplayCommand::InputBox {
            node_id,
            name,
            initial_value,
            form_action,
            ..
        } = cmd
        {
            form_values
                .entry(*node_id)
                .or_insert_with(|| initial_value.clone());
            form_fields
                .entry(form_action.clone())
                .or_default()
                .push((*node_id, name.clone()));
        }
    }

    for cmd in &layout.commands {
        match cmd {
            DisplayCommand::ShadowRect {
                rect,
                offset_x,
                offset_y,
                blur,
                color,
                radius,
            } => {
                let base = to_egui_rect(*rect, origin);
                if !base.expand(*blur + 24.0).intersects(clip) {
                    continue;
                }
                let layers = 3usize;
                for l in 0..layers {
                    let spread = (*blur * 0.35) * ((l + 1) as f32 / layers as f32);
                    let sr = base
                        .translate(Vec2::new(*offset_x, *offset_y))
                        .expand(spread);
                    let alpha = ((color.a as f32) * (0.35 / (l + 1) as f32)).clamp(8.0, 90.0) as u8;
                    painter.rect_filled(
                        sr,
                        CornerRadius::same((*radius + spread).clamp(0.0, 255.0) as u8),
                        Color32::from_rgba_unmultiplied(color.r, color.g, color.b, alpha),
                    );
                }
            }
            DisplayCommand::GradientRect {
                rect,
                from,
                to,
                vertical,
                radius: _,
            } => {
                let r = to_egui_rect(*rect, origin);
                if !r.intersects(clip) {
                    continue;
                }
                let c0 = to_color32(*from);
                let c1 = to_color32(*to);
                let mut mesh = egui::Mesh::default();
                let (tl, tr, br, bl) = if *vertical {
                    (c0, c0, c1, c1)
                } else {
                    (c0, c1, c1, c0)
                };
                mesh.colored_vertex(r.left_top(), tl);
                mesh.colored_vertex(r.right_top(), tr);
                mesh.colored_vertex(r.right_bottom(), br);
                mesh.colored_vertex(r.left_bottom(), bl);
                mesh.add_triangle(0, 1, 2);
                mesh.add_triangle(0, 2, 3);
                painter.add(egui::Shape::mesh(mesh));
            }
            DisplayCommand::SolidRect { rect, color, radius } => {
                let r = to_egui_rect(*rect, origin);
                if !r.intersects(clip) {
                    continue;
                }
                painter.rect_filled(
                    r,
                    CornerRadius::same((*radius).clamp(0.0, 255.0) as u8),
                    to_color32(*color),
                );
            }
            DisplayCommand::BorderRect {
                rect,
                color,
                width,
                radius,
            } => {
                let r = to_egui_rect(*rect, origin);
                if !r.intersects(clip) {
                    continue;
                }
                painter.rect_stroke(
                    r,
                    CornerRadius::same((*radius).clamp(0.0, 255.0) as u8),
                    Stroke::new(*width, to_color32(*color)),
                    StrokeKind::Inside,
                );
            }
            DisplayCommand::HorizontalRule { rect, color } => {
                let r = to_egui_rect(*rect, origin);
                if !r.intersects(clip) {
                    continue;
                }
                painter.rect_filled(r, CornerRadius::ZERO, to_color32(*color));
            }
            DisplayCommand::TextRun {
                rect,
                text,
                color,
                font_size,
                bold,
                italic: _,
                mono,
                underline,
                href,
            } => {
                let r = to_egui_rect(*rect, origin);
                if !r.intersects(clip) {
                    continue;
                }
                let family = if *mono {
                    FontFamily::Monospace
                } else {
                    FontFamily::Proportional
                };
                let font_id = FontId::new(*font_size, family);
                let is_hovered = href.is_some()
                    && pointer_local
                        .map(|(px, py)| rect.contains(px, py))
                        .unwrap_or(false);

                let paint_color = if is_hovered {
                    Color32::from_rgb(59, 130, 246)
                } else {
                    to_color32(*color)
                };

                let text_pos = Pos2::new(r.min.x, r.min.y + 1.0);
                painter.text(
                    text_pos,
                    egui::Align2::LEFT_TOP,
                    text,
                    font_id.clone(),
                    paint_color,
                );

                if *bold {
                    painter.text(
                        Pos2::new(text_pos.x + 0.55, text_pos.y),
                        egui::Align2::LEFT_TOP,
                        text,
                        font_id,
                        paint_color,
                    );
                }

                if *underline || is_hovered {
                    let y = r.min.y + font_size + 2.0;
                    painter.line_segment(
                        [Pos2::new(r.min.x, y), Pos2::new(r.max.x, y)],
                        Stroke::new(1.0_f32, paint_color),
                    );
                }
            }
            DisplayCommand::ImageBox { rect, src, alt, .. } => {
                let r = to_egui_rect(*rect, origin);
                if !r.intersects(clip) {
                    continue;
                }
                if let Some(tex) = textures.get(src) {
                    painter.image(
                        tex.id(),
                        r,
                        EguiRect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                        Color32::WHITE,
                    );
                } else if src.starts_with("data:image/") {
                    // #96 Inline `data:` Image & `<svg>` rasterization via `resvg` / `image`
                    let cache_id = ui.id().with(("inline_data_img", src));
                    let tex_opt: Option<TextureHandle> = ui.ctx().data_mut(|d| {
                        if let Some(h) = d.get_temp::<TextureHandle>(cache_id) {
                            return Some(h);
                        }
                        let img = decode_data_uri_image(src)?;
                        let h = ui.ctx().load_texture(
                            format!("data-img-{cache_id:?}"),
                            img,
                            TextureOptions::LINEAR,
                        );
                        d.insert_temp(cache_id, h.clone());
                        Some(h)
                    });
                    if let Some(tex) = tex_opt {
                        painter.image(
                            tex.id(),
                            r,
                            EguiRect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                            Color32::WHITE,
                        );
                    }
                } else {
                    painter.rect_filled(r, CornerRadius::same(6), Color32::from_rgb(241, 245, 249));
                    painter.rect_stroke(
                        r,
                        CornerRadius::same(6),
                        Stroke::new(1.0_f32, Color32::from_rgb(203, 213, 225)),
                        StrokeKind::Inside,
                    );
                    let label = if alt.is_empty() { "Image" } else { alt.as_str() };
                    painter.text(
                        r.center(),
                        egui::Align2::CENTER_CENTER,
                        label,
                        FontId::proportional(12.0),
                        Color32::from_rgb(100, 116, 139),
                    );
                }
            }
            DisplayCommand::InputBox {
                rect,
                node_id,
                input_type,
                placeholder,
                form_action,
                ..
            } => {
                let r = to_egui_rect(*rect, origin);
                if !r.intersects(clip) {
                    continue;
                }
                painter.rect_filled(r, CornerRadius::same(18), Color32::WHITE);
                painter.rect_stroke(
                    r,
                    CornerRadius::same(18),
                    Stroke::new(1.2_f32, Color32::from_rgb(203, 213, 225)),
                    StrokeKind::Inside,
                );
                let inner = r.shrink2(Vec2::new(12.0, 6.0));
                let val = form_values.entry(*node_id).or_default();
                let resp = ui.put(
                    inner,
                    TextEdit::singleline(val)
                        .id(ui.id().with("html_input").with(*node_id))
                        .frame(false)
                        .text_color(Color32::from_rgb(15, 23, 42))
                        .password(input_type == "password")
                        .font(FontId::proportional(14.0))
                        .hint_text(placeholder.as_str()),
                );
                if resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    form_submit = Some(build_form_url(form_action, &form_fields, form_values));
                }
            }
            DisplayCommand::ButtonBox {
                rect,
                label,
                form_action,
            } => {
                let r = to_egui_rect(*rect, origin);
                if !r.intersects(clip) {
                    continue;
                }
                let resp = ui.interact(
                    r,
                    ui.id().with("html_btn").with(label).with(rect.x as i32).with(rect.y as i32),
                    Sense::click(),
                );
                let bg = if resp.hovered() {
                    Color32::from_rgb(226, 232, 240)
                } else {
                    Color32::from_rgb(241, 245, 249)
                };
                painter.rect_filled(r, CornerRadius::same(7), bg);
                painter.rect_stroke(
                    r,
                    CornerRadius::same(7),
                    Stroke::new(1.0_f32, Color32::from_rgb(203, 213, 225)),
                    StrokeKind::Inside,
                );
                painter.text(
                    r.center(),
                    egui::Align2::CENTER_CENTER,
                    label,
                    FontId::proportional(13.0),
                    Color32::from_rgb(30, 41, 59),
                );
                if resp.hovered() {
                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                }
                if resp.clicked() {
                    form_submit = Some(build_form_url(form_action, &form_fields, form_values));
                }
            }
        }
    }

    let modifiers = ui.input(|i| i.modifiers);
    let raw_clicked = if response.clicked() {
        response.interact_pointer_pos().and_then(|p| {
            layout
                .hit_test_link(p.x - origin.x, p.y - origin.y)
                .map(str::to_string)
        })
    } else {
        None
    };

    let (clicked_link, ctrl_clicked_link, split_clicked_link) = match raw_clicked {
        Some(href) if modifiers.alt && modifiers.shift => (None, None, Some(href)),
        Some(href) if modifiers.ctrl || modifiers.command => (None, Some(href), None),
        other => (other, None, None),
    };

    let middle_clicked_link = if response.middle_clicked() {
        response.interact_pointer_pos().and_then(|p| {
            layout
                .hit_test_link(p.x - origin.x, p.y - origin.y)
                .map(str::to_string)
        })
    } else {
        None
    };

    RenderInteraction {
        clicked_link,
        middle_clicked_link,
        ctrl_clicked_link,
        split_clicked_link,
        hovered_link,
        form_submit,
    }
}

fn build_form_url(
    action: &str,
    form_fields: &HashMap<String, Vec<(usize, String)>>,
    values: &HashMap<usize, String>,
) -> String {
    let base = if action.trim().is_empty() {
        ""
    } else {
        action.trim()
    };
    let mut pairs = Vec::new();
    if let Some(fields) = form_fields.get(action) {
        for (nid, name) in fields {
            if let Some(v) = values.get(nid) {
                if !name.is_empty() {
                    pairs.push(format!("{}={}", encode_param(name), encode_param(v)));
                }
            }
        }
    }
    if pairs.is_empty() {
        base.to_string()
    } else if base.contains('?') {
        format!("{base}&{}", pairs.join("&"))
    } else {
        format!("{base}?{}", pairs.join("&"))
    }
}

fn encode_param(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 2);
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            b' ' => out.push('+'),
            other => out.push_str(&format!("%{:02X}", other)),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_svg_into_color_image() {
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32"><rect width="32" height="32" fill="#22c55e"/></svg>"##;
        let img = decode_image_to_color_image(svg).expect("SVG should rasterize via resvg");
        assert_eq!(img.size, [32, 32]);

        let data_uri = "data:image/svg+xml;utf8,<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\"><circle cx=\"12\" cy=\"12\" r=\"10\" fill=\"#3b82f6\"/></svg>";
        let inline_img = decode_data_uri_image(data_uri).expect("inline SVG data URI should decode");
        assert_eq!(inline_img.size, [24, 24]);
        assert!(shape_text_width_cosmic("Samarium", 16.0) > 40.0);
    }
}
