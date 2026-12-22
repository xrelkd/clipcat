use eframe::egui;

#[derive(Clone)]
pub(super) struct PreviewImage {
    pub(super) texture: egui::TextureHandle,
}

#[derive(Clone)]
pub(super) enum PreviewContent {
    Text(String),
    Image(PreviewImage),
    Unavailable(String),
}

#[derive(Clone)]
pub(super) struct PreviewData {
    pub(super) content: PreviewContent,
    pub(super) size_bytes: usize,
    pub(super) image_dimensions: Option<[usize; 2]>,
}

pub(super) fn render_image_preview(ui: &mut egui::Ui, image: &PreviewImage) {
    let max_width = ui.available_width().max(100.0);
    let max_height = ui.available_height().max(120.0);
    let image_widget = egui::Image::new(&image.texture)
        .fit_to_original_size(1.0)
        .max_size(egui::vec2(max_width, max_height))
        .corner_radius(4.0);
    drop(ui.add(image_widget));
}
