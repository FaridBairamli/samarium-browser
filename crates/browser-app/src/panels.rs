use crate::theme::{icon_button, pill_chip, truncate, Palette};
use browser_storage::{AiProvider, Storage};
use egui::{
    Align, Color32, CornerRadius, FontId, Frame, Key, Layout, Margin, RichText, ScrollArea, Stroke,
    TextEdit, Vec2,
};
use engine_html::{Document, NodeId, NodeKind};
use engine_js::{ConsoleLevel, JsConsoleEntry};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DevToolsTab {
    Dom,
    Console,
    Network,
    Json,
    Viewport,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RightPanelTab {
    Gemini,
    Notes,
    Vault,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewportPreset {
    Full,
    Desktop,
    Tablet,
    Mobile,
}

impl ViewportPreset {
    pub fn max_width(&self) -> Option<f32> {
        match self {
            ViewportPreset::Full => None,
            ViewportPreset::Desktop => Some(1280.0),
            ViewportPreset::Tablet => Some(768.0),
            ViewportPreset::Mobile => Some(390.0),
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            ViewportPreset::Full => "Full Width",
            ViewportPreset::Desktop => "Desktop (1280px)",
            ViewportPreset::Tablet => "Tablet (768px)",
            ViewportPreset::Mobile => "Mobile (390px)",
        }
    }
}

#[derive(Debug, Clone)]
pub struct NetworkLogEntry {
    pub url: String,
    pub status: String,
    pub kind: String,
    pub size_bytes: usize,
    pub blocked: bool,
}

#[derive(Debug, Clone)]
pub struct AiMessage {
    pub role: String,
    pub text: String,
}

pub struct DevToolsUiState {
    pub open: bool,
    pub active_tab: DevToolsTab,
    pub repl_input: String,
    pub json_input: String,
    pub json_output: String,
    pub viewport: ViewportPreset,
}

impl Default for DevToolsUiState {
    fn default() -> Self {
        Self {
            open: false,
            active_tab: DevToolsTab::Console,
            repl_input: String::new(),
            json_input: String::new(),
            json_output: String::new(),
            viewport: ViewportPreset::Full,
        }
    }
}

pub struct RightPanelState {
    pub open: bool,
    pub active_tab: RightPanelTab,
    pub ai_prompt: String,
    pub ai_loading: bool,
    pub ai_all_tabs: bool,
    pub ai_cited_mode: bool,
    pub ai_messages: Vec<AiMessage>,
    pub new_skill_name: String,
    pub new_skill_prompt: String,
    pub note_title: String,
    pub note_body: String,
    pub vault_site: String,
    pub vault_user: String,
    pub vault_pass: String,
    pub vault_csv_import: String,
    pub vault_search: String,
}

impl Default for RightPanelState {
    fn default() -> Self {
        Self {
            open: false,
            active_tab: RightPanelTab::Gemini,
            ai_prompt: String::new(),
            ai_loading: false,
            ai_all_tabs: false,
            ai_cited_mode: false,
            ai_messages: Vec::new(),
            new_skill_name: String::new(),
            new_skill_prompt: String::new(),
            note_title: String::new(),
            note_body: String::new(),
            vault_site: String::new(),
            vault_user: String::new(),
            vault_pass: String::new(),
            vault_csv_import: String::new(),
            vault_search: String::new(),
        }
    }
}

pub enum RightPanelAction {
    AskAi {
        prompt: String,
        all_tabs: bool,
        cited_mode: bool,
    },
    SummarizeYoutubeTranscript,
    JumpVideoTimestamp(u64),
    AddPromptSkill {
        name: String,
        prompt: String,
    },
    SwitchAiProvider(AiProvider),
    ClipActivePage,
    Toast(String),
}

pub fn render_devtools_panel(
    ctx: &egui::Context,
    p: Palette,
    state: &mut DevToolsUiState,
    doc: Option<&Document>,
    console_logs: &[JsConsoleEntry],
    network_logs: &[NetworkLogEntry],
) -> Option<String> {
    if !state.open {
        return None;
    }

    let mut eval_code: Option<String> = None;

    egui::TopBottomPanel::bottom("devtools_drawer")
        .resizable(true)
        .default_height(240.0)
        .height_range(140.0..=460.0)
        .frame(
            Frame::new()
                .fill(p.sidebar_bg)
                .stroke(Stroke::new(1.0_f32, p.border))
                .inner_margin(Margin::same(10)),
        )
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("DEVTOOLS").size(11.0).strong().color(p.accent));
                ui.add_space(10.0);
                ui.selectable_value(&mut state.active_tab, DevToolsTab::Dom, "DOM Tree");
                ui.selectable_value(
                    &mut state.active_tab,
                    DevToolsTab::Console,
                    format!("Console ({})", console_logs.len()),
                );
                ui.selectable_value(
                    &mut state.active_tab,
                    DevToolsTab::Network,
                    format!("Network ({})", network_logs.len()),
                );
                ui.selectable_value(&mut state.active_tab, DevToolsTab::Json, "JSON Formatter");
                ui.selectable_value(&mut state.active_tab, DevToolsTab::Viewport, "Viewport");

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if icon_button(ui, "×", 13.0, p, false, "Close DevTools (F12)").clicked() {
                        state.open = false;
                    }
                });
            });
            ui.separator();

            match state.active_tab {
                DevToolsTab::Dom => {
                    ScrollArea::vertical().id_salt("dt_dom").show(ui, |ui| {
                        if let Some(d) = doc {
                            ui.label(
                                RichText::new(format!("Arena DOM Nodes: {}", d.nodes.len()))
                                    .size(11.5)
                                    .color(p.text_muted),
                            );
                            ui.add_space(4.0);
                            render_dom_node(ui, d, d.body(), 0, p, &mut 0);
                        } else {
                            ui.label(RichText::new("Open a web page to inspect its DOM.").color(p.text_muted));
                        }
                    });
                }
                DevToolsTab::Console => {
                    ScrollArea::vertical()
                        .id_salt("dt_console")
                        .max_height((ui.available_height() - 36.0).max(60.0))
                        .show(ui, |ui| {
                            if console_logs.is_empty() {
                                ui.label(
                                    RichText::new("Console ready (boa_engine). Try: document.title or 2 + 2")
                                        .size(12.0)
                                        .color(p.text_muted),
                                );
                            }
                            for entry in console_logs {
                                let (prefix, color) = match entry.level {
                                    ConsoleLevel::Log => ("›", p.text),
                                    ConsoleLevel::Warn => ("⚠", Color32::from_rgb(250, 204, 21)),
                                    ConsoleLevel::Error => ("×", Color32::from_rgb(248, 113, 113)),
                                    ConsoleLevel::Result => ("←", p.accent),
                                };
                                ui.label(
                                    RichText::new(format!("{prefix}  {}", entry.message))
                                        .font(FontId::monospace(12.0))
                                        .color(color),
                                );
                            }
                        });
                    ui.separator();
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("js>").font(FontId::monospace(12.5)).color(p.accent));
                        let resp = ui.add_sized(
                            Vec2::new((ui.available_width() - 74.0).max(120.0), 24.0),
                            TextEdit::singleline(&mut state.repl_input)
                                .font(FontId::monospace(12.5))
                                .hint_text("Evaluate JavaScript in active tab…"),
                        );
                        let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                        if (enter || pill_chip(ui, "Run", p, true).clicked())
                            && !state.repl_input.trim().is_empty()
                        {
                            eval_code = Some(std::mem::take(&mut state.repl_input));
                        }
                    });
                }
                DevToolsTab::Network => {
                    ScrollArea::vertical().id_salt("dt_net").show(ui, |ui| {
                        if network_logs.is_empty() {
                            ui.label(RichText::new("No network requests recorded for this tab yet.").color(p.text_muted));
                        }
                        for req in network_logs.iter().rev() {
                            ui.horizontal(|ui| {
                                let status_col = if req.blocked {
                                    Color32::from_rgb(248, 113, 113)
                                } else {
                                    p.success
                                };
                                let badge = if req.blocked { "BLOCKED" } else { req.status.as_str() };
                                ui.label(RichText::new(badge).font(FontId::monospace(11.5)).color(status_col));
                                ui.label(RichText::new(&req.kind).size(11.5).color(p.accent));
                                ui.label(RichText::new(format!("{} B", req.size_bytes)).size(11.5).color(p.text_muted));
                                ui.label(RichText::new(truncate(&req.url, 95)).size(11.5).color(p.text));
                            });
                        }
                    });
                }
                DevToolsTab::Json => {
                    ui.horizontal(|ui| {
                        if pill_chip(ui, "Format & Validate", p, true).clicked() {
                            match serde_json::from_str::<serde_json::Value>(&state.json_input) {
                                Ok(val) => {
                                    state.json_output =
                                        serde_json::to_string_pretty(&val).unwrap_or_default();
                                }
                                Err(err) => {
                                    state.json_output = format!("JSON Error: {err}");
                                }
                            }
                        }
                        if pill_chip(ui, "Clear", p, false).clicked() {
                            state.json_input.clear();
                            state.json_output.clear();
                        }
                    });
                    ui.add_space(6.0);
                    ui.columns(2, |cols| {
                        ScrollArea::vertical().id_salt("json_in").show(&mut cols[0], |ui| {
                            ui.add_sized(
                                Vec2::new(ui.available_width(), 140.0),
                                TextEdit::multiline(&mut state.json_input)
                                    .font(FontId::monospace(12.0))
                                    .hint_text("Paste raw JSON here…"),
                            );
                        });
                        ScrollArea::vertical().id_salt("json_out").show(&mut cols[1], |ui| {
                            ui.add_sized(
                                Vec2::new(ui.available_width(), 140.0),
                                TextEdit::multiline(&mut state.json_output)
                                    .font(FontId::monospace(12.0))
                                    .hint_text("Formatted output…"),
                            );
                        });
                    });
                }
                DevToolsTab::Viewport => {
                    ui.add_space(8.0);
                    ui.label(RichText::new("Responsive Viewport Simulator").strong().color(p.text));
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        for preset in [
                            ViewportPreset::Full,
                            ViewportPreset::Desktop,
                            ViewportPreset::Tablet,
                            ViewportPreset::Mobile,
                        ] {
                            ui.selectable_value(&mut state.viewport, preset, preset.label());
                        }
                    });
                }
            }
        });

    eval_code
}

