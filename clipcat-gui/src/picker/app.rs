use std::collections::HashMap;

use clipcat_base::{ClipEntryMetadata, ClipboardContent};
use eframe::egui;
use time::{UtcOffset, format_description::well_known::Rfc3339};

use crate::{
    config::SaveDialogBackend,
    daemon,
    picker::{
        fonts,
        preview::{PreviewContent, PreviewData, PreviewImage, render_image_preview},
        save_dialog,
    },
};

/// Native picker window state.
pub(super) struct PickerApp {
    client: daemon::Client,
    clips: Vec<ClipEntryMetadata>,
    filter: String,
    status: String,
    selected: Option<u64>,
    previews: HashMap<u64, PreviewData>,
    pending_activate: bool,
    scroll_to_selected: bool,
    save_dialog_backends: Vec<SaveDialogBackend>,
    edit_state: Option<EditState>,
}

#[expect(
    clippy::struct_excessive_bools,
    reason = "keyboard action flags are independent and kept explicit"
)]
#[derive(Default)]
struct InputAction {
    close: bool,
    enter: bool,
    refresh: bool,
    focus_search: bool,
    delete: bool,
    save: bool,
    edit_toggle: bool,
    delta: isize,
    jump_first: bool,
    jump_last: bool,
}

#[derive(Clone)]
struct EditState {
    id: u64,
    buffer: String,
    focus_requested: bool,
}

impl PickerApp {
    /// Creates a new picker application.
    pub(super) fn new(
        cc: &eframe::CreationContext<'_>,
        client: daemon::Client,
        clips: Vec<ClipEntryMetadata>,
        save_dialog_backends: Vec<SaveDialogBackend>,
    ) -> Self {
        fonts::configure_fonts(&cc.egui_ctx);
        fonts::configure_style(&cc.egui_ctx);
        let selected = clips.first().map(|clip| clip.id);
        Self {
            client,
            clips,
            filter: String::new(),
            status: String::new(),
            selected,
            previews: HashMap::new(),
            pending_activate: false,
            scroll_to_selected: false,
            save_dialog_backends,
            edit_state: None,
        }
    }

