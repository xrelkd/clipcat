use std::collections::HashMap;

use clipcat_base::{ClipEntryMetadata, ClipboardContent, ClipboardWatcherState};
use clipcat_client::ClipEvent;
use eframe::egui;
use time::{UtcOffset, format_description::well_known::Rfc3339};
use tokio::sync::mpsc;

use crate::{
    cli::ManagerPage,
    config::SaveDialogBackend,
    daemon,
    manager::{
        fonts,
        icons::ActionIcons,
        preview::{PreviewContent, PreviewData, PreviewImage, render_image_preview},
        save_dialog,
    },
};

#[derive(Clone, Debug)]
struct DaemonStatus {
    server_endpoint: String,
    config_file: String,
    daemon_version: Option<String>,
    watcher_state: Option<ClipboardWatcherState>,
    clip_count: Option<usize>,
    last_error: Option<String>,
}

pub(super) struct ManagerLaunch {
    pub page: ManagerPage,
    pub server_endpoint: String,
    pub config_file: String,
}

/// Native manager window state.
pub(super) struct ManagerApp {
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
    subscription: mpsc::UnboundedReceiver<ClipEvent>,
    show_help: bool,
    icons: ActionIcons,
    page: ManagerPage,
    daemon_status: DaemonStatus,
}

#[expect(
    clippy::struct_excessive_bools,
    reason = "keyboard action flags are independent and kept explicit"
)]
#[derive(Default)]
struct InputAction {
    close: bool,
    force_close: bool,
    enter: bool,
    refresh: bool,
    focus_search: bool,
    delete: bool,
    save: bool,
    edit_toggle: bool,
    toggle_help: bool,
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

impl ManagerApp {
    /// Creates a new manager application.
    pub(super) fn new(
        cc: &eframe::CreationContext<'_>,
        client: daemon::Client,
        clips: Vec<ClipEntryMetadata>,
        save_dialog_backends: Vec<SaveDialogBackend>,
        subscription: mpsc::UnboundedReceiver<ClipEvent>,
        launch: ManagerLaunch,
    ) -> Self {
        fonts::configure_fonts(&cc.egui_ctx);
        fonts::configure_style(&cc.egui_ctx);
        let icons = ActionIcons::load(&cc.egui_ctx);
        let selected = clips.first().map(|clip| clip.id);
        let daemon_status = DaemonStatus {
            server_endpoint: launch.server_endpoint,
            config_file: launch.config_file,
            daemon_version: None,
            watcher_state: None,
            clip_count: Some(clips.len()),
            last_error: None,
        };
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
            subscription,
            show_help: false,
            icons,
            page: launch.page,
            daemon_status,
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

    fn refresh_daemon_status(&mut self) {
        self.daemon_status.clip_count = Some(self.clips.len());
        match self.client.get_version_blocking() {
            Ok(version) => {
                self.daemon_status.daemon_version = Some(version);
                self.daemon_status.last_error = None;
            }
            Err(err) => {
                self.daemon_status.last_error = Some(err.to_string());
            }
        }
        match self.client.get_watcher_state_blocking() {
            Ok(state) => {
                self.daemon_status.watcher_state = Some(state);
            }
            Err(err) => {
                self.daemon_status.last_error = Some(err.to_string());
            }
        }
        match self.client.get_length_blocking() {
            Ok(length) => {
                self.daemon_status.clip_count = Some(length);
            }
            Err(err) => {
                self.daemon_status.last_error = Some(err.to_string());
            }
        }
    }

    fn update_clips_page(&mut self, ctx: &egui::Context) -> bool {
        let mut filtered = self.filtered_clips();
        self.sync_selection(&filtered);
        if self.handle_input(ctx, &filtered) {
            return true;
        }
        if let Some(selected) = self.selected {
            self.ensure_preview(ctx, selected);
        }

        let panel = egui::CentralPanel::default().show(ctx, |ui| {
            let _layout = ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                self.render_actions(ctx, ui);

                let _content = ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                    self.render_header(ui, filtered.len());
                    self.render_tabs(ui);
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
        self.render_help(ctx);

        filtered = self.filtered_clips();
        self.sync_selection(&filtered);
        if self.pending_activate {
            self.pending_activate = false;
            if self.promote_selected() {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                return true;
            }
        }
        self.ensure_selected_preview(ctx);
        false
    }

    fn update_secondary_page(&mut self, ctx: &egui::Context) -> bool {
        let mut close = false;
        let mut force_close = false;
        let mut toggle_help = false;
        ctx.input(|input| {
            for event in &input.events {
                let egui::Event::Key { key, pressed: true, modifiers, .. } = event else {
                    continue;
                };
                let ctrl_or_cmd = modifiers.ctrl || modifiers.command;
                match key {
                    egui::Key::Escape => close = true,
                    egui::Key::W if ctrl_or_cmd => force_close = true,
                    egui::Key::Q if !ctrl_or_cmd && !modifiers.alt => close = true,
                    egui::Key::F1 => toggle_help = true,
                    egui::Key::Slash if !ctrl_or_cmd && modifiers.shift => {
                        toggle_help = true;
                    }
                    _ => {}
                }
            }
        });
        if toggle_help {
            self.show_help = !self.show_help;
        }
        if force_close || (close && !self.show_help) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return true;
        }
        if close && self.show_help {
            self.show_help = false;
        }

        if self.page == ManagerPage::Status
            && self.daemon_status.daemon_version.is_none()
            && self.daemon_status.last_error.is_none()
        {
            self.refresh_daemon_status();
        }
        let _panel = egui::CentralPanel::default().show(ctx, |ui| {
            let _content = ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                self.render_header(ui, self.clips.len());
                self.render_tabs(ui);
                match self.page {
                    ManagerPage::Status => self.render_status_page(ui),
                    ManagerPage::About => Self::render_about_page(ui),
                    ManagerPage::Clips => {}
                }
            });
        });
        self.render_help(ctx);
        false
    }

