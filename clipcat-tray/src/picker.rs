use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::Arc,
};

use clipcat_base::{ClipEntryMetadata, ClipboardContent};
use eframe::egui;
use egui::TextureHandle;

use crate::{backend::PickerBackend, config::Config, error::Error};

#[derive(Clone)]
struct PreviewImage {
    texture: TextureHandle,
    size: [usize; 2],
}

#[derive(Clone)]
enum Preview {
    Text(String),
    Image(PreviewImage),
    Unavailable(String),
}

/// Runs the native picker window.
///
/// # Errors
///
/// Returns an error if the picker backend or native UI cannot be created.
pub fn run(config: Config) -> Result<(), Error> {
    let mut backend = PickerBackend::new(config)?;
    let clips = backend.list_clips();

    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_app_id("clipcat-tray-picker")
            .with_title("Clipcat Picker")
            .with_inner_size([900.0, 560.0])
            .with_min_inner_size([680.0, 420.0])
            .with_visible(true),
        ..eframe::NativeOptions::default()
    };

    eframe::run_native(
        "clipcat-tray-picker",
        native_options,
        Box::new(move |cc| Ok(Box::new(PickerApp::new(cc, backend, clips)))),
    )
    .map_err(|err| Error::BuildUi { error: err.to_string() })
}

/// Native picker window state.
pub struct PickerApp {
    backend: PickerBackend,
    clips: Vec<ClipEntryMetadata>,
    filter: String,
    status: String,
    selected: Option<u64>,
    previews: HashMap<u64, Preview>,
    pending_activate: bool,
    scroll_to_selected: bool,
}

