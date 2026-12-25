use std::{path::Path, sync::Arc};

use eframe::egui;

const EMBEDDED_WINDOW_ICON_PNG: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../assets/icons/hicolor/128x128/apps/clipcat.png"
));

#[derive(Clone)]
pub(super) struct ActionIcons {
    pub(super) refresh: Option<egui::TextureHandle>,
    pub(super) promote: Option<egui::TextureHandle>,
    pub(super) make_snippet: Option<egui::TextureHandle>,
    pub(super) edit: Option<egui::TextureHandle>,
    pub(super) save: Option<egui::TextureHandle>,
    pub(super) delete: Option<egui::TextureHandle>,
    pub(super) help: Option<egui::TextureHandle>,
    pub(super) status: Option<egui::TextureHandle>,
    pub(super) about: Option<egui::TextureHandle>,
    pub(super) sort_ascending: Option<egui::TextureHandle>,
    pub(super) sort_descending: Option<egui::TextureHandle>,
    pub(super) text: Option<egui::TextureHandle>,
    pub(super) image: Option<egui::TextureHandle>,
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
            make_snippet: load_first(
                ctx,
                "icon-make-snippet",
                &[
                    "bookmark-new",
                    "bookmark-new-symbolic",
                    "bookmark-add",
                    "pin",
                    "view-pin",
                    "starred-symbolic",
                ],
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
            help: load_first(
                ctx,
                "icon-help",
                &["help-contents", "help-browser", "dialog-question"],
            ),
            status: load_first(
                ctx,
                "icon-status",
                &["utilities-system-monitor", "dialog-information", "emblem-system", "computer"],
            ),
            about: load_first(
                ctx,
                "icon-about",
                &["help-about", "dialog-information", "user-info"],
            ),
            sort_ascending: load_first(
                ctx,
                "icon-sort-ascending",
                &["view-sort-ascending", "go-up", "pan-up-symbolic"],
            ),
            sort_descending: load_first(
                ctx,
                "icon-sort-descending",
                &["view-sort-descending", "go-down", "pan-down-symbolic"],
            ),
            text: load_first(
                ctx,
                "icon-text",
                &["text-x-generic", "text-plain", "x-office-document"],
            ),
            image: load_first(ctx, "icon-image", &["image-x-generic", "image-png", "image-jpeg"]),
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
    tracing::debug!(texture_id, ?names, "No icon found; falling back to text label");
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
        if icon.icon_type == linicon::IconType::SVG {
            if let Some(texture) = load_svg_texture(ctx, texture_id, &icon.path) {
                return Some(texture);
            }
            continue;
        }
        if let Some(texture) = load_raster_texture(ctx, texture_id, &icon.path) {
            return Some(texture);
        }
    }
    None
}

fn load_raster_texture(
    ctx: &egui::Context,
    texture_id: &str,
    path: &Path,
) -> Option<egui::TextureHandle> {
    let image = image::open(path).ok()?.into_rgba8();
    let (width, height) = image.dimensions();
    let color =
        egui::ColorImage::from_rgba_unmultiplied([width as usize, height as usize], image.as_raw());
    Some(ctx.load_texture(texture_id.to_owned(), color, egui::TextureOptions::LINEAR))
}

fn load_svg_texture(
    ctx: &egui::Context,
    texture_id: &str,
    path: &Path,
) -> Option<egui::TextureHandle> {
    let data = std::fs::read(path).ok()?;
    let options = resvg::usvg::Options::default();
    let resolvers = resvg::usvg::Resolvers::default();
    let tree = resvg::usvg::Tree::from_data(&data, &options, &resolvers).ok()?;
    let size = tree.size().to_int_size();
    let mut pixmap = resvg::tiny_skia::Pixmap::new(size.width(), size.height())?;
    resvg::render(&tree, resvg::tiny_skia::Transform::default(), &mut pixmap.as_mut());
    let color = egui::ColorImage::from_rgba_unmultiplied(
        [size.width() as usize, size.height() as usize],
        pixmap.data(),
    );
    Some(ctx.load_texture(texture_id.to_owned(), color, egui::TextureOptions::LINEAR))
}

pub(super) fn load_window_icon() -> Option<Arc<egui::IconData>> {
    load_embedded_window_icon().or_else(load_theme_window_icon)
}

fn load_embedded_window_icon() -> Option<Arc<egui::IconData>> {
    let image = image::load_from_memory(EMBEDDED_WINDOW_ICON_PNG).ok()?.into_rgba8();
    let (width, height) = image.dimensions();
    Some(Arc::new(egui::IconData { rgba: image.into_raw(), width, height }))
}

fn load_theme_window_icon() -> Option<Arc<egui::IconData>> {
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
            return Some(Arc::new(egui::IconData { rgba: image.into_raw(), width, height }));
        }
    }
    None
}
