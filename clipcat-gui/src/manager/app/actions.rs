use clipcat_base::{ClipEntryMetadata, ClipboardContent};
use clipcat_client::ClipEvent;
use eframe::egui;

use crate::manager::{
    app::{ClipSortKey, EditState, ManagerApp, SortDirection},
    preview::{PreviewContent, PreviewData, PreviewImage},
    save_dialog,
};

impl ManagerApp {
    pub(super) fn refresh(&mut self) {
        match self.client.list_blocking() {
            Ok(mut clips) => {
                Self::sort_clips_with(clips.as_mut_slice(), self.sort_key, self.sort_direction);
                self.clips = clips;
                self.daemon_status.clip_count = Some(self.clips.len());
                self.daemon_status.last_error = None;
                if self.daemon_status.daemon_version.is_none()
                    && let Ok(version) = self.client.get_version_blocking()
                {
                    self.daemon_status.daemon_version = Some(version);
                }
                self.status.clear();
            }
            Err(err) => {
                let message = err.to_string();
                self.status = format!("Failed to refresh clips: {message}");
                self.daemon_status.last_error = Some(message);
            }
        }
        if let Some(selected) = self.selected {
            if !self.clips.iter().any(|clip| clip.id == selected) {
                self.selected = self.clips.first().map(|clip| clip.id);
            }
        } else {
            self.selected = self.clips.first().map(|clip| clip.id);
        }
    }

