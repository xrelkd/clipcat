use std::sync::mpsc as std_mpsc;

use clipcat_base::{ClipEntryMetadata, ClipboardContent};
use clipcat_client::ClipEvent;
use eframe::egui;

use crate::{
    cli::ManagerPage,
    manager::{
        app::{ClipSortKey, EditState, ManagerApp, PendingSave, SaveJobResult, SortDirection},
        preview::{ImageZoomState, PreviewContent, PreviewData, PreviewImage},
        save_dialog,
    },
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

    pub(super) fn poll_pending_save(&mut self) {
        let Some(pending) = &self.pending_save else {
            return;
        };

        match pending.rx.try_recv() {
            Ok(SaveJobResult::Saved(path)) => {
                self.status = format!("Saved to {}", path.display());
                self.pending_save = None;
            }
            Ok(SaveJobResult::Cancelled) => {
                self.status = String::from("Save cancelled");
                self.pending_save = None;
            }
            Ok(SaveJobResult::Unavailable { tried }) => {
                self.status = if tried.is_empty() {
                    String::from("No save dialog backend configured")
                } else {
                    format!("No save dialog backend available (tried: {})", tried.join(", "))
                };
                self.pending_save = None;
            }
            Ok(SaveJobResult::Failed(err)) => {
                self.status = err;
                self.pending_save = None;
            }
            Err(std_mpsc::TryRecvError::Empty) => {}
            Err(std_mpsc::TryRecvError::Disconnected) => {
                self.status = String::from("Save task ended unexpectedly");
                self.pending_save = None;
            }
        }
    }

    pub(super) fn save_selected(&mut self) {
        if self.pending_save.is_some() {
            self.status = String::from("Save dialog is already open");
            return;
        }

        let Some(id) = self.selected else {
            self.status = String::from("No clip selected");
            return;
        };

        let client = self.client.clone();
        let backends = self.save_dialog_backends.clone();
        let runtime_handle = self.runtime_handle.clone();
        let (tx, rx) = std_mpsc::channel();
        self.pending_save = Some(PendingSave { rx });
        self.status = String::from("Opening save dialog...");

        drop(std::thread::spawn(move || {
            let result = run_save_job(&client, id, &backends, &runtime_handle);
            drop(tx.send(result));
        }));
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

    pub(super) fn ensure_list_thumbnails(
        &mut self,
        ctx: &egui::Context,
        clips: &[ClipEntryMetadata],
    ) {
        // Bound per-frame loads because preview loading uses blocking gRPC calls and full
        // image decoding; thumbnails then appear progressively as frames are painted.
        const MAX_LOADS_PER_FRAME: usize = 2;
        let mut loaded = 0;
        for clip in clips {
            if clip.mime.type_() != mime::IMAGE || self.previews.contains_key(&clip.id) {
                continue;
            }
            self.ensure_preview(ctx, clip.id);
            loaded += 1;
            if loaded >= MAX_LOADS_PER_FRAME {
                break;
            }
        }
        if loaded > 0 {
            ctx.request_repaint();
        }
    }

    pub(super) fn toggle_image_zoom(&mut self, ctx: &egui::Context) {
        if self.image_zoom.is_some() {
            self.image_zoom = None;
            return;
        }
        let Some(selected) = self.selected else {
            self.status = String::from("No clip selected");
            return;
        };
        let is_image = self
            .clips
            .iter()
            .find(|clip| clip.id == selected)
            .is_some_and(|clip| clip.mime.type_() == mime::IMAGE);
        if !is_image {
            self.status = String::from("Only image clips can be enlarged");
            return;
        }
        if !self.previews.contains_key(&selected) {
            self.ensure_preview(ctx, selected);
        }
        match self.previews.get(&selected) {
            Some(PreviewData { content: PreviewContent::Image(_), .. }) => {
                self.image_zoom = Some(ImageZoomState::default());
            }
            Some(PreviewData { content: PreviewContent::Unavailable(err), .. }) => {
                self.status = format!("Cannot enlarge image: {err}");
            }
            _ => {
                self.status = String::from("Image preview is not available");
            }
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
        let compare = |a: &ClipEntryMetadata, b: &ClipEntryMetadata| {
            let ordering = match sort_key {
                ClipSortKey::Timestamp => a.timestamp.cmp(&b.timestamp),
                ClipSortKey::Index => a.id.cmp(&b.id),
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
            }
            .then_with(|| a.id.cmp(&b.id));
            match sort_direction {
                SortDirection::Ascending => ordering,
                SortDirection::Descending => ordering.reverse(),
            }
        };
        clips.sort_by(compare);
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
        let mut switched_to_status = false;
        while let Ok(command) = self.control_rx.try_recv() {
            match command {
                crate::manager::control::ControlCommand::Show { page } => {
                    if self.page != page && page == ManagerPage::Status {
                        switched_to_status = true;
                    }
                    self.page = page;
                    self.show_help = false;
                    focus = true;
                }
            }
        }

        if switched_to_status {
            self.refresh_daemon_status();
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

fn run_save_job(
    client: &crate::daemon::Client,
    id: u64,
    backends: &[crate::config::SaveDialogBackend],
    runtime_handle: &tokio::runtime::Handle,
) -> SaveJobResult {
    let entry = match client.get_blocking(id) {
        Ok(entry) => entry,
        Err(err) => return SaveJobResult::Failed(format!("Failed to load clip for save: {err}")),
    };

    let (default_name, bytes): (String, Vec<u8>) = match entry.content() {
        ClipboardContent::Plaintext(text) => (format!("clip-{id}.txt"), text.as_bytes().to_vec()),
        ClipboardContent::Image { mime, .. } => match entry.encoded() {
            Ok(data) => {
                let ext = match mime.subtype().as_str() {
                    "jpeg" => "jpg",
                    ext => ext,
                };
                (format!("clip-{id}.{ext}"), data)
            }
            Err(err) => {
                return SaveJobResult::Failed(format!("Failed to encode image for save: {err}"));
            }
        },
    };

    match save_dialog::pick_save_path(&default_name, backends, runtime_handle) {
        save_dialog::SavePathSelection::Selected(path) => match std::fs::write(&path, bytes) {
            Ok(()) => SaveJobResult::Saved(path),
            Err(err) => SaveJobResult::Failed(format!("Failed to save file: {err}")),
        },
        save_dialog::SavePathSelection::Cancelled => SaveJobResult::Cancelled,
        save_dialog::SavePathSelection::Unavailable { tried } => {
            SaveJobResult::Unavailable { tried }
        }
    }
}

#[cfg(test)]
mod tests {
    use clipcat_base::ClipboardKind;
    use time::macros::datetime;

    use super::{ClipEntryMetadata, ClipSortKey, ManagerApp, SortDirection};

    fn metadata(id: u64, timestamp: time::OffsetDateTime, preview: &str) -> ClipEntryMetadata {
        ClipEntryMetadata {
            id,
            kind: ClipboardKind::Clipboard,
            timestamp,
            mime: mime::TEXT_PLAIN_UTF_8,
            preview: String::from(preview),
        }
    }

    #[test]
    fn sort_by_index_orders_by_clip_id() {
        let mut clips = vec![
            metadata(3, datetime!(2026-01-01 00:00:03 UTC), "c"),
            metadata(1, datetime!(2026-01-01 00:00:01 UTC), "a"),
            metadata(2, datetime!(2026-01-01 00:00:02 UTC), "b"),
        ];
        ManagerApp::sort_clips_with(&mut clips, ClipSortKey::Index, SortDirection::Ascending);
        assert_eq!(clips.iter().map(|clip| clip.id).collect::<Vec<_>>(), vec![1, 2, 3]);

        ManagerApp::sort_clips_with(&mut clips, ClipSortKey::Index, SortDirection::Descending);
        assert_eq!(clips.iter().map(|clip| clip.id).collect::<Vec<_>>(), vec![3, 2, 1]);
    }

    #[test]
    fn sort_by_index_ignores_timestamps() {
        let mut clips = vec![
            metadata(1, datetime!(2026-01-03 00:00:00 UTC), "new"),
            metadata(3, datetime!(2026-01-01 00:00:00 UTC), "old"),
            metadata(2, datetime!(2026-01-02 00:00:00 UTC), "mid"),
        ];
        ManagerApp::sort_clips_with(&mut clips, ClipSortKey::Index, SortDirection::Ascending);
        assert_eq!(clips.iter().map(|clip| clip.id).collect::<Vec<_>>(), vec![1, 2, 3]);
    }

    #[test]
    fn sort_by_timestamp_breaks_equal_timestamp_ties_by_id() {
        let timestamp = datetime!(2026-01-01 00:00:00 UTC);
        let mut clips = vec![metadata(5, timestamp, "five"), metadata(2, timestamp, "two")];
        ManagerApp::sort_clips_with(&mut clips, ClipSortKey::Timestamp, SortDirection::Ascending);
        assert_eq!(clips.iter().map(|clip| clip.id).collect::<Vec<_>>(), vec![2, 5]);
    }
}
