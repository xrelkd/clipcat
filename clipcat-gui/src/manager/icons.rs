use std::path::PathBuf;

use eframe::egui;

const EMBEDDED_WINDOW_ICON_PNG: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../assets/icons/hicolor/128x128/apps/clipcat.png"
));

#[derive(Clone)]
pub(super) struct ActionIcons {
    pub(super) refresh: Option<egui::TextureHandle>,
    pub(super) promote: Option<egui::TextureHandle>,
    pub(super) edit: Option<egui::TextureHandle>,
    pub(super) save: Option<egui::TextureHandle>,
    pub(super) delete: Option<egui::TextureHandle>,
    pub(super) help: Option<egui::TextureHandle>,
    pub(super) logo: Option<egui::TextureHandle>,
}

impl ActionIcons {
    pub(super) fn load(ctx: &egui::Context) -> Self {
        Self {
            refresh: load_first(ctx, "icon-refresh", &["view-refresh", "reload", "system-reboot"]),
            promote: load_first(
                ctx,
                "icon-promote",
                &["edit-copy", "edit-paste", "emblem-documents"],
            ),
            edit: load_first(
                ctx,
                "icon-edit",
                &["document-edit", "accessories-text-editor", "gtk-edit"],
            ),
            save: load_first(
                ctx,
                "icon-save",
                &["document-save-as", "document-save", "media-floppy"],
            ),
            delete: load_first(ctx, "icon-delete", &["edit-delete", "user-trash", "trash-empty"]),
            help: load_first(ctx, "icon-help", &["help-about", "help-browser", "dialog-question"]),
            logo: load_embedded_logo(ctx),
        }
    }
}

fn load_embedded_logo(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    let image = image::load_from_memory(EMBEDDED_WINDOW_ICON_PNG).ok()?.into_rgba8();
    let (width, height) = image.dimensions();
    let color =
        egui::ColorImage::from_rgba_unmultiplied([width as usize, height as usize], image.as_raw());
    Some(ctx.load_texture("logo-clipcat", color, egui::TextureOptions::LINEAR))
}

fn load_first(
    ctx: &egui::Context,
    texture_id: &str,
    names: &[&str],
) -> Option<egui::TextureHandle> {
    for name in names {
        if let Some(texture) = load_named_icon(ctx, texture_id, name) {
            return Some(texture);
        }
    }
    None
}

fn load_named_icon(
    ctx: &egui::Context,
    texture_id: &str,
    name: &str,
) -> Option<egui::TextureHandle> {
    for icon in linicon::lookup_icon(name)
        .with_size(16)
        .chain(linicon::lookup_icon(name).with_size(24))
        .chain(linicon::lookup_icon(name).with_size(32))
        .chain(linicon::lookup_icon(name))
    {
        let Ok(icon) = icon else {
            continue;
        };
        if icon.icon_type != linicon::IconType::PNG {
            continue;
        }
        let Some(texture) = load_png_texture(ctx, texture_id, &icon.path) else {
            continue;
        };
        return Some(texture);
    }
    None
}

fn load_png_texture(
    ctx: &egui::Context,
    texture_id: &str,
    path: &PathBuf,
) -> Option<egui::TextureHandle> {
    let image = image::open(path).ok()?.into_rgba8();
    let (width, height) = image.dimensions();
    let color =
        egui::ColorImage::from_rgba_unmultiplied([width as usize, height as usize], image.as_raw());
    Some(ctx.load_texture(texture_id.to_owned(), color, egui::TextureOptions::LINEAR))
}

pub(super) fn load_window_icon() -> Option<std::sync::Arc<egui::IconData>> {
    load_embedded_window_icon().or_else(load_theme_window_icon)
}

fn load_embedded_window_icon() -> Option<std::sync::Arc<egui::IconData>> {
    let image = image::load_from_memory(EMBEDDED_WINDOW_ICON_PNG).ok()?.into_rgba8();
    let (width, height) = image.dimensions();
    Some(std::sync::Arc::new(egui::IconData { rgba: image.into_raw(), width, height }))
}

fn load_theme_window_icon() -> Option<std::sync::Arc<egui::IconData>> {
    for name in ["clipcat", "edit-paste"] {
        for icon in linicon::lookup_icon(name).with_size(48).chain(linicon::lookup_icon(name)) {
            let Ok(icon) = icon else {
                continue;
            };
            if icon.icon_type != linicon::IconType::PNG {
                continue;
            }
            let Ok(image) = image::open(&icon.path) else {
                continue;
            };
            let image = image.into_rgba8();
            let (width, height) = image.dimensions();
            return Some(std::sync::Arc::new(egui::IconData {
                rgba: image.into_raw(),
                width,
                height,
            }));
        }
    }
    None
}
