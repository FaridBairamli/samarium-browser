use browser_storage::ThemePreset;
use egui::{
    Color32, CornerRadius, CursorIcon, FontData, FontDefinitions, FontFamily, FontId, Pos2, Rect,
    Sense, Stroke, StrokeKind, Vec2,
};

#[derive(Clone, Copy)]
pub struct Palette {
    pub shell_bg: Color32,
    pub sidebar_bg: Color32,
    pub surface: Color32,
    pub surface_hover: Color32,
    pub surface_active: Color32,
    pub border: Color32,
    pub accent: Color32,
    pub accent_soft: Color32,
    pub private_accent: Color32,
    pub text: Color32,
    pub text_muted: Color32,
    pub danger: Color32,
    pub success: Color32,
    pub viewport_bg: Color32,
}

impl Palette {
    pub fn from_preset(preset: ThemePreset) -> Self {
        match preset {
            ThemePreset::SamariumDark => Self {
                shell_bg: Color32::from_rgb(9, 9, 11),         // #09090B pitch-black carbon
                sidebar_bg: Color32::from_rgb(12, 12, 15),     // #0C0C0F
                surface: Color32::from_rgb(20, 20, 23),        // #141417 stealth omnibox / tiles
                surface_hover: Color32::from_rgb(29, 29, 34),  // #1D1D22
                surface_active: Color32::from_rgb(34, 34, 40), // #222228
                border: Color32::from_rgb(39, 39, 42),         // #27272A crisp zinc hairline
                accent: Color32::from_rgb(244, 244, 245),      // #F4F4F5 crisp monochrome highlight
                accent_soft: Color32::from_rgba_unmultiplied(244, 244, 245, 22),
                private_accent: Color32::from_rgb(168, 85, 247),
                text: Color32::from_rgb(244, 244, 245),        // #F4F4F5
                text_muted: Color32::from_rgb(142, 142, 152),  // #8E8E98
                danger: Color32::from_rgb(232, 17, 35),
                success: Color32::from_rgb(16, 185, 129),      // #10B981 emerald MCP dot
                viewport_bg: Color32::from_rgb(13, 13, 16),    // #0D0D10
            },
            ThemePreset::SamariumLight => Self {
                shell_bg: Color32::from_rgb(236, 240, 247),
                sidebar_bg: Color32::from_rgb(243, 246, 251),
                surface: Color32::from_rgb(255, 255, 255),
                surface_hover: Color32::from_rgb(220, 228, 240),
                surface_active: Color32::from_rgb(232, 237, 246),
                border: Color32::from_rgb(203, 213, 225),
                accent: Color32::from_rgb(79, 70, 229),
                accent_soft: Color32::from_rgba_unmultiplied(79, 70, 229, 28),
                private_accent: Color32::from_rgb(147, 51, 234),
                text: Color32::from_rgb(15, 23, 42),
                text_muted: Color32::from_rgb(71, 85, 105),
                danger: Color32::from_rgb(220, 38, 38),
                success: Color32::from_rgb(5, 150, 105),
                viewport_bg: Color32::from_rgb(255, 255, 255),
            },
            ThemePreset::Nord => Self {
                shell_bg: Color32::from_rgb(36, 41, 51),
                sidebar_bg: Color32::from_rgb(46, 52, 64),
                surface: Color32::from_rgb(59, 66, 82),
                surface_hover: Color32::from_rgb(67, 76, 94),
                surface_active: Color32::from_rgb(76, 86, 106),
                border: Color32::from_rgb(76, 86, 106),
                accent: Color32::from_rgb(136, 192, 208),
                accent_soft: Color32::from_rgba_unmultiplied(136, 192, 208, 36),
                private_accent: Color32::from_rgb(180, 142, 173),
                text: Color32::from_rgb(236, 239, 244),
                text_muted: Color32::from_rgb(216, 222, 233),
                danger: Color32::from_rgb(191, 97, 106),
                success: Color32::from_rgb(163, 190, 140),
                viewport_bg: Color32::from_rgb(46, 52, 64),
            },
            ThemePreset::CatppuccinMocha => Self {
                shell_bg: Color32::from_rgb(17, 17, 27),
                sidebar_bg: Color32::from_rgb(24, 24, 37),
                surface: Color32::from_rgb(30, 30, 46),
                surface_hover: Color32::from_rgb(49, 50, 68),
                surface_active: Color32::from_rgb(69, 71, 90),
                border: Color32::from_rgb(69, 71, 90),
                accent: Color32::from_rgb(203, 166, 247),
                accent_soft: Color32::from_rgba_unmultiplied(203, 166, 247, 36),
                private_accent: Color32::from_rgb(245, 194, 231),
                text: Color32::from_rgb(205, 214, 244),
                text_muted: Color32::from_rgb(166, 173, 200),
                danger: Color32::from_rgb(243, 139, 168),
                success: Color32::from_rgb(166, 227, 161),
                viewport_bg: Color32::from_rgb(24, 24, 37),
            },
            ThemePreset::EmeraldNight => Self {
                shell_bg: Color32::from_rgb(8, 15, 14),
                sidebar_bg: Color32::from_rgb(12, 22, 20),
                surface: Color32::from_rgb(18, 34, 31),
                surface_hover: Color32::from_rgb(25, 48, 43),
                surface_active: Color32::from_rgb(31, 60, 54),
                border: Color32::from_rgb(38, 70, 63),
                accent: Color32::from_rgb(16, 185, 129),
                accent_soft: Color32::from_rgba_unmultiplied(16, 185, 129, 36),
                private_accent: Color32::from_rgb(192, 132, 252),
                text: Color32::from_rgb(236, 253, 245),
                text_muted: Color32::from_rgb(148, 184, 174),
                danger: Color32::from_rgb(239, 68, 68),
                success: Color32::from_rgb(52, 211, 153),
                viewport_bg: Color32::from_rgb(11, 20, 18),
            },
        }
    }

