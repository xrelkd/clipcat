mod app;
mod backend;
mod fonts;
mod preview;
mod save_dialog;

use eframe::egui;

use self::{app::PickerApp, backend::PickerBackend};
use crate::{config::Config, error::Error};

/// Runs the native picker window.
///
/// # Errors
///
/// Returns an error if the picker backend or native UI cannot be created.
pub fn run(config: Config) -> Result<(), Error> {
    let mut backend = PickerBackend::new(config)?;
    let clips = backend.list_clips();

    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_app_id("clipcat-gui-picker")
            .with_title("Clipcat Picker")
            .with_inner_size([900.0, 560.0])
            .with_min_inner_size([680.0, 420.0])
            .with_visible(true),
        ..eframe::NativeOptions::default()
    };

    eframe::run_native(
        "clipcat-gui-picker",
        native_options,
        Box::new(move |cc| Ok(Box::new(PickerApp::new(cc, backend, clips)))),
    )
    .map_err(|err| Error::BuildUi { error: err.to_string() })
}