fn render_dom_node(
    ui: &mut egui::Ui,
    doc: &Document,
    node_id: NodeId,
    depth: usize,
    p: Palette,
    rendered_count: &mut usize,
) {
    if *rendered_count > 160 || depth > 14 {
        return;
    }
    *rendered_count += 1;

    let indent = "  ".repeat(depth);
    match &doc.get(node_id).kind {
        NodeKind::Element(el) => {
            let mut label = format!("{indent}<{}", el.tag);
            if let Some(id) = el.id() {
                label.push_str(&format!(" id=\"{id}\""));
            }
            if let Some(cls) = el.attr("class") {
                label.push_str(&format!(" class=\"{}\"", truncate(cls, 28)));
            }
            label.push('>');
            ui.label(RichText::new(label).font(FontId::monospace(11.5)).color(p.accent));
            for &child in &doc.get(node_id).children {
                render_dom_node(ui, doc, child, depth + 1, p, rendered_count);
            }
        }
        NodeKind::Text(t) => {
            let trimmed = t.trim();
            if !trimmed.is_empty() {
                ui.label(
                    RichText::new(format!("{indent}\"{}\"", truncate(trimmed, 70)))
                        .font(FontId::monospace(11.5))
                        .color(p.text_muted),
                );
            }
        }
        NodeKind::Document => {
            for &child in &doc.get(node_id).children {
                render_dom_node(ui, doc, child, depth, p, rendered_count);
            }
        }
    }
}

