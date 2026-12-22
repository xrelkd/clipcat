mod actions;
mod input;
mod ui;

use std::collections::HashMap;

use clipcat_base::{ClipEntryMetadata, ClipboardWatcherState};
use clipcat_client::ClipEvent;
use eframe::egui;
use tokio::sync::mpsc;

use crate::{
    cli::ManagerPage,
    config::{FontConfig, SaveDialogBackend},
    daemon,
    manager::{control, fonts, icons::ActionIcons, preview::PreviewData},
};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) enum ClipSortKey {
    #[default]
    Timestamp,
    Type,
    Content,
}

impl ClipSortKey {
    pub(super) const fn label(self) -> &'static str {
        match self {
            Self::Timestamp => "Timestamp",
            Self::Type => "Type",
            Self::Content => "Content",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) enum SortDirection {
    #[default]
    Descending,
    Ascending,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) enum ClipTypeFilter {
    #[default]
    All,
    Text,
    Image,
}

impl ClipTypeFilter {
    pub(super) const fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Text => "Text",
            Self::Image => "Image",
        }
    }

    pub(super) fn matches(self, metadata: &ClipEntryMetadata) -> bool {
        match self {
            Self::All => true,
            Self::Text => metadata.mime.type_() == mime::TEXT,
            Self::Image => metadata.mime.type_() == mime::IMAGE,
        }
    }
}

/// Native manager window state.
pub(super) struct ManagerApp {
    pub(super) client: daemon::Client,
    pub(super) clips: Vec<ClipEntryMetadata>,
    pub(super) filter: String,
    pub(super) type_filter: ClipTypeFilter,
    pub(super) sort_key: ClipSortKey,
    pub(super) sort_direction: SortDirection,
    pub(super) status: String,
    pub(super) selected: Option<u64>,
    pub(super) previews: HashMap<u64, PreviewData>,
    pub(super) pending_activate: bool,
    pub(super) scroll_to_selected: bool,
    pub(super) save_dialog_backends: Vec<SaveDialogBackend>,
    pub(super) edit_state: Option<EditState>,
    pub(super) subscription: mpsc::UnboundedReceiver<ClipEvent>,
    pub(super) control_rx: mpsc::UnboundedReceiver<control::ControlCommand>,
    pub(super) show_help: bool,
    pub(super) icons: ActionIcons,
    pub(super) page: ManagerPage,
    pub(super) daemon_status: DaemonStatus,
}

pub(super) struct ManagerLaunch {
    pub page: ManagerPage,
    pub server_endpoint: String,
    pub config_file: String,
    pub font: FontConfig,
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
        let sort_key = ClipSortKey::default();
        let sort_direction = SortDirection::default();
        Self::sort_clips_with(clips.as_mut_slice(), sort_key, sort_direction);
        let selected = clips.first().map(|clip| clip.id);
        let daemon_status = DaemonStatus {
            server_endpoint: launch.server_endpoint,
            config_file: launch.config_file,
            daemon_version: None,
            watcher_state: None,
            clip_count: Some(clips.len()),
            last_error: None,
        };
        Self {
            client,
            clips,
            filter: String::new(),
            type_filter: ClipTypeFilter::default(),
            sort_key,
            sort_direction,
            status: String::new(),
            selected,
            previews: HashMap::new(),
            pending_activate: false,
            scroll_to_selected: false,
            save_dialog_backends,
            edit_state: None,
            subscription,
            control_rx,
            show_help: false,
            icons,
            page: launch.page,
            daemon_status,
        }
    }
}

impl eframe::App for ManagerApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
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