    pub(super) fn promote_selected(&mut self) -> bool {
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

    pub(super) fn delete_selected(&mut self) {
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

    pub(super) fn save_selected(&mut self) {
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
            ClipboardContent::Image { mime, .. } => match entry.encoded() {
                Ok(data) => {
                    let ext = match mime.subtype().as_str() {
                        "jpeg" => "jpg",
                        ext => ext,
                    };
                    (format!("clip-{id}.{ext}"), data)
                }
                Err(err) => {
                    self.status = format!("Failed to encode image for save: {err}");
                    return;
                }
            },
        };

        self.status = match save_dialog::pick_save_path(&default_name, &self.save_dialog_backends) {
            save_dialog::SavePathSelection::Selected(path) => match std::fs::write(&path, bytes) {
                Ok(()) => format!("Saved to {}", path.display()),
                Err(err) => format!("Failed to save file: {err}"),
            },
            save_dialog::SavePathSelection::Cancelled => String::from("Save cancelled"),
            save_dialog::SavePathSelection::Unavailable { tried } => {
                if tried.is_empty() {
                    String::from("No save dialog backend configured")
                } else {
                    format!("No save dialog backend available (tried: {})", tried.join(", "))
                }
            }
        };
    }

    pub(super) fn refresh_daemon_status(&mut self) {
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

    pub(super) fn selected_metadata(&self) -> Option<&ClipEntryMetadata> {
        let id = self.selected?;
        self.clips.iter().find(|clip| clip.id == id)
    }

    pub(super) const fn is_editing(&self) -> bool { self.edit_state.is_some() }

    pub(super) fn begin_edit(&mut self, ctx: &egui::Context) {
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

    pub(super) fn cancel_edit(&mut self) {
        if self.edit_state.take().is_some() {
            self.status = String::from("Edit cancelled");
        }
    }

    pub(super) fn save_edit(&mut self) {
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

    pub(super) fn toggle_edit(&mut self, ctx: &egui::Context) {
        if self.is_editing() {
            self.save_edit();
        } else {
            self.begin_edit(ctx);
        }
    }

    pub(super) fn ensure_preview(&mut self, ctx: &egui::Context, id: u64) {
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
                    ClipboardContent::Image { width, height, bytes, .. } => {
                        match image::load_from_memory(bytes.as_ref()) {
                            Ok(img) => {
                                let rgba = img.to_rgba8();
                                let (w, h) = rgba.dimensions();
                                let dimensions = [w as usize, h as usize];
                                let color = egui::ColorImage::from_rgba_unmultiplied(
                                    [w as usize, h as usize],
                                    rgba.as_raw(),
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
                            Err(err) => PreviewData {
                                content: PreviewContent::Text(format!(
                                    "<failed to decode image: {err}>"
                                )),
                                size_bytes,
                                image_dimensions: Some([*width, *height]),
                            },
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

    pub(super) fn filtered_clips(&self) -> Vec<ClipEntryMetadata> {
        let filter = self.filter.to_lowercase();
        let mut clips: Vec<ClipEntryMetadata> = self
            .clips
            .iter()
            .filter(|clip| {
                if !self.type_filter.matches(clip) {
                    return false;
                }
                if filter.is_empty() {
                    return true;
                }
                let preview = clip.preview.trim().replace('\n', " ");
                preview.to_lowercase().contains(&filter)
                    || clip.mime.to_string().to_lowercase().contains(&filter)
            })
            .cloned()
            .collect();
        self.sort_clips(&mut clips);
        clips
    }

    pub(super) fn sort_clips(&self, clips: &mut [ClipEntryMetadata]) {
        Self::sort_clips_with(clips, self.sort_key, self.sort_direction);
    }

    pub(super) fn sort_clips_with(
        clips: &mut [ClipEntryMetadata],
        sort_key: ClipSortKey,
        sort_direction: SortDirection,
    ) {
        clips.sort_by(|a, b| {
            let ordering = match sort_key {
                ClipSortKey::Timestamp => a.timestamp.cmp(&b.timestamp),
                ClipSortKey::Type => a
                    .mime
                    .essence_str()
                    .to_lowercase()
                    .cmp(&b.mime.essence_str().to_lowercase())
                    .then_with(|| {
                        a.preview.trim().to_lowercase().cmp(&b.preview.trim().to_lowercase())
                    })
                    .then_with(|| a.timestamp.cmp(&b.timestamp)),

                ClipSortKey::Content => a
                    .preview
                    .trim()
                    .to_lowercase()
                    .cmp(&b.preview.trim().to_lowercase())
                    .then_with(|| a.mime.essence_str().cmp(b.mime.essence_str()))
                    .then_with(|| a.timestamp.cmp(&b.timestamp)),
            };
            match sort_direction {
                SortDirection::Ascending => ordering,
                SortDirection::Descending => ordering.reverse(),
            }
        });
    }

    pub(super) fn move_selection(&mut self, clips: &[ClipEntryMetadata], delta: isize) {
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

    pub(super) fn select_index(&mut self, clips: &[ClipEntryMetadata], index: usize) {
        self.selected = clips.get(index).map(|clip| clip.id);
    }

    pub(super) fn sync_selection(&mut self, filtered: &[ClipEntryMetadata]) {
        if let Some(selected) = self.selected {
            if !filtered.iter().any(|clip| clip.id == selected) {
                self.selected = filtered.first().map(|clip| clip.id);
            }
        } else {
            self.selected = filtered.first().map(|clip| clip.id);
        }
    }

    pub(super) fn apply_subscription_events(&mut self, ctx: &egui::Context) {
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
            let mut clips = std::mem::take(&mut self.clips);
            Self::sort_clips_with(clips.as_mut_slice(), self.sort_key, self.sort_direction);
            self.clips = clips;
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

    pub(super) fn ensure_selected_preview(&mut self, ctx: &egui::Context) {
        if let Some(selected) = self.selected {
            let missing = !self.previews.contains_key(&selected);
            if missing {
                self.ensure_preview(ctx, selected);
                ctx.request_repaint();
            }
        }
    }

    pub(super) fn apply_control_commands(&mut self, ctx: &egui::Context) {
        let mut focus = false;
        while let Ok(command) = self.control_rx.try_recv() {
            match command {
                crate::manager::control::ControlCommand::Show { page } => {
                    self.page = page;
                    self.show_help = false;
                    focus = true;
                }
            }
        }

        if focus {
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            // `Focus` is ignored on Wayland; request user attention as a
            // neutral fallback so compositors can highlight the window
            // (decoration/taskbar) when activation is denied.
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(
                egui::UserAttentionType::Informational,
            ));
            ctx.request_repaint();
        }
    }
}