pub fn render_right_drawer(
    ctx: &egui::Context,
    p: Palette,
    state: &mut RightPanelState,
    storage: Option<&Storage>,
    active_provider: AiProvider,
    has_ai_key: bool,
    prompt_templates: &[browser_storage::AiPromptTemplate],
) -> Option<RightPanelAction> {
    if !state.open {
        return None;
    }

    let mut action: Option<RightPanelAction> = None;

    egui::SidePanel::right("right_productivity_drawer")
        .resizable(true)
        .default_width(348.0)
        .width_range(280.0..=520.0)
        .frame(
            Frame::new()
                .fill(p.sidebar_bg)
                .stroke(Stroke::new(1.0_f32, p.border))
                .inner_margin(Margin::same(12)),
        )
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.selectable_value(&mut state.active_tab, RightPanelTab::Gemini, format!("{} AI", active_provider.name()));
                ui.selectable_value(&mut state.active_tab, RightPanelTab::Notes, "Notes");
                ui.selectable_value(&mut state.active_tab, RightPanelTab::Vault, "Vault");
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if icon_button(ui, "×", 13.0, p, false, "Close Panel").clicked() {
                        state.open = false;
                    }
                });
            });
            ui.separator();
            ui.add_space(6.0);

            match state.active_tab {
                RightPanelTab::Gemini => {
                    // Live Multi-AI Provider selector strip
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
                        for &prov in AiProvider::all() {
                            let sel = prov == active_provider;
                            if pill_chip(ui, prov.name(), p, sel).clicked() && !sel {
                                action = Some(RightPanelAction::SwitchAiProvider(prov));
                            }
                        }
                    });
                    ui.add_space(6.0);

                    // Multi-Tab & Perplexity Comet-Style Cited Research Mode toggles (#72)
                    ui.checkbox(
                        &mut state.ai_all_tabs,
                        "Research across all open tabs in this workspace",
                    );
                    ui.checkbox(
                        &mut state.ai_cited_mode,
                        "Cited Research Mode ([1], [2] inline citations)",
                    );
                    ui.add_space(6.0);

                    if !has_ai_key && active_provider != AiProvider::CustomOpenAi {
                        Frame::new()
                            .fill(p.accent_soft)
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(Margin::same(10))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(format!(
                                        "Add your {} API key in Settings → AI & MCP (or set {}).",
                                        active_provider.name(),
                                        active_provider.env_var_name()
                                    ))
                                    .size(12.0)
                                    .color(p.text),
                                );
                            });
                        ui.add_space(8.0);
                    }

                    ui.horizontal_wrapped(|ui| {
                        let sum_lbl = if state.ai_all_tabs { "Compare All Tabs" } else { "Summarize Page" };
                        let sum_prompt = if state.ai_all_tabs {
                            "Compare and synthesize the key information across all my open workspace tabs."
                        } else {
                            "Summarize this page in 4 concise bullet points."
                        };
                        if pill_chip(ui, sum_lbl, p, true).clicked() && !state.ai_loading {
                            action = Some(RightPanelAction::AskAi {
                                prompt: sum_prompt.to_string(),
                                all_tabs: state.ai_all_tabs,
                                cited_mode: state.ai_cited_mode,
                            });
                        }
                        if pill_chip(ui, "YT Transcript", p, false).clicked() && !state.ai_loading {
                            action = Some(RightPanelAction::SummarizeYoutubeTranscript);
                        }
                        // #76 Prompt Templates / Custom Skills
                        for tpl in prompt_templates.iter().take(6) {
                            if pill_chip(ui, &tpl.name, p, false).clicked() && !state.ai_loading {
                                action = Some(RightPanelAction::AskAi {
                                    prompt: tpl.prompt.clone(),
                                    all_tabs: state.ai_all_tabs,
                                    cited_mode: state.ai_cited_mode,
                                });
                            }
                        }
                    });
                    ui.add_space(4.0);
                    ui.collapsing(RichText::new("+ Add Custom Prompt Skill").size(11.0).color(p.text_muted), |ui| {
                        ui.add(TextEdit::singleline(&mut state.new_skill_name).hint_text("Skill name").desired_width(ui.available_width()));
                        ui.add(TextEdit::singleline(&mut state.new_skill_prompt).hint_text("Prompt template…").desired_width(ui.available_width()));
                        if pill_chip(ui, "Save Skill", p, true).clicked()
                            && !state.new_skill_name.trim().is_empty()
                            && !state.new_skill_prompt.trim().is_empty()
                        {
                            action = Some(RightPanelAction::AddPromptSkill {
                                name: std::mem::take(&mut state.new_skill_name),
                                prompt: std::mem::take(&mut state.new_skill_prompt),
                            });
                        }
                    });
                    ui.add_space(6.0);

                    ScrollArea::vertical()
                        .id_salt("gemini_chat_scroll")
                        .max_height((ui.available_height() - 56.0).max(100.0))
                        .show(ui, |ui| {
                            if state.ai_messages.is_empty() {
                                ui.label(
                                    RichText::new(format!(
                                        "Ask {} anything—active page (or all workspace tabs) context is automatically attached.",
                                        active_provider.name()
                                    ))
                                    .size(12.5)
                                    .color(p.text_muted),
                                );
                            }
                            for msg in &state.ai_messages {
                                let is_user = msg.role == "You";
                                Frame::new()
                                    .fill(if is_user { p.accent_soft } else { p.surface })
                                    .stroke(Stroke::new(1.0_f32, p.border))
                                    .corner_radius(CornerRadius::same(10))
                                    .inner_margin(Margin::same(10))
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        ui.label(
                                            RichText::new(&msg.role)
                                                .size(11.0)
                                                .strong()
                                                .color(if is_user { p.accent } else { p.success }),
                                        );
                                        ui.add_space(2.0);
                                        ui.label(RichText::new(&msg.text).size(12.5).color(p.text));
                                        // #75 Clickable YouTube timestamp jump chips inside AI replies
                                        if !is_user {
                                            let ts_list = crate::media_ai_tools::extract_timestamps(&msg.text);
                                            if !ts_list.is_empty() {
                                                ui.add_space(4.0);
                                                ui.horizontal_wrapped(|ui| {
                                                    for (lbl, secs) in ts_list.into_iter().take(6) {
                                                        if pill_chip(ui, &format!("▶ {lbl}"), p, false).clicked() {
                                                            action = Some(RightPanelAction::JumpVideoTimestamp(secs));
                                                        }
                                                    }
                                                });
                                            }
                                        }
                                    });
                                ui.add_space(6.0);
                            }
                            if state.ai_loading {
                                ui.horizontal(|ui| {
                                    ui.spinner();
                                    ui.label(
                                        RichText::new(format!("{} is thinking…", active_provider.name()))
                                            .size(12.0)
                                            .color(p.text_muted),
                                    );
                                });
                            }
                        });

                    ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
                        ui.horizontal(|ui| {
                            let resp = ui.add_sized(
                                Vec2::new((ui.available_width() - 62.0).max(120.0), 30.0),
                                TextEdit::singleline(&mut state.ai_prompt)
                                    .hint_text(format!("Ask {}…", active_provider.name())),
                            );
                            let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                            if (enter || pill_chip(ui, "Ask", p, true).clicked())
                                && !state.ai_prompt.trim().is_empty()
                                && !state.ai_loading
                            {
                                let prompt = std::mem::take(&mut state.ai_prompt);
                                action = Some(RightPanelAction::AskAi {
                                    prompt,
                                    all_tabs: state.ai_all_tabs,
                                    cited_mode: state.ai_cited_mode,
                                });
                            }
                        });
                    });
                }
                RightPanelTab::Notes => {
                    if pill_chip(ui, "📎 Clip Active Page", p, true).clicked() {
                        action = Some(RightPanelAction::ClipActivePage);
                    }
                    ui.add_space(8.0);
                    ui.add(
                        TextEdit::singleline(&mut state.note_title)
                            .hint_text("Note title…")
                            .desired_width(ui.available_width()),
                    );
                    ui.add_space(4.0);
                    ui.add_sized(
                        Vec2::new(ui.available_width(), 64.0),
                        TextEdit::multiline(&mut state.note_body).hint_text("Write a quick note…"),
                    );
                    ui.add_space(4.0);
                    if pill_chip(ui, "Save Note", p, false).clicked() {
                        if let Some(store) = storage {
                            if !state.note_title.trim().is_empty() || !state.note_body.trim().is_empty() {
                                let title = if state.note_title.trim().is_empty() {
                                    "Untitled Note".to_string()
                                } else {
                                    std::mem::take(&mut state.note_title)
                                };
                                let body = std::mem::take(&mut state.note_body);
                                let _ = store.add_note(&title, &body, "");
                                action = Some(RightPanelAction::Toast("Note saved".into()));
                            }
                        }
                    }
                    ui.add_space(8.0);
                    ui.separator();
                    ScrollArea::vertical().id_salt("notes_list").show(ui, |ui| {
                        if let Some(store) = storage {
                            let notes = store.list_notes().unwrap_or_default();
                            for note in notes {
                                Frame::new()
                                    .fill(p.surface)
                                    .stroke(Stroke::new(1.0_f32, p.border))
                                    .corner_radius(CornerRadius::same(8))
                                    .inner_margin(Margin::same(8))
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        ui.horizontal(|ui| {
                                            ui.label(RichText::new(&note.title).strong().size(12.5));
                                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                                if icon_button(ui, "×", 11.5, p, false, "Delete note").clicked() {
                                                    let _ = store.delete_note(note.id);
                                                }
                                            });
                                        });
                                        if !note.source_url.is_empty() {
                                            ui.label(RichText::new(truncate(&note.source_url, 40)).size(10.5).color(p.accent));
                                        }
                                        ui.label(RichText::new(truncate(&note.body, 220)).size(12.0).color(p.text_muted));
                                    });
                                ui.add_space(6.0);
                            }
                        }
                    });
                }
                RightPanelTab::Vault => {
                    ui.label(RichText::new("Bitwarden & Local Password Vault").strong().size(13.0));
                    ui.add_space(6.0);
                    ui.add(
                        TextEdit::singleline(&mut state.vault_search)
                            .hint_text("Search saved logins…")
                            .desired_width(ui.available_width()),
                    );
                    ui.add_space(6.0);

                    ui.collapsing("Import Bitwarden CSV", |ui| {
                        ui.add_sized(
                            Vec2::new(ui.available_width(), 56.0),
                            TextEdit::multiline(&mut state.vault_csv_import)
                                .hint_text("Paste Bitwarden CSV export lines here…"),
                        );
                        if pill_chip(ui, "Import CSV", p, true).clicked() {
                            if let Some(store) = storage {
                                match store.import_bitwarden_csv(&state.vault_csv_import) {
                                    Ok(n) => {
                                        state.vault_csv_import.clear();
                                        action = Some(RightPanelAction::Toast(format!("Imported {n} Bitwarden logins")));
                                    }
                                    Err(e) => {
                                        action = Some(RightPanelAction::Toast(format!("Import error: {e}")));
                                    }
                                }
                            }
                        }
                    });

                    ui.collapsing("Add Login Manually", |ui| {
                        ui.add(TextEdit::singleline(&mut state.vault_site).hint_text("Site (e.g. github.com)"));
                        ui.add(TextEdit::singleline(&mut state.vault_user).hint_text("Username / Email"));
                        ui.add(TextEdit::singleline(&mut state.vault_pass).password(true).hint_text("Password"));
                        if pill_chip(ui, "Save Login", p, true).clicked() {
                            if let Some(store) = storage {
                                if !state.vault_site.trim().is_empty() {
                                    let _ = store.add_vault_entry(
                                        &state.vault_site,
                                        &state.vault_user,
                                        &state.vault_pass,
                                        "",
                                    );
                                    state.vault_site.clear();
                                    state.vault_user.clear();
                                    state.vault_pass.clear();
                                    action = Some(RightPanelAction::Toast("Login saved to vault".into()));
                                }
                            }
                        }
                    });

                    ui.add_space(6.0);
                    ui.separator();
                    ScrollArea::vertical().id_salt("vault_list").show(ui, |ui| {
                        if let Some(store) = storage {
                            let q = state.vault_search.to_ascii_lowercase();
                            let entries = store.list_vault_entries().unwrap_or_default();
                            for entry in entries {
                                if !q.is_empty()
                                    && !entry.site.to_ascii_lowercase().contains(&q)
                                    && !entry.username.to_ascii_lowercase().contains(&q)
                                {
                                    continue;
                                }
                                Frame::new()
                                    .fill(p.surface)
                                    .stroke(Stroke::new(1.0_f32, p.border))
                                    .corner_radius(CornerRadius::same(8))
                                    .inner_margin(Margin::same(8))
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        ui.label(RichText::new(&entry.site).strong().size(12.5));
                                        ui.label(RichText::new(&entry.username).size(11.5).color(p.text_muted));
                                        ui.horizontal(|ui| {
                                            if pill_chip(ui, "Copy User", p, false).clicked() {
                                                ui.ctx().copy_text(entry.username.clone());
                                                action = Some(RightPanelAction::Toast("Username copied".into()));
                                            }
                                            if pill_chip(ui, "Copy Pass", p, false).clicked() {
                                                ui.ctx().copy_text(entry.password.clone());
                                                action = Some(RightPanelAction::Toast("Password copied".into()));
                                            }
                                            if icon_button(ui, "×", 11.5, p, false, "Delete login").clicked() {
                                                let _ = store.delete_vault_entry(entry.id);
                                            }
                                        });
                                    });
                                ui.add_space(5.0);
                            }
                        }
                    });
                }
            }
        });

    action
}

