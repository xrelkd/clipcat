use eframe::egui;

#[derive(Clone)]
pub(super) struct PreviewImage {
    pub(super) texture: egui::TextureHandle,
    pub(super) size: [usize; 2],
}

#[derive(Clone)]
pub(super) enum Preview {
    Text(String),
    Image(PreviewImage),
    Unavailable(String),
}

pub(super) fn render_image_preview(ui: &mut egui::Ui, image: &PreviewImage) {
    drop(ui.label(format!("Image {} x {}", image.size[0], image.size[1])));
    ui.add_space(6.0);
    let max_width = ui.available_width().max(100.0);
    let max_height = ui.available_height().max(120.0);
    let image_widget = egui::Image::new(&image.texture)
        .max_size(egui::vec2(max_width, max_height))
        .shrink_to_fit()
        .corner_radius(4.0);
    drop(ui.add(image_widget));
}