impl PickerApp {
    /// Creates a new picker application.
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        backend: PickerBackend,
        clips: Vec<ClipEntryMetadata>,
    ) -> Self {
        configure_fonts(&cc.egui_ctx);
        configure_style(&cc.egui_ctx);
        let selected = clips.first().map(|clip| clip.id);
        Self {
            backend,
            clips,
            filter: String::new(),
            status: String::new(),
            selected,
            previews: HashMap::new(),
            pending_activate: false,
            scroll_to_selected: false,
        }
    }

    fn refresh(&mut self) {
        self.clips = self.backend.list_clips();
        if let Some(selected) = self.selected {
            if !self.clips.iter().any(|clip| clip.id == selected) {
                self.selected = self.clips.first().map(|clip| clip.id);
            }
        } else {
            self.selected = self.clips.first().map(|clip| clip.id);
        }
        self.status.clear();
    }

    fn promote_selected(&mut self) -> bool {
        let Some(id) = self.selected else {
            self.status = String::from("No clip selected");
            return false;
        };
        match self.backend.promote_clip(id) {
            Ok(()) => true,
            Err(err) => {
                self.status = format!("Failed to promote clip: {err}");
                false
            }
        }
    }

    fn delete_selected(&mut self) {
        let Some(id) = self.selected else {
            self.status = String::from("No clip selected");
            return;
        };
        match self.backend.remove_clip(id) {
            Ok(()) => {
                let index = self.clips.iter().position(|clip| clip.id == id);
                self.clips.retain(|clip| clip.id != id);
                drop(self.previews.remove(&id));
                self.selected = index.and_then(|i| {
                    self.clips
                        .get(i)
                        .or_else(|| self.clips.get(i.saturating_sub(1)))
                        .map(|clip| clip.id)
                });
                self.status.clear();
            }
            Err(err) => {
                self.status = format!("Failed to remove clip: {err}");
            }
        }
    }

    fn save_selected(&mut self) {
        let Some(id) = self.selected else {
            self.status = String::from("No clip selected");
            return;
        };

        let entry = match self.backend.get_clip(id) {
            Ok(entry) => entry,
            Err(err) => {
                self.status = format!("Failed to load clip for save: {err}");
                return;
            }
        };

        let (default_name, bytes): (String, Vec<u8>) = match entry.content() {
            ClipboardContent::Plaintext(text) => {
                (format!("clip-{id}.txt"), text.as_bytes().to_vec())
            }
            ClipboardContent::Image { .. } => match entry.encoded() {
                Ok(data) => (format!("clip-{id}.png"), data),
                Err(err) => {
                    self.status = format!("Failed to encode image for save: {err}");
                    return;
                }
            },
        };

        let Some(path) = pick_save_path(&default_name) else {
            self.status =
                String::from("Save cancelled or no file dialog tool found (zenity/kdialog)");
            return;
        };

        match std::fs::write(&path, bytes) {
            Ok(()) => {
                self.status = format!("Saved to {}", path.display());
            }
            Err(err) => {
                self.status = format!("Failed to save file: {err}");
            }
        }
    }

    fn ensure_preview(&mut self, ctx: &egui::Context, id: u64) {
        if self.previews.contains_key(&id) {
            return;
        }

        let preview = match self.backend.get_clip(id) {
            Ok(entry) => match entry.content() {
                ClipboardContent::Plaintext(text) => Preview::Text(text.clone()),
                ClipboardContent::Image { width, height, bytes } => {
                    let color =
                        egui::ColorImage::from_rgba_unmultiplied([*width, *height], bytes.as_ref());
                    let texture =
                        ctx.load_texture(format!("clip-{id}"), color, egui::TextureOptions::LINEAR);
                    Preview::Image(PreviewImage { texture, size: [*width, *height] })
                }
            },
            Err(err) => Preview::Unavailable(err),
        };

        drop(self.previews.insert(id, preview));
    }

    fn filtered_clips(&self) -> Vec<ClipEntryMetadata> {
        let filter = self.filter.to_lowercase();
        self.clips
            .iter()
            .filter(|clip| {
                if filter.is_empty() {
                    return true;
                }
                let preview = clip.preview.trim().replace('\n', " ");
                preview.to_lowercase().contains(&filter)
                    || clip.mime.to_string().to_lowercase().contains(&filter)
            })
            .cloned()
            .collect()
    }

    fn move_selection(&mut self, clips: &[ClipEntryMetadata], delta: isize) {
        if clips.is_empty() {
            self.selected = None;
            return;
        }
        let current =
            self.selected.and_then(|id| clips.iter().position(|clip| clip.id == id)).unwrap_or(0);
        let next = if delta.is_negative() {
            current.saturating_sub(delta.unsigned_abs())
        } else {
            (current + delta.unsigned_abs()).min(clips.len().saturating_sub(1))
        };
        self.selected = clips.get(next).map(|clip| clip.id);
    }

    fn select_index(&mut self, clips: &[ClipEntryMetadata], index: usize) {
        self.selected = clips.get(index).map(|clip| clip.id);
    }

    fn sync_selection(&mut self, filtered: &[ClipEntryMetadata]) {
        if let Some(selected) = self.selected {
            if !filtered.iter().any(|clip| clip.id == selected) {
                self.selected = filtered.first().map(|clip| clip.id);
            }
        } else {
            self.selected = filtered.first().map(|clip| clip.id);
        }
    }

    #[expect(
        clippy::too_many_lines,
        reason = "keyboard shortcut handling is kept explicit in one place"
    )]
    fn handle_input(&mut self, ctx: &egui::Context, filtered: &[ClipEntryMetadata]) -> bool {
        let wants_keyboard = ctx.wants_keyboard_input();
        let (
            close,
            enter,
            down,
            up,
            page_down,
            page_up,
            home,
            end,
            delete,
            save,
            refresh,
            focus_search,
        ) = ctx.input(|i| {
            let mut close = false;
            let mut enter = false;
            let mut down = false;
            let mut up = false;
            let mut page_down = false;
            let mut page_up = false;
            let mut home = false;
            let mut end = false;
            let mut delete = false;
            let mut save = false;
            let mut refresh = false;
            let mut focus_search = false;
            for event in &i.events {
                if let egui::Event::Key { key, pressed: true, modifiers, .. } = event {
                    match key {
                        egui::Key::Escape => close = true,
                        egui::Key::W | egui::Key::Q if modifiers.ctrl || modifiers.command => {
                            close = true;
                        }
                        egui::Key::Enter if !modifiers.command && !modifiers.ctrl => enter = true,
                        egui::Key::ArrowDown => down = true,
                        egui::Key::ArrowUp => up = true,
                        egui::Key::PageDown => page_down = true,
                        egui::Key::PageUp => page_up = true,
                        egui::Key::Home => home = true,
                        egui::Key::End => end = true,
                        egui::Key::Delete if !modifiers.command && !modifiers.ctrl => delete = true,
                        egui::Key::S if modifiers.ctrl || modifiers.command => save = true,
                        egui::Key::R if modifiers.ctrl || modifiers.command => refresh = true,
                        egui::Key::F if modifiers.ctrl || modifiers.command => focus_search = true,
                        _ => {}
                    }
                }
            }
            (
                close,
                enter,
                down,
                up,
                page_down,
                page_up,
                home,
                end,
                delete,
                save,
                refresh,
                focus_search,
            )
        });

        // Keep close/enter/shortcuts global; avoid hijacking text editing keys.
        let delete = delete && !wants_keyboard;
        let down = down && !wants_keyboard;
        let up = up && !wants_keyboard;
        let page_down = page_down && !wants_keyboard;
        let page_up = page_up && !wants_keyboard;
        let home = home && !wants_keyboard;
        let end = end && !wants_keyboard;

        if focus_search {
            ctx.memory_mut(|m| m.request_focus(egui::Id::new("search_box")));
        }
        if refresh {
            self.refresh();
            return false;
        }

        let moved = down || up || page_down || page_up || home || end;
        if down {
            self.move_selection(filtered, 1);
        }
        if up {
            self.move_selection(filtered, -1);
        }
        if page_down {
            self.move_selection(filtered, 10);
        }
        if page_up {
            self.move_selection(filtered, -10);
        }
        if home {
            self.select_index(filtered, 0);
        }
        if end && !filtered.is_empty() {
            self.select_index(filtered, filtered.len().saturating_sub(1));
        }
        if moved {
            self.scroll_to_selected = true;
        }

        if delete {
            self.delete_selected();
        }
        if save {
            self.save_selected();
        }
        if close {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return true;
        }
        if enter && self.promote_selected() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return true;
        }
        false
    }

    fn render_header(&self, ui: &mut egui::Ui, clip_count: usize) {
        drop(ui.horizontal(|ui| {
            drop(ui.heading("Clipcat"));
            drop(ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let status = if self.status.is_empty() {
                    format!("{clip_count} clips")
                } else {
                    format!("{clip_count} clips · {}", self.status)
                };
                drop(ui.small(status));
            }));
        }));
        ui.add_space(4.0);
    }

    fn render_toolbar(&mut self, ui: &mut egui::Ui) {
        drop(ui.horizontal(|ui| {
            drop(ui.label("Search"));
            let response = ui.add(
                egui::TextEdit::singleline(&mut self.filter)
                    .id(egui::Id::new("search_box"))
                    .hint_text("Type to filter clips... (Ctrl+F)")
                    .desired_width((ui.available_width() - 96.0).max(120.0)),
            );
            drop(response);
            if ui.button("Refresh (Ctrl+R)").clicked() {
                self.refresh();
            }
        }));
        ui.add_space(6.0);
        drop(ui.separator());
        ui.add_space(6.0);
    }

    fn render_list(&mut self, ui: &mut egui::Ui, filtered: &[ClipEntryMetadata]) {
        let frame = egui::Frame::group(ui.style()).inner_margin(egui::Margin::same(8));
        let _frame = frame.show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            drop(ui.horizontal(|ui| {
                drop(ui.heading("Clips"));
                drop(ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    drop(ui.small(format!("{}", filtered.len())));
                }));
            }));
            ui.add_space(4.0);
            drop(ui.separator());
            ui.add_space(4.0);

            let _list = egui::ScrollArea::vertical()
                .id_salt("clips-list")
                .auto_shrink([false; 2])
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    for clip in filtered {
                        let preview = clip.preview.trim().replace('\n', " ");
                        let label_text =
                            if preview.is_empty() { format!("[{}]", clip.mime) } else { preview };
                        let selected = self.selected == Some(clip.id);
                        let mut clicked = false;
                        drop(ui.horizontal(|ui| {
                            ui.set_min_width(ui.available_width());
                            if clip.mime.type_() == mime::IMAGE {
                                self.render_list_thumbnail(ui, clip.id);
                            } else {
                                let (_id, _rect) = ui.allocate_space(egui::vec2(36.0, 32.0));
                            }
                            let width = ui.available_width().max(40.0);
                            let text =
                                egui::RichText::new(label_text).color(ui.visuals().text_color());
                            let button = egui::Button::new(text)
                                .wrap_mode(egui::TextWrapMode::Truncate)
                                .min_size(egui::vec2(width, 34.0))
                                .fill(if selected {
                                    ui.visuals().selection.bg_fill
                                } else {
                                    egui::Color32::TRANSPARENT
                                })
                                .stroke(if selected {
                                    ui.visuals().selection.stroke
                                } else {
                                    egui::Stroke::NONE
                                });
                            let response = ui
                                .add_sized([width, 34.0], button)
                                .on_hover_cursor(egui::CursorIcon::PointingHand);
                            clicked = response.clicked();
                            if self.scroll_to_selected && selected {
                                response.scroll_to_me(Some(egui::Align::Center));
                            }
                            if response.double_clicked() {
                                self.selected = Some(clip.id);
                                self.pending_activate = true;
                            }
                        }));
                        if clicked {
                            self.selected = Some(clip.id);
                        }
                    }
                });
            self.scroll_to_selected = false;
        });
    }

    fn render_list_thumbnail(&self, ui: &mut egui::Ui, id: u64) {
        if let Some(Preview::Image(image)) = self.previews.get(&id) {
            let thumb = egui::Image::new(&image.texture)
                .fit_to_exact_size(egui::vec2(32.0, 32.0))
                .corner_radius(4.0);
            drop(ui.add_sized([36.0, 32.0], thumb));
        } else {
            drop(ui.add_sized([36.0, 24.0], egui::Label::new("[img]")));
        }
    }

    fn render_preview(&self, ui: &mut egui::Ui) {
        let frame = egui::Frame::group(ui.style()).inner_margin(egui::Margin::same(8));
        let _frame = frame.show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            drop(ui.heading("Preview"));
            ui.add_space(4.0);
            drop(ui.separator());
            ui.add_space(4.0);

            let _preview = egui::ScrollArea::vertical()
                .id_salt("clip-preview")
                .auto_shrink([false; 2])
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let content_frame = egui::Frame::NONE.inner_margin(egui::Margin {
                        left: 4,
                        right: 10,
                        top: 2,
                        bottom: 4,
                    });
                    let _content = content_frame.show(ui, |ui| {
                        let Some(selected) = self.selected else {
                            drop(ui.label("No clip selected"));
                            return;
                        };

                        match self.previews.get(&selected).cloned() {
                            Some(Preview::Text(text)) => {
                                self.render_text_preview(ui, selected, &text);
                            }
                            Some(Preview::Image(image)) => Self::render_image_preview(ui, &image),
                            Some(Preview::Unavailable(err)) => {
                                drop(ui.colored_label(
                                    egui::Color32::RED,
                                    format!("Preview unavailable: {err}"),
                                ));
                            }
                            None => {
                                drop(ui.label("Loading preview..."));
                            }
                        }
                    });
                });
        });
    }

    fn render_text_preview(&self, ui: &mut egui::Ui, selected: u64, text: &str) {
        let is_image_mime = self
            .clips
            .iter()
            .find(|clip| clip.id == selected)
            .is_some_and(|clip| clip.mime.type_() == mime::IMAGE);
        if text.is_empty() {
            if is_image_mime {
                drop(ui.label(
                    "(image content is empty/unavailable as text; preview decode failed or \
                     content missing)",
                ));
            } else {
                drop(ui.label("(empty)"));
            }
            return;
        }

        drop(ui.add(egui::Label::new(egui::RichText::new(text)).wrap().selectable(true)));
    }

    fn render_image_preview(ui: &mut egui::Ui, image: &PreviewImage) {
        drop(ui.label(format!("Image {} x {}", image.size[0], image.size[1])));
        ui.add_space(6.0);
        let max_width = ui.available_width().max(100.0);
        let max_height = ui.available_height().max(120.0);
        let image_widget = egui::Image::new(&image.texture)
            .max_size(egui::vec2(max_width, max_height))
            .shrink_to_fit()
            .corner_radius(4.0);
        drop(ui.add(image_widget));
    }

    fn render_actions(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        ui.add_space(6.0);
        drop(ui.separator());
        ui.add_space(6.0);
        drop(ui.horizontal(|ui| {
            drop(ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Close (Esc)").clicked() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                if ui.button("Delete (Del)").clicked() {
                    self.delete_selected();
                }
                if ui.button("Save As (Ctrl+S)").clicked() {
                    self.save_selected();
                }
                if ui.button("Promote (Enter)").clicked() && self.promote_selected() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }));
        }));
    }

    fn ensure_selected_preview(&mut self, ctx: &egui::Context) {
        if let Some(selected) = self.selected {
            let missing = !self.previews.contains_key(&selected);
            if missing {
                self.ensure_preview(ctx, selected);
                ctx.request_repaint();
            }
        }
    }
}