    pub fn with_workspace_accent(mut self, rgb: [u8; 3]) -> Self {
        self.accent = Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
        self.accent_soft = Color32::from_rgba_unmultiplied(rgb[0], rgb[1], rgb[2], 34);
        self
    }
}

pub fn install_windows_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();

    // #99 Cross-platform lightweight system UI + monospace font loading
    // (Never loads seguisym.ttf on Windows to keep glyph atlas RAM minimal)
    #[cfg(target_os = "windows")]
    let (ui_candidates, mono_candidates): (&[&str], &[&str]) = (
        &["C:\\Windows\\Fonts\\segoeui.ttf"],
        &["C:\\Windows\\Fonts\\consola.ttf"],
    );
    #[cfg(target_os = "macos")]
    let (ui_candidates, mono_candidates): (&[&str], &[&str]) = (
        &[
            "/System/Library/Fonts/SFNS.ttf",
            "/System/Library/Fonts/Helvetica.ttc",
            "/Library/Fonts/Arial.ttf",
        ],
        &[
            "/System/Library/Fonts/Menlo.ttc",
            "/System/Library/Fonts/Monaco.ttf",
        ],
    );
    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    let (ui_candidates, mono_candidates): (&[&str], &[&str]) = (
        &[
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
            "/usr/share/fonts/TTF/DejaVuSans.ttf",
        ],
        &[
            "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
            "/usr/share/fonts/TTF/DejaVuSansMono.ttf",
        ],
    );

    for path in ui_candidates {
        if let Ok(bytes) = std::fs::read(path) {
            fonts
                .font_data
                .insert("system_ui".to_owned(), FontData::from_owned(bytes).into());
            fonts
                .families
                .entry(FontFamily::Proportional)
                .or_default()
                .insert(0, "system_ui".to_owned());
            break;
        }
    }

    for path in mono_candidates {
        if let Ok(bytes) = std::fs::read(path) {
            fonts
                .font_data
                .insert("system_mono".to_owned(), FontData::from_owned(bytes).into());
            fonts
                .families
                .entry(FontFamily::Monospace)
                .or_default()
                .insert(0, "system_mono".to_owned());
            break;
        }
    }

    ctx.set_fonts(fonts);
}

