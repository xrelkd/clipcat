use eframe::egui;

pub(super) const MIN_ZOOM_SCALE: f32 = 0.25;
pub(super) const MAX_ZOOM_SCALE: f32 = 4.0;

#[derive(Clone, Copy, Debug)]
pub(super) struct ImageZoomState {
    pub(super) scale: f32,
}

impl Default for ImageZoomState {
    fn default() -> Self { Self { scale: 1.0 } }
}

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

pub(super) fn zoom_scale_for(state: ImageZoomState, zoom_delta: f32, alt_scroll: f32) -> f32 {
    let factor =
        if alt_scroll == 0.0 { zoom_delta } else { alt_scroll.mul_add(0.005, 1.0).clamp(0.5, 2.0) };
    (state.scale * factor).clamp(MIN_ZOOM_SCALE, MAX_ZOOM_SCALE)
}

pub(super) fn render_zoomed_image_preview(
    ui: &mut egui::Ui,
    image: &PreviewImage,
    state: &mut ImageZoomState,
) {
    let (zoom_delta, alt_scroll) = ui.ctx().input(|input| {
        let alt_scroll = input
            .events
            .iter()
            .filter_map(|event| match event {
                egui::Event::MouseWheel { delta, modifiers, .. }
                    if modifiers.alt || modifiers.ctrl || modifiers.command =>
                {
                    Some(delta.y)
                }
                _ => None,
            })
            .sum();
        (input.zoom_delta(), alt_scroll)
    });
    state.scale = zoom_scale_for(*state, zoom_delta, alt_scroll);

    let _scroll = egui::ScrollArea::both()
        .id_salt("clip-preview-zoom")
        .auto_shrink([false; 2])
        .show(ui, |ui| {
            drop(ui.add(egui::Image::new(&image.texture).fit_to_original_size(state.scale)));
        });
}

#[cfg(test)]
mod tests {
    use super::{ImageZoomState, MAX_ZOOM_SCALE, MIN_ZOOM_SCALE, zoom_scale_for};

    #[test]
    fn zoom_scale_applies_factor_and_clamps() {
        let state = ImageZoomState::default();
        assert_eq!(zoom_scale_for(state, 1.25, 0.0), 1.25);
        assert_eq!(zoom_scale_for(state, 1.0, 40.0), 1.2);
        assert_eq!(zoom_scale_for(state, 1.0, -40.0), 0.8);
        assert_eq!(zoom_scale_for(state, 100.0, 0.0), MAX_ZOOM_SCALE);
        assert_eq!(zoom_scale_for(state, 0.01, 0.0), MIN_ZOOM_SCALE);
    }
}
