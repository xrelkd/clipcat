mod actions;
mod input;
mod selection;
mod ui;

use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::mpsc as std_mpsc,
};

use clipcat_base::{ClipEntryMetadata, ClipboardWatcherState};
use clipcat_client::ClipEvent;
use eframe::egui;
use tokio::sync::mpsc;

pub(super) use crate::manager::{
    preview::ImageZoomState,
    state::{ClipSortKey, ClipTypeFilter, SortDirection},
};
use crate::{
    cli::ManagerPage,
    config::{FontConfig, SaveDialogBackend},
    daemon,
    manager::{control, fonts, icons::ActionIcons, preview::PreviewData, state::ManagerUiState},
};

/// Native manager window state.
#[expect(
    clippy::struct_excessive_bools,
    reason = "manager UI state is a small flat state bag with independent flags"
)]
pub(super) struct ManagerApp {
    pub(super) runtime_handle: tokio::runtime::Handle,
    pub(super) client: daemon::Client,
    pub(super) clips: Vec<ClipEntryMetadata>,
    pub(super) filter: String,
    pub(super) type_filter: ClipTypeFilter,
    pub(super) sort_key: ClipSortKey,
    pub(super) sort_direction: SortDirection,
    pub(super) status: String,
    pub(super) selected: Option<u64>,
    pub(super) multi_selected: HashSet<u64>,
    pub(super) combine_separator: String,
    pub(super) reverse_combine: bool,
    pub(super) previews: HashMap<u64, PreviewData>,
    pub(super) pending_activate: bool,
    pub(super) scroll_to_selected: bool,
    pub(super) save_dialog_backends: Vec<SaveDialogBackend>,
    pub(super) pending_save: Option<PendingSave>,
    pub(super) edit_state: Option<EditState>,
    pub(super) image_zoom: Option<ImageZoomState>,
    pub(super) subscription: mpsc::UnboundedReceiver<ClipEvent>,
    pub(super) control_rx: mpsc::UnboundedReceiver<control::ControlCommand>,
    pub(super) show_help: bool,
    pub(super) icons: ActionIcons,
    pub(super) page: ManagerPage,
    pub(super) daemon_status: DaemonStatus,
    pub(super) ui_state: ManagerUiState,
    pub(super) activity_rank: HashMap<u64, u64>,
    pub(super) next_activity_rank: u64,
}

impl ManagerApp {
    /// Creates a new manager application.
    pub(super) fn new(
        cc: &eframe::CreationContext<'_>,
        client: daemon::Client,
        mut clips: Vec<ClipEntryMetadata>,
        save_dialog_backends: Vec<SaveDialogBackend>,
        subscription: mpsc::UnboundedReceiver<ClipEvent>,
        control_rx: mpsc::UnboundedReceiver<control::ControlCommand>,
        launch: ManagerLaunch,
    ) -> Self {
        fonts::configure_fonts(&cc.egui_ctx, &launch.font);
        fonts::configure_style(&cc.egui_ctx);
        let icons = ActionIcons::load(&cc.egui_ctx);
        let sort_key = launch.ui_state.sort_key;
        let sort_direction = launch.ui_state.sort_direction;
        let type_filter = launch.ui_state.type_filter;
        let (activity_rank, next_activity_rank) = Self::build_activity_ranks(&clips);
        Self::sort_clips_with_activity(
            clips.as_mut_slice(),
            sort_key,
            sort_direction,
            &activity_rank,
        );
        let selected = clips.first().map(|clip| clip.id);
        let daemon_status = DaemonStatus {
            server_endpoint: launch.server_endpoint,
            config_file: launch.config_file,
            daemon_version: None,
            watcher_state: None,
            clip_count: Some(clips.len()),
            last_error: None,
        };
        let mut ui_state = launch.ui_state;
        ui_state.page = launch.page;
        let mut app = Self {
            runtime_handle: launch.runtime_handle.clone(),
            client,
            clips,
            filter: String::new(),
            type_filter,
            sort_key,
            sort_direction,
            status: String::new(),
            selected,
            multi_selected: HashSet::new(),
            combine_separator: launch.combine_separator,
            reverse_combine: false,
            previews: HashMap::new(),
            pending_activate: false,
            scroll_to_selected: false,
            save_dialog_backends,
            pending_save: None,
            edit_state: None,
            image_zoom: None,
            subscription,
            control_rx,
            show_help: false,
            icons,
            page: launch.page,
            daemon_status,
            ui_state,
            activity_rank,
            next_activity_rank,
        };
        if app.page == ManagerPage::Status {
            app.refresh_daemon_status();
        } else {
            match app.client.get_version_blocking() {
                Ok(version) => {
                    app.daemon_status.daemon_version = Some(version);
                    app.daemon_status.last_error = None;
                }
                Err(err) => {
                    app.daemon_status.last_error = Some(err.to_string());
                }
            }
        }
        app
    }

    fn capture_window_size(&mut self, ctx: &egui::Context) {
        let Some(size) = ctx.input(|input| input.viewport().inner_rect.map(|rect| rect.size()))
        else {
            return;
        };
        if size.x >= 680.0 && size.y >= 520.0 {
            self.ui_state.window_width = Some(size.x);
            self.ui_state.window_height = Some(size.y);
        }
    }

    fn save_ui_state(&mut self) {
        self.ui_state.type_filter = self.type_filter;
        self.ui_state.sort_key = self.sort_key;
        self.ui_state.sort_direction = self.sort_direction;
        self.ui_state.page = self.page;
        if let Err(err) = self.ui_state.save() {
            tracing::warn!("Failed to save manager UI state: {err}");
        }
    }
}

impl eframe::App for ManagerApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.capture_window_size(&ctx);
        self.poll_pending_save();
        self.apply_control_commands(&ctx);
        self.apply_subscription_events(&ctx);
        ctx.request_repaint_after(std::time::Duration::from_millis(250));

        if self.page == ManagerPage::Clips {
            let _closed = self.update_clips_page(ui);
        } else {
            let _closed = self.update_secondary_page(ui);
        }
    }
}

impl Drop for ManagerApp {
    fn drop(&mut self) { self.save_ui_state(); }
}

pub(super) struct ManagerLaunch {
    pub runtime_handle: tokio::runtime::Handle,
    pub page: ManagerPage,
    pub server_endpoint: String,
    pub config_file: String,
    pub font: FontConfig,
    pub combine_separator: String,
    pub ui_state: ManagerUiState,
}

pub(super) struct DaemonStatus {
    pub(super) server_endpoint: String,
    pub(super) config_file: String,
    pub(super) daemon_version: Option<String>,
    pub(super) watcher_state: Option<ClipboardWatcherState>,
    pub(super) clip_count: Option<usize>,
    pub(super) last_error: Option<String>,
}

#[derive(Clone)]
pub(super) struct EditState {
    pub(super) id: u64,
    pub(super) buffer: String,
    pub(super) focus_requested: bool,
}

pub(super) enum SaveJobResult {
    Saved(PathBuf),
    Cancelled,
    Unavailable { tried: Vec<String> },
    Failed(String),
}

pub(super) struct PendingSave {
    pub(super) rx: std_mpsc::Receiver<SaveJobResult>,
}