pub fn apply_theme(ctx: &egui::Context, preset: ThemePreset) {
    let p = Palette::from_preset(preset);
    let mut visuals = if preset.is_dark() {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    visuals.panel_fill = p.shell_bg;
    visuals.window_fill = p.surface;
    visuals.extreme_bg_color = p.sidebar_bg;
    visuals.selection.bg_fill = p.accent;
    // Choose high-contrast foreground text for selected pills/labels based on accent luminance
    let accent_luma =
        0.299 * p.accent.r() as f32 + 0.587 * p.accent.g() as f32 + 0.114 * p.accent.b() as f32;
    let sel_fg = if accent_luma > 150.0 {
        Color32::from_rgb(12, 12, 15)
    } else {
        Color32::WHITE
    };
    visuals.selection.stroke = Stroke::new(1.0_f32, sel_fg);
    visuals.hyperlink_color = if preset.is_dark() {
        Color32::from_rgb(96, 165, 250)
    } else {
        Color32::from_rgb(37, 99, 235)
    };
    visuals.text_cursor.stroke = Stroke::new(1.5_f32, p.accent);
    visuals.widgets.noninteractive.bg_fill = p.surface;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, p.border);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, p.text);
    visuals.widgets.inactive.bg_fill = p.sidebar_bg;
    visuals.widgets.inactive.weak_bg_fill = p.sidebar_bg;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, p.border);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.2_f32, p.text);
    visuals.widgets.hovered.bg_fill = p.surface_hover;
    visuals.widgets.hovered.weak_bg_fill = p.surface_hover;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, p.text_muted);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.5_f32, p.text);
    visuals.widgets.active.bg_fill = p.surface_active;
    visuals.widgets.active.weak_bg_fill = p.surface_active;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, p.accent);
    visuals.widgets.active.fg_stroke = Stroke::new(1.5_f32, p.text);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(8);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(8);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(8);
    visuals.widgets.active.corner_radius = CornerRadius::same(8);
    ctx.set_visuals(visuals);
}

pub fn icon_button(
    ui: &mut egui::Ui,
    symbol: &str,
    size: f32,
    p: Palette,
    active: bool,
    tooltip: &str,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(28.0, 28.0), Sense::click());
    if active {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(7), p.accent_soft);
    } else if resp.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(7), p.surface_hover);
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let color = if active {
        p.accent
    } else if resp.hovered() {
        p.text
    } else {
        p.text_muted
    };
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        symbol,
        FontId::proportional(size),
        color,
    );
    resp.on_hover_text(tooltip)
}

pub fn icon_button_enabled(
    ui: &mut egui::Ui,
    symbol: &str,
    size: f32,
    p: Palette,
    enabled: bool,
    tooltip: &str,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(28.0, 28.0), Sense::click());
    if enabled && resp.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(7), p.surface_hover);
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let color = if !enabled {
        Color32::from_rgba_unmultiplied(p.text_muted.r(), p.text_muted.g(), p.text_muted.b(), 90)
    } else if resp.hovered() {
        p.text
    } else {
        p.text_muted
    };
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        symbol,
        FontId::proportional(size),
        color,
    );
    let resp = resp.on_hover_text(tooltip);
    if enabled {
        resp
    } else {
        ui.interact(
            Rect::NOTHING,
            ui.id().with(tooltip).with("disabled"),
            Sense::hover(),
        )
    }
}

#[derive(Clone, Copy)]
pub enum WinControlKind {
    Minimize,
    Maximize(bool),
    Close,
}

pub fn window_control_btn(
    ui: &mut egui::Ui,
    kind: WinControlKind,
    p: Palette,
) -> egui::Response {
    window_control_btn_ex(ui, kind, p, false)
}

pub fn window_control_btn_ex(
    ui: &mut egui::Ui,
    kind: WinControlKind,
    p: Palette,
    force_hover: bool,
) -> egui::Response {
    let is_close = matches!(kind, WinControlKind::Close);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(40.0, 34.0), Sense::click());
    let hovered = resp.hovered() || force_hover;
    if hovered {
        let bg = if is_close { p.danger } else { p.surface_hover };
        ui.painter().rect_filled(rect, CornerRadius::same(6), bg);
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let fg = if hovered && is_close {
        Color32::WHITE
    } else if hovered {
        p.text
    } else {
        p.text_muted
    };
    let stroke = Stroke::new(1.25_f32, fg);
    let c = rect.center();
    match kind {
        WinControlKind::Minimize => {
            ui.painter().line_segment(
                [Pos2::new(c.x - 5.0, c.y + 0.5), Pos2::new(c.x + 5.0, c.y + 0.5)],
                stroke,
            );
        }
        WinControlKind::Maximize(false) => {
            let box_rect = Rect::from_center_size(c, Vec2::new(9.0, 9.0));
            ui.painter()
                .rect_stroke(box_rect, CornerRadius::same(1), stroke, StrokeKind::Inside);
        }
        WinControlKind::Maximize(true) => {
            let back = Rect::from_center_size(Pos2::new(c.x + 1.5, c.y - 1.5), Vec2::new(7.5, 7.5));
            let front = Rect::from_center_size(Pos2::new(c.x - 1.5, c.y + 1.5), Vec2::new(7.5, 7.5));
            ui.painter()
                .rect_stroke(back, CornerRadius::same(1), stroke, StrokeKind::Inside);
            ui.painter()
                .rect_filled(front, CornerRadius::same(1), if hovered { p.surface_hover } else { p.shell_bg });
            ui.painter()
                .rect_stroke(front, CornerRadius::same(1), stroke, StrokeKind::Inside);
        }
        WinControlKind::Close => {
            let d = 4.5;
            ui.painter().line_segment(
                [Pos2::new(c.x - d, c.y - d), Pos2::new(c.x + d, c.y + d)],
                stroke,
            );
            ui.painter().line_segment(
                [Pos2::new(c.x + d, c.y - d), Pos2::new(c.x - d, c.y + d)],
                stroke,
            );
        }
    }
    resp
}