impl eframe::App for PickerApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let mut filtered = self.filtered_clips();
        self.sync_selection(&filtered);
        if self.handle_input(ctx, &filtered) {
            return;
        }
        if let Some(selected) = self.selected {
            self.ensure_preview(ctx, selected);
        }

        let panel = egui::CentralPanel::default().show(ctx, |ui| {
            let _layout = ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                self.render_actions(ctx, ui);

                let _content = ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                    self.render_header(ui, filtered.len());
                    self.render_toolbar(ui);

                    let total_width = ui.available_width().max(1.0);
                    let gap = 12.0;
                    let left_width = (total_width * 0.42).clamp(300.0, 420.0);
                    let right_width = (total_width - left_width - gap).max(260.0);
                    let body_height = ui.available_height().max(120.0);

                    drop(ui.horizontal(|ui| {
                        drop(ui.allocate_ui_with_layout(
                            egui::vec2(left_width, body_height),
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| {
                                self.render_list(ui, &filtered);
                            },
                        ));
                        ui.add_space(gap);
                        drop(ui.allocate_ui_with_layout(
                            egui::vec2(right_width, body_height),
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| {
                                self.render_preview(ui);
                            },
                        ));
                    }));
                });
            });
        });
        drop(panel);

        // Selection may have changed during rendering (mouse click / double
        // click).
        filtered = self.filtered_clips();
        self.sync_selection(&filtered);
        if self.pending_activate {
            self.pending_activate = false;
            if self.promote_selected() {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                return;
            }
        }
        self.ensure_selected_preview(ctx);
    }
}