/// Clean distraction-free Reader Mode rendering extracted from the active DOM.
pub fn render_reader_mode(ui: &mut egui::Ui, p: Palette, title: &str, url: &str, doc: &Document) {
    let text = doc.text_content(doc.body());
    let words = text.split_whitespace().count();
    let mins = (words / 220).max(1);

    ScrollArea::vertical().id_salt("reader_mode_scroll").show(ui, |ui| {
        ui.add_space(32.0);
        ui.vertical_centered(|ui| {
            Frame::new()
                .fill(p.surface)
                .stroke(Stroke::new(1.0_f32, p.border))
                .corner_radius(CornerRadius::same(14))
                .inner_margin(Margin::same(36))
                .show(ui, |ui| {
                    ui.set_max_width(700.0);
                    ui.with_layout(Layout::top_down(Align::LEFT), |ui| {
                        ui.label(
                            RichText::new(format!("READER MODE  •  {words} words  •  ~{mins} min read"))
                                .size(11.0)
                                .strong()
                                .color(p.accent),
                        );
                        ui.add_space(8.0);
                        ui.label(RichText::new(title).size(26.0).strong().color(p.text));
                        ui.label(RichText::new(url).size(12.0).color(p.text_muted));
                        ui.add_space(16.0);
                        ui.separator();
                        ui.add_space(16.0);

                        for para in text.split('\n') {
                            let clean = para.trim();
                            if clean.len() < 2 {
                                continue;
                            }
                            ui.label(RichText::new(clean).size(16.5).color(p.text));
                            ui.add_space(10.0);
                        }
                    });
                });
        });
        ui.add_space(40.0);
    });
}
