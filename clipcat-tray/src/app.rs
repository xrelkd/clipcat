use clipcat_base::{ClipEntryMetadata, ClipboardKind};
use clipcat_client::{Client, Clips};
use eframe::egui;
use tokio::runtime::Runtime;

use crate::config::Config;

pub struct PickerApp {
    config: Config,
    clips: Vec<ClipEntryMetadata>,
    filter: String,
    status: String,
}

impl PickerApp {
    pub const fn new(
        _cc: &eframe::CreationContext<'_>,
        config: Config,
        clips: Vec<ClipEntryMetadata>,
    ) -> Self {
        Self { config, clips, filter: String::new(), status: String::new() }
    }

    fn refresh(&mut self) {
        match Runtime::new() {
            Ok(runtime) => {
                self.clips = runtime.block_on(async {
                    let Ok(client) = build_client(&self.config).await else {
                        return Vec::new();
                    };
                    client.list(self.config.preview_length).await.unwrap_or_default()
                });
                self.status.clear();
            }
            Err(err) => {
                self.status = format!("Failed to create runtime: {err}");
            }
        }
    }

    fn promote(&mut self, id: u64) -> bool {
        match Runtime::new() {
            Ok(runtime) => {
                let result = runtime.block_on(async {
                    let client = build_client(&self.config).await.map_err(|err| err.to_string())?;
                    client.mark(id, ClipboardKind::Clipboard).await.map_err(|err| err.to_string())
                });
                match result {
                    Ok(_) => true,
                    Err(err) => {
                        self.status = format!("Failed to promote clip: {err}");
                        false
                    }
                }
            }
            Err(err) => {
                self.status = format!("Failed to create runtime: {err}");
                false
            }
        }
    }
}

impl eframe::App for PickerApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let panel = egui::CentralPanel::default().show(ctx, |ui| {
            drop(ui.heading("Clipcat"));
            let _search = ui.horizontal(|ui| {
                drop(ui.label("Search:"));
                let _response = ui.text_edit_singleline(&mut self.filter);
                if ui.button("Refresh").clicked() {
                    self.refresh();
                }
            });

            if !self.status.is_empty() {
                drop(ui.label(&self.status));
            }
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

            if let Some(id) = selected_id
                && self.promote(id)
            {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }

            drop(ui.separator());
            let _buttons = ui.horizontal(|ui| {
                if ui.button("Close").clicked() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });
        });
        drop(panel);
    }
}

async fn build_client(config: &Config) -> Result<Client, clipcat_client::Error> {
    Client::builder()
        .grpc_endpoint(config.server_endpoint.clone())
        .access_token(config.access_token())
        .max_decoding_message_size(config.grpc_max_message_size)
        .build()
        .await
}