fn contrast_fg_for(bg: Color32) -> Color32 {
    let luma = 0.299 * bg.r() as f32 + 0.587 * bg.g() as f32 + 0.114 * bg.b() as f32;
    if luma > 150.0 {
        Color32::from_rgb(12, 12, 15)
    } else {
        Color32::WHITE
    }
}

fn hovered_accent_bg(accent: Color32) -> Color32 {
    let luma = 0.299 * accent.r() as f32 + 0.587 * accent.g() as f32 + 0.114 * accent.b() as f32;
    if luma > 150.0 {
        Color32::from_rgb(
            accent.r().saturating_sub(24),
            accent.g().saturating_sub(24),
            accent.b().saturating_sub(24),
        )
    } else {
        Color32::from_rgb(
            accent.r().saturating_add(18),
            accent.g().saturating_add(18),
            accent.b().saturating_add(18),
        )
    }
}

pub fn pill_chip(ui: &mut egui::Ui, label: &str, p: Palette, primary: bool) -> egui::Response {
    let measure = ui
        .painter()
        .layout_no_wrap(label.to_string(), FontId::proportional(11.5), p.text);
    let desired = Vec2::new(measure.size().x + 14.0, 22.0);
    let (rect, resp) = ui.allocate_exact_size(desired, Sense::click());
    let bg = if primary {
        if resp.hovered() {
            hovered_accent_bg(p.accent)
        } else {
            p.accent
        }
    } else if resp.hovered() {
        p.surface_hover
    } else {
        p.surface_active
    };
    let fg = if primary { contrast_fg_for(bg) } else { p.text };
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), FontId::proportional(11.5), fg);
    ui.painter().rect_filled(rect, CornerRadius::same(6), bg);
    if !primary {
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(6),
            Stroke::new(1.0_f32, p.border),
            StrokeKind::Inside,
        );
    }
    ui.painter().galley(
        Pos2::new(
            rect.center().x - galley.size().x * 0.5,
            rect.center().y - galley.size().y * 0.5,
        ),
        galley,
        fg,
    );
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    resp
}

/// Crisp pure-vector magnifying glass search icon (zero font glyph dependencies).
pub fn paint_search_icon(painter: &egui::Painter, center: Pos2, color: Color32) {
    let stroke = Stroke::new(1.35_f32, color);
    let lens = Pos2::new(center.x - 1.5, center.y - 1.5);
    painter.circle_stroke(lens, 4.2, stroke);
    painter.line_segment(
        [
            Pos2::new(lens.x + 3.0, lens.y + 3.0),
            Pos2::new(lens.x + 6.2, lens.y + 6.2),
        ],
        stroke,
    );
}

/// Crisp pure-vector clock history icon (zero font glyph dependencies).
pub fn paint_clock_icon(painter: &egui::Painter, center: Pos2, color: Color32) {
    let stroke = Stroke::new(1.25_f32, color);
    painter.circle_stroke(center, 5.2, stroke);
    painter.line_segment([center, Pos2::new(center.x, center.y - 3.0)], stroke);
    painter.line_segment([center, Pos2::new(center.x + 2.4, center.y + 1.2)], stroke);
}

