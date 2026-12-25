mod app;
pub mod control;
pub mod error;
mod fonts;
mod icons;
mod preview;
mod save_dialog;
mod state;

use eframe::egui;
use tokio::runtime::Handle;

pub use self::error::{Error, Result};
use self::{
    app::{ManagerApp, ManagerLaunch},
    state::ManagerUiState,
};
use crate::{
    cli::ManagerPage,
    config::{FontConfig, SaveDialogBackend},
    daemon,
};

/// Options for launching the manager window.
pub struct RunOptions {
    /// Daemon client settings.
    pub daemon: daemon::ClientConfig,
    /// Ordered save-file dialog backends to try for "Save As".
    pub save_dialog_backends: Vec<SaveDialogBackend>,
    /// Font settings for the manager window.
    pub font: FontConfig,

    /// Resolved separator used when combining multiple text clips.
    pub combine_separator: String,
    /// Initial page to show.
    pub page: ManagerPage,
    /// Displayed server endpoint.
    pub server_endpoint: String,
    /// Displayed config file path.
    pub config_file: String,
}

/// Runs the native manager window.
///
/// # Errors
///
/// Returns an error if the manager window cannot be created.
pub fn run(handle: &Handle, options: RunOptions) -> Result<()> {
    let RunOptions {
        daemon,
        save_dialog_backends,
        font,
        combine_separator,
        page,
        server_endpoint,
        config_file,
    } = options;

    let (control_tx, control_rx) = tokio::sync::mpsc::unbounded_channel();
    control::spawn_listener(control_tx)?;

    let subscription = daemon::spawn_subscription(handle, daemon.clone(), daemon.preview_length);
    let client = daemon::Client::new(handle, daemon);
    let clips = client.list_blocking().unwrap_or_default();

    let mut ui_state = ManagerUiState::load();
    let initial_page = if page == ManagerPage::Clips { ui_state.page } else { page };
    ui_state.page = initial_page;

    let inner_width = ui_state.window_width.unwrap_or(900.0).clamp(680.0, 4000.0);
    let inner_height = ui_state.window_height.unwrap_or(560.0).clamp(520.0, 3000.0);

    let mut viewport = egui::ViewportBuilder::default()
        .with_app_id("clipcat-gui-manager")
        .with_title("Clipcat Manager")
        .with_inner_size([inner_width, inner_height])
        .with_min_inner_size([680.0, 520.0])
        .with_visible(true);
    if let Some(icon) = icons::load_window_icon() {
        viewport = viewport.with_icon(icon);
    }

    let native_options = eframe::NativeOptions { viewport, ..eframe::NativeOptions::default() };

    let runtime_handle = handle.clone();
    let result = eframe::run_native(
        "clipcat-gui-manager",
        native_options,
        Box::new(move |cc| {
            Ok(Box::new(ManagerApp::new(
                cc,
                client,
                clips,
                save_dialog_backends,
                subscription,
                control_rx,
                ManagerLaunch {
                    runtime_handle: runtime_handle.clone(),
                    page: initial_page,
                    server_endpoint,
                    config_file,
                    font,
                    combine_separator,
                    ui_state,
                },
            )))
        }),
    )
    .map_err(|err| Error::BuildUi { message: err.to_string() });
    control::cleanup_socket();
    result
}