    fn refresh(&mut self) {
        self.clips = self.client.list_blocking().unwrap_or_default();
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
        match self.client.promote_blocking(id).map_err(|err| err.to_string()) {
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
        match self.client.remove_blocking(id).map_err(|err| err.to_string()) {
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

        let entry = match self.client.get_blocking(id).map_err(|err| err.to_string()) {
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

        match save_dialog::pick_save_path(&default_name, &self.save_dialog_backends) {
            save_dialog::SavePathSelection::Selected(path) => match std::fs::write(&path, bytes) {
                Ok(()) => {
                    self.status = format!("Saved to {}", path.display());
                }
                Err(err) => {
                    self.status = format!("Failed to save file: {err}");
                }
            },
            save_dialog::SavePathSelection::Cancelled => {
                self.status = String::from("Save cancelled");
            }
            save_dialog::SavePathSelection::Unavailable { tried } => {
                if tried.is_empty() {
                    self.status = String::from("No save dialog backend configured");
                } else {
                    self.status =
                        format!("No save dialog backend available (tried: {})", tried.join(", "));
                }
            }
        }
    }

    fn selected_metadata(&self) -> Option<&ClipEntryMetadata> {
        let id = self.selected?;
        self.clips.iter().find(|clip| clip.id == id)
    }

    const fn is_editing(&self) -> bool { self.edit_state.is_some() }

    fn begin_edit(&mut self, ctx: &egui::Context) {
        let Some(id) = self.selected else {
            self.status = String::from("No clip selected");
            return;
        };
        let Some(metadata) = self.clips.iter().find(|clip| clip.id == id) else {
            self.status = String::from("No clip selected");
            return;
        };
        if metadata.mime.type_() != mime::TEXT {
            self.status = String::from("Only text clips can be edited");
            return;
        }
        if self.edit_state.as_ref().is_some_and(|state| state.id == id) {
            return;
        }

        self.ensure_preview(ctx, id);
        let text = match self.previews.get(&id) {
            Some(PreviewData { content: PreviewContent::Text(text), .. }) => text.clone(),
            Some(PreviewData { content: PreviewContent::Unavailable(err), .. }) => {
                self.status = format!("Cannot edit clip: {err}");
                return;
            }
            Some(PreviewData { content: PreviewContent::Image(_), .. }) => {
                self.status = String::from("Only text clips can be edited");
                return;
            }
            None => {
                self.status = String::from("Clip preview is not loaded yet");
                return;
            }
        };

        self.edit_state = Some(EditState { id, buffer: text, focus_requested: true });
        self.status = String::from("Editing clip (Ctrl+E to save, Esc to cancel)");
    }

    fn cancel_edit(&mut self) {
        if self.edit_state.take().is_some() {
            self.status = String::from("Edit cancelled");
        }
    }

    fn save_edit(&mut self) {
        let Some(state) = self.edit_state.clone() else {
            return;
        };
        let Some(metadata) = self.clips.iter().find(|clip| clip.id == state.id).cloned() else {
            self.status = String::from("Edited clip no longer exists");
            self.edit_state = None;
            return;
        };

        let original_text = match self.previews.get(&state.id) {
            Some(PreviewData { content: PreviewContent::Text(text), .. }) => Some(text.as_str()),
            _ => None,
        };
        if original_text.is_some_and(|text| text == state.buffer) {
            self.edit_state = None;
            self.status = String::from("No changes");
            return;
        }

        match self.client.update_blocking(state.id, state.buffer.into_bytes(), metadata.mime) {
            Ok((ok, new_id)) if ok => {
                self.edit_state = None;
                drop(self.previews.remove(&state.id));
                drop(self.previews.remove(&new_id));
                self.refresh();
                if self.clips.iter().any(|clip| clip.id == new_id) {
                    self.selected = Some(new_id);
                }
                self.status = String::from("Clip updated");
            }
            Ok((_ok, _new_id)) => {
                self.status = String::from("Failed to update clip");
            }
            Err(err) => {
                self.status = format!("Failed to update clip: {err}");
            }
        }
    }

    fn toggle_edit(&mut self, ctx: &egui::Context) {
        if self.is_editing() {
            self.save_edit();
        } else {
            self.begin_edit(ctx);
        }
    }

    fn ensure_preview(&mut self, ctx: &egui::Context, id: u64) {
        if self.previews.contains_key(&id) {
            return;
        }

        let preview = match self.client.get_blocking(id).map_err(|err| err.to_string()) {
            Ok(entry) => {
                let size_bytes = entry.len();
                match entry.content() {
                    ClipboardContent::Plaintext(text) => PreviewData {
                        content: PreviewContent::Text(text.clone()),
                        size_bytes,
                        image_dimensions: None,
                    },
                    ClipboardContent::Image { width, height, bytes } => {
                        let dimensions = [*width, *height];
                        let color = egui::ColorImage::from_rgba_unmultiplied(
                            [*width, *height],
                            bytes.as_ref(),
                        );
                        let texture = ctx.load_texture(
                            format!("clip-{id}"),
                            color,
                            egui::TextureOptions::LINEAR,
                        );
                        PreviewData {
                            content: PreviewContent::Image(PreviewImage { texture }),
                            size_bytes,
                            image_dimensions: Some(dimensions),
                        }
                    }
                }
            }
            Err(err) => PreviewData {
                content: PreviewContent::Unavailable(err),
                size_bytes: 0,
                image_dimensions: None,
            },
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

    fn handle_input(&mut self, ctx: &egui::Context, filtered: &[ClipEntryMetadata]) -> bool {
        let editing = self.is_editing();
        let action = Self::read_input_action(ctx, editing);

        if action.edit_toggle {
            self.toggle_edit(ctx);
            return false;
        }

        if action.focus_search {
            if editing {
                self.cancel_edit();
            }
            ctx.memory_mut(|m| m.request_focus(egui::Id::new("search_box")));
        }
        if action.refresh {
            if editing {
                self.cancel_edit();
            }
            self.refresh();
            return false;
        }

        if action.delta != 0 {
            if editing {
                self.cancel_edit();
            }
            self.move_selection(filtered, action.delta);
            self.scroll_to_selected = true;
        }
        if action.jump_first {
            if editing {
                self.cancel_edit();
            }
            self.select_index(filtered, 0);
            self.scroll_to_selected = true;
        }
        if action.jump_last && !filtered.is_empty() {
            if editing {
                self.cancel_edit();
            }
            self.select_index(filtered, filtered.len().saturating_sub(1));
            self.scroll_to_selected = true;
        }

        if action.delete {
            if editing {
                self.cancel_edit();
            }
            self.delete_selected();
        }
        if action.save {
            self.save_selected();
        }
        if action.close {
            if editing {
                self.cancel_edit();
                return false;
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return true;
        }
        if action.enter && self.promote_selected() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return true;
        }
        false
    }

    fn read_input_action(ctx: &egui::Context, editing: bool) -> InputAction {
        let wants_keyboard = ctx.wants_keyboard_input();
        let mut action = InputAction::default();
        ctx.input(|input| {
            for event in &input.events {
                let egui::Event::Key { key, pressed: true, modifiers, .. } = event else {
                    continue;
                };
                let ctrl_or_cmd = modifiers.ctrl || modifiers.command;
                match key {
                    egui::Key::Escape => action.close = true,
                    egui::Key::Enter if !ctrl_or_cmd => action.enter = true,
                    egui::Key::ArrowDown | egui::Key::J if !ctrl_or_cmd => action.delta += 1,
                    egui::Key::ArrowUp | egui::Key::K if !ctrl_or_cmd => action.delta -= 1,
                    egui::Key::PageDown => action.delta += 10,
                    egui::Key::PageUp => action.delta -= 10,
                    egui::Key::Home => action.jump_first = true,
                    egui::Key::End => action.jump_last = true,
                    egui::Key::Delete if !ctrl_or_cmd => action.delete = true,
                    egui::Key::D if ctrl_or_cmd => action.delete = true,
                    egui::Key::S if ctrl_or_cmd => action.save = true,
                    egui::Key::E if ctrl_or_cmd => action.edit_toggle = true,
                    egui::Key::R if ctrl_or_cmd => action.refresh = true,
                    egui::Key::F if ctrl_or_cmd => action.focus_search = true,
                    _ => {}
                }
            }
        });

        if wants_keyboard {
            action.delete = false;
            action.delta = 0;
            action.jump_first = false;
            action.jump_last = false;
        }

        if editing {
            action.delete = false;
            action.delta = 0;
            action.jump_first = false;
            action.jump_last = false;
            action.enter = false;
            action.save = false;
            action.refresh = false;
            action.focus_search = false;
        }

        action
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
        let mut refresh_clicked = false;
        drop(ui.horizontal(|ui| {
            drop(ui.label("Search"));
            drop(ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                refresh_clicked = ui.button("Refresh (Ctrl+R)").clicked();
                drop(
                    ui.add(
                        egui::TextEdit::singleline(&mut self.filter)
                            .id(egui::Id::new("search_box"))
                            .hint_text("Type to filter clips... (Ctrl+F)")
                            .desired_width(ui.available_width()),
                    ),
                );
            }));
        }));
        if refresh_clicked {
            if self.is_editing() {
                self.cancel_edit();
            }
            self.refresh();
        }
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
                        self.render_list_row(ui, clip);
                    }
                });
            self.scroll_to_selected = false;
        });
    }

    fn render_list_row(&mut self, ui: &mut egui::Ui, clip: &ClipEntryMetadata) {
        let preview = clip.preview.trim().replace('\n', " ");
        let label_text = if preview.is_empty() { format!("[{}]", clip.mime) } else { preview };
        let selected = self.selected == Some(clip.id);
        let mut clicked = false;

        drop(ui.horizontal(|ui| {
            ui.set_min_width(ui.available_width());
            self.render_list_prefix(ui, clip);

            let width = ui.available_width().max(40.0);
            let button =
                egui::Button::new(egui::RichText::new(label_text).color(ui.visuals().text_color()))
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
            let response =
                ui.add_sized([width, 34.0], button).on_hover_cursor(egui::CursorIcon::PointingHand);
            clicked = response.clicked();
            if self.scroll_to_selected && selected {
                response.scroll_to_me(Some(egui::Align::Center));
            }
            if response.double_clicked() {
                if self.is_editing() {
                    self.cancel_edit();
                }
                self.selected = Some(clip.id);
                self.pending_activate = true;
            }
        }));

        if clicked {
            if self.edit_state.as_ref().is_some_and(|state| state.id != clip.id) {
                self.cancel_edit();
            }
            self.selected = Some(clip.id);
        }
    }

    fn render_list_prefix(&self, ui: &mut egui::Ui, clip: &ClipEntryMetadata) {
        if clip.mime.type_() == mime::IMAGE {
            self.render_list_thumbnail(ui, clip.id);
        } else {
            let (_id, _rect) = ui.allocate_space(egui::vec2(36.0, 32.0));
        }
    }

    fn render_list_thumbnail(&self, ui: &mut egui::Ui, id: u64) {
        if let Some(PreviewData { content: PreviewContent::Image(image), .. }) =
            self.previews.get(&id)
        {
            let thumb = egui::Image::new(&image.texture)
                .fit_to_exact_size(egui::vec2(32.0, 32.0))
                .corner_radius(4.0);
            drop(ui.add_sized([36.0, 32.0], thumb));
        } else {
            drop(ui.add_sized([36.0, 24.0], egui::Label::new("[img]")));
        }
    }

    fn render_preview(&mut self, ui: &mut egui::Ui) {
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

                        let Some(metadata) = self.clips.iter().find(|clip| clip.id == selected)
                        else {
                            drop(ui.label("No clip selected"));
                            return;
                        };
                        let metadata = metadata.clone();

                        let loaded = self.previews.get(&selected).cloned();
                        Self::render_preview_metadata(ui, &metadata, loaded.as_ref());
                        ui.add_space(6.0);
                        drop(ui.separator());
                        ui.add_space(6.0);

                        let editing_this =
                            self.edit_state.as_ref().is_some_and(|state| state.id == selected);
                        if editing_this {
                            drop(
                                ui.label(
                                    egui::RichText::new(
                                        "[EDITING] Ctrl+E: save & exit   Esc: cancel",
                                    )
                                    .strong(),
                                ),
                            );
                            ui.add_space(6.0);
                            if let Some(state) = self.edit_state.as_mut() {
                                let response = ui.add(
                                    egui::TextEdit::multiline(&mut state.buffer)
                                        .id(egui::Id::new("clip_editor"))
                                        .desired_width(f32::INFINITY)
                                        .desired_rows(14)
                                        .lock_focus(true)
                                        .code_editor(),
                                );
                                if state.focus_requested {
                                    response.request_focus();
                                    state.focus_requested = false;
                                }
                            }
                            return;
                        }

                        match loaded {
                            Some(PreviewData { content: PreviewContent::Text(text), .. }) => {
                                self.render_text_preview(ui, selected, &text);
                            }
                            Some(PreviewData { content: PreviewContent::Image(image), .. }) => {
                                render_image_preview(ui, &image);
                            }
                            Some(PreviewData {
                                content: PreviewContent::Unavailable(err), ..
                            }) => {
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

    fn render_preview_metadata(
        ui: &mut egui::Ui,
        metadata: &ClipEntryMetadata,
        loaded: Option<&PreviewData>,
    ) {
        let type_name = match metadata.mime.type_() {
            mime::TEXT => "Text",
            mime::IMAGE => "Image",
            _ => "Other",
        };
        let timestamp = metadata
            .timestamp
            .to_offset(UtcOffset::current_local_offset().unwrap_or(UtcOffset::UTC))
            .format(&Rfc3339)
            .unwrap_or_else(|_| metadata.timestamp.to_string());
        let size = match loaded {
            Some(PreviewData { content: PreviewContent::Unavailable(_), .. }) => {
                String::from("Unavailable")
            }
            Some(data) => humansize::format_size(data.size_bytes, humansize::BINARY),
            None => String::from("Loading..."),
        };
        let dimensions = match loaded {
            Some(PreviewData { image_dimensions: Some([width, height]), .. }) => {
                Some(format!("{width} x {height}"))
            }
            Some(_) if metadata.mime.type_() == mime::IMAGE => Some(String::from("Unavailable")),
            None if metadata.mime.type_() == mime::IMAGE => Some(String::from("Loading...")),
            Some(_) | None => None,
        };

        let _grid = egui::Grid::new("preview-metadata").num_columns(2).spacing([12.0, 4.0]).show(
            ui,
            |ui| {
                Self::render_metadata_row(ui, "ID", &metadata.id.to_string());
                Self::render_metadata_row(ui, "Type", type_name);
                Self::render_metadata_row(ui, "MIME", metadata.mime.as_ref());
                Self::render_metadata_row(ui, "Kind", metadata.kind.as_str());
                if let Some(dimensions) = dimensions {
                    Self::render_metadata_row(ui, "Dimensions", &dimensions);
                }
                Self::render_metadata_row(ui, "Size", &size);
                Self::render_metadata_row(ui, "Time", &timestamp);
            },
        );
    }

    fn render_metadata_row(ui: &mut egui::Ui, label: &str, value: &str) {
        drop(ui.label(egui::RichText::new(label).strong()));
        drop(ui.add(egui::Label::new(value).wrap()));
        ui.end_row();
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

    fn render_actions(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        ui.add_space(6.0);
        drop(ui.separator());
        ui.add_space(6.0);
        drop(ui.horizontal(|ui| {
            let editing = self.is_editing();
            let can_edit = self
                .selected_metadata()
                .is_some_and(|metadata| metadata.mime.type_() == mime::TEXT);

            if ui.button("Delete (Del)").clicked() {
                if editing {
                    self.cancel_edit();
                }
                self.delete_selected();
            }
            if ui.button("Save As (Ctrl+S)").clicked() {
                self.save_selected();
            }
            let edit_label = if editing { "Done (Ctrl+E)" } else { "Edit (Ctrl+E)" };
            if ui.add_enabled(can_edit || editing, egui::Button::new(edit_label)).clicked() {
                self.toggle_edit(ctx);
            }

            drop(ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let promote = ui.add_enabled(
                    !editing,
                    egui::Button::new(egui::RichText::new("Promote (Enter)").strong()),
                );
                if promote.clicked() && self.promote_selected() {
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