/// Crisp pure-vector 4-point sparkle + "Gemini" chip (zero missing-glyph boxes).
pub fn gemini_chip(ui: &mut egui::Ui, p: Palette, active: bool) -> egui::Response {
    let measure = ui
        .painter()
        .layout_no_wrap("Gemini".to_string(), FontId::proportional(11.5), p.text);
    let desired = Vec2::new(measure.size().x + 26.0, 22.0);
    let (rect, resp) = ui.allocate_exact_size(desired, Sense::click());
    let bg = if active {
        if resp.hovered() {
            hovered_accent_bg(p.accent)
        } else {
            p.accent
        }
    } else if resp.hovered() {
        p.surface_hover
    } else {
        p.surface_active
    };
    let fg = if active { contrast_fg_for(bg) } else { p.text };
    let galley = ui
        .painter()
        .layout_no_wrap("Gemini".to_string(), FontId::proportional(11.5), fg);
    ui.painter().rect_filled(rect, CornerRadius::same(6), bg);
    if !active {
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(6),
            Stroke::new(1.0_f32, p.border),
            StrokeKind::Inside,
        );
    }
    // Draw crisp 4-point vector diamond sparkle
    let sc = Pos2::new(rect.min.x + 11.0, rect.center().y);
    let r = 4.2;
    let pts = vec![
        Pos2::new(sc.x, sc.y - r),
        Pos2::new(sc.x + 1.3, sc.y - 1.3),
        Pos2::new(sc.x + r, sc.y),
        Pos2::new(sc.x + 1.3, sc.y + 1.3),
        Pos2::new(sc.x, sc.y + r),
        Pos2::new(sc.x - 1.3, sc.y + 1.3),
        Pos2::new(sc.x - r, sc.y),
        Pos2::new(sc.x - 1.3, sc.y - 1.3),
    ];
    ui.painter()
        .add(egui::Shape::convex_polygon(pts, fg, Stroke::NONE));

    ui.painter().galley(
        Pos2::new(rect.min.x + 19.0, rect.center().y - galley.size().y * 0.5),
        galley,
        fg,
    );
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    resp
}

pub fn domain_from_url(url: &str) -> String {
    url::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_string))
        .unwrap_or_else(|| url.to_string())
}

pub fn site_badge(url: &str, title: &str, is_private: bool, default_accent: Color32) -> (String, Color32) {
    if is_private {
        return ("P".to_string(), Color32::from_rgb(168, 85, 247));
    }
    if url.starts_with("samarium://") {
        let _ = default_accent;
        return match url {
            "samarium://settings" | "samarium://settings/search" => {
                ("⚙".to_string(), Color32::from_rgb(99, 102, 241))
            }
            "samarium://tasks" => ("T".to_string(), Color32::from_rgb(16, 185, 129)),
            "samarium://plugins" => ("P".to_string(), Color32::from_rgb(245, 158, 11)),
            "samarium://history" => ("🕒".to_string(), Color32::from_rgb(14, 165, 233)),
            "samarium://bookmarks" => ("★".to_string(), Color32::from_rgb(168, 85, 247)),
            "samarium://downloads" => ("↓".to_string(), Color32::from_rgb(6, 182, 212)),
            "samarium://privacy" => ("●".to_string(), Color32::from_rgb(16, 185, 129)),
            "samarium://themes" => ("★".to_string(), Color32::from_rgb(236, 72, 153)),
            "samarium://feeds" => ("R".to_string(), Color32::from_rgb(249, 115, 22)),
            _ => ("S".to_string(), Color32::from_rgb(71, 85, 105)),
        };
    }
    let host = domain_from_url(url);
    let clean = host.strip_prefix("www.").unwrap_or(&host);
    let ch = clean
        .chars()
        .next()
        .or_else(|| title.chars().next())
        .unwrap_or('W')
        .to_ascii_uppercase()
        .to_string();
    let palette = [
        Color32::from_rgb(99, 102, 241),
        Color32::from_rgb(14, 165, 233),
        Color32::from_rgb(16, 185, 129),
        Color32::from_rgb(249, 115, 22),
        Color32::from_rgb(236, 72, 153),
        Color32::from_rgb(168, 85, 247),
    ];
    let hash = clean
        .bytes()
        .fold(0usize, |acc, b| acc.wrapping_add(b as usize));
    (ch, palette[hash % palette.len()])
}

pub fn truncate(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}
