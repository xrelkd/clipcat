mod app;
mod fonts;
mod icons;
mod preview;
mod save_dialog;

use eframe::egui;
use tokio::runtime::Handle;

use self::app::PickerApp;
use crate::{config::SaveDialogBackend, daemon, error::Error};

/// Runs the native picker window.
///
/// # Errors
///
/// Returns an error if the picker window cannot be created.
pub fn run(
    handle: &Handle,
    config: daemon::Config,
    save_dialog_backends: Vec<SaveDialogBackend>,
) -> Result<(), Error> {
    let subscription = daemon::spawn_subscription(handle, config.clone(), config.preview_length);
    let client = daemon::Client::new(handle, config);
    let clips = client.list_blocking().unwrap_or_default();

    let mut viewport = egui::ViewportBuilder::default()
        .with_app_id("clipcat-gui-picker")
        .with_title("Clipcat Picker")
        .with_inner_size([900.0, 560.0])
        .with_min_inner_size([680.0, 420.0])
        .with_visible(true);
    if let Some(icon) = icons::load_window_icon() {
        viewport = viewport.with_icon(icon);
    }

    let native_options = eframe::NativeOptions { viewport, ..eframe::NativeOptions::default() };

    eframe::run_native(
        "clipcat-gui-picker",
        native_options,
        Box::new(move |cc| {
            Ok(Box::new(PickerApp::new(cc, client, clips, save_dialog_backends, subscription)))
        }),
    )
    .map_err(|err| Error::BuildUi { error: err.to_string() })
}