    fn render_tabs(&mut self, ui: &mut egui::Ui) {
        drop(ui.horizontal(|ui| {
            drop(ui.selectable_value(&mut self.page, ManagerPage::Clips, "Clips"));
            drop(ui.selectable_value(&mut self.page, ManagerPage::Status, "Status"));
            drop(ui.selectable_value(&mut self.page, ManagerPage::About, "About"));
        }));
        ui.add_space(6.0);
        drop(ui.separator());
        ui.add_space(6.0);
    }

    fn render_status_page(&mut self, ui: &mut egui::Ui) {
        let frame = egui::Frame::group(ui.style()).inner_margin(egui::Margin::same(12));
        let _frame = frame.show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            drop(ui.heading("Status"));
            ui.add_space(8.0);
            if ui.button("↻ Refresh status").clicked() {
                self.refresh_daemon_status();
            }
            ui.add_space(8.0);

            let watcher = self
                .daemon_status
                .watcher_state
                .map_or_else(|| String::from("Unknown"), |s| format!("{s:?}"));
            let version = self
                .daemon_status
                .daemon_version
                .clone()
                .unwrap_or_else(|| String::from("Unknown"));
            let clips = self
                .daemon_status
                .clip_count
                .map_or_else(|| String::from("Unknown"), |n| n.to_string());
            let last_error =
                self.daemon_status.last_error.clone().unwrap_or_else(|| String::from("-"));

            let _grid = egui::Grid::new("daemon-status-grid")
                .num_columns(2)
                .spacing([16.0, 8.0])
                .show(ui, |ui| {
                    for (k, v) in [
                        ("Daemon endpoint", self.daemon_status.server_endpoint.clone()),
                        ("Daemon version", version),
                        ("Watcher state", watcher),
                        ("Clips (daemon)", clips),
                        ("Config file", self.daemon_status.config_file.clone()),
                        ("Last error", last_error),
                    ] {
                        drop(ui.label(egui::RichText::new(k).strong()));
                        drop(ui.add(egui::Label::new(v).wrap()));
                        ui.end_row();
                    }
                });

            ui.add_space(12.0);
            if ui.button("Toggle watcher").clicked() {
                match self.client.toggle_watcher_blocking() {
                    Ok(state) => {
                        self.daemon_status.watcher_state = Some(state);
                        self.daemon_status.last_error = None;
                        self.status = format!("Watcher: {state:?}");
                    }
                    Err(err) => {
                        self.daemon_status.last_error = Some(err.to_string());
                        self.status = format!("Failed to toggle watcher: {err}");
                    }
                }
            }
        });
    }

    fn render_about_page(ui: &mut egui::Ui) {
        let frame = egui::Frame::group(ui.style()).inner_margin(egui::Margin::same(12));
        let _frame = frame.show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            drop(ui.heading("About"));
            ui.add_space(8.0);

            let version = clipcat_base::PROJECT_VERSION;
            let _grid =
                egui::Grid::new("about-grid").num_columns(2).spacing([16.0, 8.0]).show(ui, |ui| {
                    for (k, v) in [
                        ("Application", clipcat_base::PROJECT_NAME_WITH_INITIAL_CAPITAL.to_owned()),
                        ("GUI", format!("{} {version}", clipcat_base::GUI_PROGRAM_NAME)),
                        ("Description", "Clipboard manager GUI (manager + tray)".to_owned()),
                        ("License", "GPL-3.0-only".to_owned()),
                        ("Repository", "https://github.com/xrelkd/clipcat".to_owned()),
                        ("Build", crate::shadow::CLAP_LONG_VERSION.to_owned()),
                    ] {
                        drop(ui.label(egui::RichText::new(k).strong()));
                        drop(ui.add(egui::Label::new(v).wrap()));
                        ui.end_row();
                    }
                });
        });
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

        if action.toggle_help {
            self.show_help = !self.show_help;
        }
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
        if action.force_close {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return true;
        }
        if action.close {
            if self.show_help {
                self.show_help = false;
                return false;
            }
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
                let plain = !ctrl_or_cmd && !modifiers.alt;
                let can_vim = plain && !wants_keyboard && !editing;
                match key {
                    egui::Key::Escape => action.close = true,
                    egui::Key::W if ctrl_or_cmd => action.force_close = true,
                    egui::Key::Q if can_vim => action.close = true,
                    egui::Key::Enter if plain => action.enter = true,
                    egui::Key::ArrowDown | egui::Key::J if plain => action.delta += 1,
                    egui::Key::ArrowUp | egui::Key::K if plain => action.delta -= 1,
                    egui::Key::N if ctrl_or_cmd => action.delta += 1,
                    egui::Key::P if ctrl_or_cmd => action.delta -= 1,
                    egui::Key::U if ctrl_or_cmd => action.delta -= 10,
                    egui::Key::PageDown => action.delta += 10,
                    egui::Key::PageUp => action.delta -= 10,
                    egui::Key::Home => action.jump_first = true,
                    egui::Key::End => action.jump_last = true,
                    egui::Key::G if plain && modifiers.shift => action.jump_last = true,
                    egui::Key::G if plain && !modifiers.shift && can_vim => {
                        action.jump_first = true;
                    }
                    egui::Key::Delete if plain => action.delete = true,
                    egui::Key::D if ctrl_or_cmd => action.delete = true,
                    egui::Key::X if can_vim => action.delete = true,
                    egui::Key::S if ctrl_or_cmd => action.save = true,
                    egui::Key::E if ctrl_or_cmd => action.edit_toggle = true,
                    egui::Key::I if can_vim => action.edit_toggle = true,
                    egui::Key::R if ctrl_or_cmd => action.refresh = true,
                    egui::Key::F5 => action.refresh = true,
                    egui::Key::F if ctrl_or_cmd => action.focus_search = true,
                    egui::Key::Slash if can_vim && !modifiers.shift => action.focus_search = true,
                    egui::Key::Slash if can_vim && modifiers.shift => action.toggle_help = true,
                    egui::Key::F1 => action.toggle_help = true,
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
        }

        action
    }

    fn render_header(&self, ui: &mut egui::Ui, clip_count: usize) {
        drop(ui.vertical_centered(|ui| {
            drop(ui.heading("Clipcat"));
        }));
        drop(ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
            let status = if self.status.is_empty() {
                format!("{clip_count} clips")
            } else {
                format!("{clip_count} clips · {}", self.status)
            };
            drop(ui.small(status));
        }));
        ui.add_space(4.0);
    }

    fn render_toolbar(&mut self, ui: &mut egui::Ui) {
        let mut refresh_clicked = false;
        let mut toggle_help_clicked = false;
        drop(ui.horizontal(|ui| {
            drop(ui.label("Search"));
            drop(ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let help_btn = if let Some(icon) = self.icons.help.as_ref() {
                    ui.add(
                        egui::Button::image(
                            egui::Image::new(icon).fit_to_exact_size(egui::vec2(14.0, 14.0)),
                        )
                        .small(),
                    )
                } else {
                    ui.small_button("?")
                };
                toggle_help_clicked = help_btn.on_hover_text("Keyboard shortcuts (F1)").clicked();

                refresh_clicked =
                    Self::action_button(ui, self.icons.refresh.as_ref(), "Refresh", true, false)
                        .on_hover_text("Refresh clips (Ctrl+R / F5)")
                        .clicked();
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
        if toggle_help_clicked {
            self.show_help = !self.show_help;
        }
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

    fn action_button(
        ui: &mut egui::Ui,
        icon: Option<&egui::TextureHandle>,
        label: &str,
        enabled: bool,
        strong: bool,
    ) -> egui::Response {
        let text =
            if strong { egui::RichText::new(label).strong() } else { egui::RichText::new(label) };
        let button = if let Some(icon) = icon {
            egui::Button::image_and_text(
                egui::Image::new(icon).fit_to_exact_size(egui::vec2(16.0, 16.0)),
                text,
            )
        } else {
            egui::Button::new(text)
        };
        ui.add_enabled(enabled, button)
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

            let delete = Self::action_button(ui, self.icons.delete.as_ref(), "Delete", true, false)
                .on_hover_text("Delete selected clip (Del / Ctrl+D)");
            if delete.clicked() {
                if editing {
                    self.cancel_edit();
                }
                self.delete_selected();
            }

            let save = Self::action_button(ui, self.icons.save.as_ref(), "Save As", true, false)
                .on_hover_text("Save selected clip to file (Ctrl+S)");
            if save.clicked() {
                self.save_selected();
            }

            let edit_label = if editing { "Done" } else { "Edit" };
            let edit_hint = if editing {
                "Save changes and exit edit mode (Ctrl+E)"
            } else {
                "Edit selected text clip (Ctrl+E)"
            };
            let edit = Self::action_button(
                ui,
                self.icons.edit.as_ref(),
                edit_label,
                can_edit || editing,
                false,
            )
            .on_hover_text(edit_hint);
            if edit.clicked() {
                self.toggle_edit(ctx);
            }

            drop(ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let promote =
                    Self::action_button(ui, self.icons.promote.as_ref(), "Promote", !editing, true)
                        .on_hover_text("Promote selected clip to clipboard (Enter)");
                if promote.clicked() && self.promote_selected() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }));
        }));
    }

    fn apply_subscription_events(&mut self, ctx: &egui::Context) {
        let mut changed = false;
        while let Ok(event) = self.subscription.try_recv() {
            changed = true;
            match event {
                ClipEvent::Inserted { metadata } => {
                    drop(self.previews.remove(&metadata.id));
                    self.clips.retain(|clip| clip.id != metadata.id);
                    self.clips.insert(0, metadata);
                }
                ClipEvent::Removed { id } => {
                    self.clips.retain(|clip| clip.id != id);
                    drop(self.previews.remove(&id));
                    if self.edit_state.as_ref().is_some_and(|state| state.id == id) {
                        self.edit_state = None;
                        self.status = String::from("Edited clip was removed");
                    }
                }
                ClipEvent::BatchRemoved { ids } => {
                    for id in ids {
                        self.clips.retain(|clip| clip.id != id);
                        drop(self.previews.remove(&id));
                        if self.edit_state.as_ref().is_some_and(|state| state.id == id) {
                            self.edit_state = None;
                            self.status = String::from("Edited clip was removed");
                        }
                    }
                }
                ClipEvent::Cleared => {
                    self.clips.clear();
                    self.previews.clear();
                    if self.is_editing() {
                        self.edit_state = None;
                    }
                }
                ClipEvent::Marked { .. } => {}
                ClipEvent::Replaced { old_id, new_metadata } => {
                    let new_id = new_metadata.id;
                    self.clips.retain(|clip| clip.id != old_id && clip.id != new_id);
                    drop(self.previews.remove(&old_id));
                    drop(self.previews.remove(&new_id));
                    self.clips.insert(0, new_metadata);
                    if self.selected == Some(old_id) {
                        self.selected = Some(new_id);
                    }
                    if self.edit_state.as_ref().is_some_and(|state| state.id == old_id) {
                        self.edit_state = None;
                        self.status = String::from("Edited clip was replaced");
                    }
                }
            }
        }

        if changed {
            self.clips.sort_by_key(|clip| std::cmp::Reverse(clip.timestamp));
            if let Some(selected) = self.selected {
                if !self.clips.iter().any(|clip| clip.id == selected) {
                    self.selected = self.clips.first().map(|clip| clip.id);
                }
            } else {
                self.selected = self.clips.first().map(|clip| clip.id);
            }
            ctx.request_repaint();
        }
    }

    fn render_help(&mut self, ctx: &egui::Context) {
        if !self.show_help {
            return;
        }
        let mut open = self.show_help;
        let _window = egui::Window::new("Keyboard Shortcuts")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                let _grid = egui::Grid::new("help-shortcuts")
                    .num_columns(2)
                    .spacing([20.0, 6.0])
                    .show(ui, |ui| {
                        for (key, action) in [
                            ("Enter", "Promote selected clip"),
                            ("Ctrl+E / i", "Edit text clip / save & exit edit"),
                            ("Esc", "Cancel edit, or close manager"),
                            ("Ctrl+W / q", "Close manager"),
                            ("Ctrl+S", "Save selected clip as file"),
                            ("Del / Ctrl+D / x", "Delete selected clip"),
                            ("Ctrl+R / F5", "Refresh clips"),
                            ("Ctrl+F / /", "Focus search"),
                            ("j / k / ↑ / ↓ / Ctrl+N / Ctrl+P", "Move selection"),
                            ("PageDown / PageUp / Ctrl+U", "Move selection by page"),
                            ("g / G / Home / End", "Jump to first / last"),
                            ("F1 / ?", "Toggle this help"),
                        ] {
                            drop(ui.label(egui::RichText::new(key).strong()));
                            drop(ui.label(action));
                            ui.end_row();
                        }
                    });
                ui.add_space(8.0);
                drop(ui.small("Tip: hover buttons to see shortcuts."));
            });
        self.show_help = open;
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

impl eframe::App for ManagerApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.apply_subscription_events(ctx);
        ctx.request_repaint_after(std::time::Duration::from_millis(250));

        if self.page == ManagerPage::Clips {
            let _closed = self.update_clips_page(ctx);
        } else {
            let _closed = self.update_secondary_page(ctx);
        }
    }
}
