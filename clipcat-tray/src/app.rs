use std::sync::mpsc::Receiver;

use clipcat_base::ClipEntryMetadata;
use eframe::egui;
use tokio::sync::mpsc::UnboundedSender;

use crate::{Command, UiEvent};

pub struct PickerApp {
    ui_rx: Receiver<UiEvent>,
    command_tx: UnboundedSender<Command>,
    clips: Vec<ClipEntryMetadata>,
    filter: String,
    visible: bool,
}

impl PickerApp {
    pub const fn new(
        _cc: &eframe::CreationContext<'_>,
        ui_rx: Receiver<UiEvent>,
        command_tx: UnboundedSender<Command>,
    ) -> Self {
        Self { ui_rx, command_tx, clips: Vec::new(), filter: String::new(), visible: false }
    }
}

impl eframe::App for PickerApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        while let Ok(event) = self.ui_rx.try_recv() {
            match event {
                UiEvent::ShowWindow => {
                    self.visible = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
                UiEvent::SetClips(clips) => {
                    self.clips = clips;
                }
            }
        }

        if ctx.input(|i| i.viewport().close_requested()) && self.visible {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.visible = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        }

        if !self.visible {
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
            return;
        }

        let panel = egui::CentralPanel::default().show(ctx, |ui| {
            drop(ui.heading("Clipcat"));
            let _search = ui.horizontal(|ui| {
                drop(ui.label("Search:"));
                let _response = ui.text_edit_singleline(&mut self.filter);
                if ui.button("Refresh").clicked() {
                    drop(self.command_tx.send(Command::Refresh));
                }
            });
            drop(ui.separator());

            let filter = self.filter.to_lowercase();
            let mut selected_id: Option<u64> = None;

            let _scroll = egui::ScrollArea::vertical().auto_shrink([false; 2]).show(ui, |ui| {
                for clip in &self.clips {
                    let preview = clip.preview.trim().replace('\n', " ");
                    if !filter.is_empty() && !preview.to_lowercase().contains(&filter) {
                        continue;
                    }

                    let label = format!("[{}] {}", clip.id, preview);
                    if ui.selectable_label(false, label).clicked() {
                        selected_id = Some(clip.id);
                    }
                }
            });

            if let Some(id) = selected_id {
                drop(self.command_tx.send(Command::Promote(id)));
                self.visible = false;
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            }

            drop(ui.separator());
            let _buttons = ui.horizontal(|ui| {
                if ui.button("Hide").clicked() {
                    self.visible = false;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
                }
                if ui.button("Quit").clicked() {
                    drop(self.command_tx.send(Command::Quit));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });
        });
        drop(panel);

        ctx.request_repaint_after(std::time::Duration::from_millis(200));
    }
}
