mod app;
mod fonts;
mod icons;
mod preview;
mod save_dialog;

use eframe::egui;
use tokio::runtime::Handle;

use self::app::{ManagerApp, ManagerLaunch};
use crate::{config::SaveDialogBackend, daemon, error::Error};

/// Runs the native manager window.
///
/// # Errors
///
/// Returns an error if the manager window cannot be created.
pub fn run(
    handle: &Handle,
    config: daemon::Config,
    save_dialog_backends: Vec<SaveDialogBackend>,
    page: crate::cli::ManagerPage,
    server_endpoint: String,
    config_file: String,
) -> Result<(), Error> {
    let subscription = daemon::spawn_subscription(handle, config.clone(), config.preview_length);
    let client = daemon::Client::new(handle, config);
    let clips = client.list_blocking().unwrap_or_default();

    let mut viewport = egui::ViewportBuilder::default()
        .with_app_id("clipcat-gui-manager")
        .with_title("Clipcat Manager")
        .with_inner_size([900.0, 560.0])
        .with_min_inner_size([680.0, 420.0])
        .with_visible(true);
    if let Some(icon) = icons::load_window_icon() {
        viewport = viewport.with_icon(icon);
    }

    let native_options = eframe::NativeOptions { viewport, ..eframe::NativeOptions::default() };

    eframe::run_native(
        "clipcat-gui-manager",
        native_options,
        Box::new(move |cc| {
            Ok(Box::new(ManagerApp::new(
                cc,
                client,
                clips,
                save_dialog_backends,
                subscription,
                ManagerLaunch { page, server_endpoint, config_file },
            )))
        }),
    )
    .map_err(|err| Error::BuildUi { error: err.to_string() })
}
