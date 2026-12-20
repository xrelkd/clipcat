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
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        config: Config,
        clips: Vec<ClipEntryMetadata>,
    ) -> Self {
        configure_fonts(&cc.egui_ctx);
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
        drop(
            fonts
                .font_data
                .insert(name.clone(), std::sync::Arc::new(egui::FontData::from_owned(data))),
        );

        if let Some(family) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
            family.push(name.clone());
        }
        if let Some(family) = fonts.families.get_mut(&egui::FontFamily::Monospace) {
            family.push(name);
        }
    }

    ctx.set_fonts(fonts);
}

fn load_fallback_fonts() -> Vec<(std::path::PathBuf, Vec<u8>)> {
    let mut loaded: Vec<(std::path::PathBuf, Vec<u8>)> = Vec::new();
    let mut seen: std::collections::HashSet<std::path::PathBuf> = std::collections::HashSet::new();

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

fn load_font_from_fontconfig_lang(lang: &str) -> Option<(std::path::PathBuf, Vec<u8>)> {
    let pattern = format!(":lang={lang}");
    let output = std::process::Command::new("fc-list")
        .args([pattern.as_str(), "file", "style"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut candidates: Vec<(u8, std::path::PathBuf)> = Vec::new();
    for line in stdout.lines() {
        let Some((path_part, style_part)) = line.split_once(':') else {
            continue;
        };
        let path = std::path::PathBuf::from(path_part.trim());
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

fn load_fallback_font_from_font_dirs() -> Option<(std::path::PathBuf, Vec<u8>)> {
    for dir in font_search_dirs() {
        if let Some(found) = find_font_in_dir(&dir) {
            return Some(found);
        }
    }
    None
}

fn font_search_dirs() -> Vec<std::path::PathBuf> {
    let mut dirs = Vec::new();

    if let Some(data_home) = std::env::var_os("XDG_DATA_HOME") {
        dirs.push(std::path::PathBuf::from(data_home).join("fonts"));
    }
    if let Some(home) = std::env::var_os("HOME") {
        let home = std::path::PathBuf::from(home);
        dirs.push(home.join(".local/share/fonts"));
        dirs.push(home.join(".fonts"));
    }
    if let Some(data_dirs) = std::env::var_os("XDG_DATA_DIRS") {
        for dir in std::env::split_paths(&data_dirs) {
            dirs.push(dir.join("fonts"));
        }
    }

    dirs.push(std::path::PathBuf::from("/usr/local/share/fonts"));
    dirs.push(std::path::PathBuf::from("/usr/share/fonts"));

    dirs
}

fn find_font_in_dir(dir: &std::path::Path) -> Option<(std::path::PathBuf, Vec<u8>)> {
    let entries = std::fs::read_dir(dir).ok()?;
    let mut stack: Vec<std::path::PathBuf> =
        entries.filter_map(Result::ok).map(|e| e.path()).collect();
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

fn is_supported_font_file(path: &std::path::Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("ttf") || ext.eq_ignore_ascii_case("otf"))
}