fn pick_save_path(default_name: &str) -> Option<PathBuf> {
    if let Some(path) = pick_save_path_with_zenity(default_name) {
        return Some(path);
    }
    if let Some(path) = pick_save_path_with_kdialog(default_name) {
        return Some(path);
    }

    tracing::warn!("No save-file dialog tool found (tried zenity, kdialog)");
    None
}

fn pick_save_path_with_zenity(default_name: &str) -> Option<PathBuf> {
    let output = std::process::Command::new("zenity")
        .args([
            "--file-selection",
            "--save",
            "--confirm-overwrite",
            &format!("--filename={default_name}"),
            "--title=Save clip as",
        ])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let path = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    if path.is_empty() { None } else { Some(PathBuf::from(path)) }
}

fn pick_save_path_with_kdialog(default_name: &str) -> Option<PathBuf> {
    let output = std::process::Command::new("kdialog")
        .args(["--getsavefilename", default_name, "*"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let path = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    if path.is_empty() { None } else { Some(PathBuf::from(path)) }
}

fn configure_style(ctx: &egui::Context) {
    let mut style = (*ctx.style()).clone();
    for (text_style, font_id) in &mut style.text_styles {
        let size = match text_style {
            egui::TextStyle::Heading => 24.0,
            egui::TextStyle::Body | egui::TextStyle::Button => 18.0,
            egui::TextStyle::Monospace | egui::TextStyle::Small => 16.0,
            egui::TextStyle::Name(_) => font_id.size + 2.0,
        };
        font_id.size = size;
    }
    ctx.set_style(style);
}

fn configure_fonts(ctx: &egui::Context) {
    let fonts_to_load = load_fallback_fonts();
    if fonts_to_load.is_empty() {
        tracing::warn!(
            "No fallback fonts found for clipcat-tray picker; non-default scripts may not render \
             correctly"
        );
        return;
    }

    let mut fonts = egui::FontDefinitions::default();
    for (idx, (path, data)) in fonts_to_load.into_iter().enumerate() {
        let name = format!("fallback-{idx}");
        tracing::info!("Loaded fallback font for clipcat-tray picker: {}", path.display());
        drop(fonts.font_data.insert(name.clone(), Arc::new(egui::FontData::from_owned(data))));

        if let Some(family) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
            family.push(name.clone());
        }
        if let Some(family) = fonts.families.get_mut(&egui::FontFamily::Monospace) {
            family.push(name);
        }
    }

    ctx.set_fonts(fonts);
}

fn load_fallback_fonts() -> Vec<(PathBuf, Vec<u8>)> {
    let mut loaded: Vec<(PathBuf, Vec<u8>)> = Vec::new();
    let mut seen: HashSet<PathBuf> = HashSet::new();

    // Common scripts that may be missing from egui's default font.
    for lang in ["zh", "ja", "ko", "ru", "uk", "bg", "ar", "fa", "he", "hi", "th", "bn"] {
        if loaded.len() >= 6 {
            break;
        }
        if let Some((path, data)) = load_font_from_fontconfig_lang(lang)
            && seen.insert(path.clone())
        {
            loaded.push((path, data));
        }
    }

    if loaded.is_empty()
        && let Some(found) = load_fallback_font_from_font_dirs()
    {
        loaded.push(found);
    }

    loaded
}

fn load_font_from_fontconfig_lang(lang: &str) -> Option<(PathBuf, Vec<u8>)> {
    let pattern = format!(":lang={lang}");
    let output = std::process::Command::new("fc-list")
        .args([pattern.as_str(), "file", "style"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut candidates: Vec<(u8, PathBuf)> = Vec::new();
    for line in stdout.lines() {
        let Some((path_part, style_part)) = line.split_once(':') else {
            continue;
        };
        let path = PathBuf::from(path_part.trim());
        if !is_supported_font_file(&path) {
            continue;
        }
        let style = style_part.to_ascii_lowercase();
        let rank = if style.contains("regular") {
            0
        } else if style.contains("book") || style.contains("normal") || style.contains("medium") {
            1
        } else {
            2
        };
        candidates.push((rank, path));
    }

    candidates.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    for (_, path) in candidates {
        if let Ok(data) = std::fs::read(&path) {
            return Some((path, data));
        }
    }

    None
}

fn load_fallback_font_from_font_dirs() -> Option<(PathBuf, Vec<u8>)> {
    for dir in font_search_dirs() {
        if let Some(found) = find_font_in_dir(&dir) {
            return Some(found);
        }
    }
    None
}

fn font_search_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();

    if let Some(data_home) = std::env::var_os("XDG_DATA_HOME") {
        dirs.push(PathBuf::from(data_home).join("fonts"));
    }
    if let Some(home) = std::env::var_os("HOME") {
        let home = PathBuf::from(home);
        dirs.push(home.join(".local/share/fonts"));
        dirs.push(home.join(".fonts"));
    }
    if let Some(data_dirs) = std::env::var_os("XDG_DATA_DIRS") {
        for dir in std::env::split_paths(&data_dirs) {
            dirs.push(dir.join("fonts"));
        }
    }

    dirs.push(PathBuf::from("/usr/local/share/fonts"));
    dirs.push(PathBuf::from("/usr/share/fonts"));

    dirs
}

fn find_font_in_dir(dir: &Path) -> Option<(PathBuf, Vec<u8>)> {
    let entries = std::fs::read_dir(dir).ok()?;
    let mut stack: Vec<PathBuf> =
        entries.filter_map(Result::ok).map(|entry| entry.path()).collect();
    while let Some(path) = stack.pop() {
        if path.is_dir() {
            if let Ok(entries) = std::fs::read_dir(&path) {
                for entry in entries.flatten() {
                    stack.push(entry.path());
                }
            }
            continue;
        }

        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !is_supported_font_file(&path) {
            continue;
        }

        let lower = name.to_ascii_lowercase();
        let is_candidate = lower.contains("cjk")
            || lower.contains("sourcehan")
            || lower.contains("source han")
            || lower.contains("notosans")
            || lower.contains("noto sans")
            || lower.contains("notoserif")
            || lower.contains("noto serif")
            || lower.contains("dejavu")
            || lower.contains("liberation")
            || lower.contains("arial")
            || lower.contains("wenquanyi")
            || lower.contains("wqy")
            || lower.contains("sarasa");
        if !is_candidate {
            continue;
        }

        if let Ok(data) = std::fs::read(&path) {
            return Some((path, data));
        }
    }
    None
}

fn is_supported_font_file(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("ttf") || ext.eq_ignore_ascii_case("otf"))
}
