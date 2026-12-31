use clipcat_base::ClipEntryMetadata;
use ksni::{
    TrayMethods as _,
    menu::{MenuItem, StandardItem},
};
use tokio::sync::mpsc::UnboundedSender;

use crate::tray::{self, Event};

const EMBEDDED_TRAY_ICON_PNG: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../assets/icons/hicolor/128x128/apps/clipcat.png"
));

/// System tray state and menu rendering for Linux (ksni/StatusNotifierItem).
pub struct ClipcatTray {
    /// Cached clip metadata shown in the tray menu.
    pub clips: Vec<ClipEntryMetadata>,
    /// Maximum number of characters shown per clip preview.
    pub preview_length: usize,
    /// Maximum number of clips displayed in the menu.
    pub menu_length: usize,
    /// Channel used to send events to the tray event loop task.
    pub event_tx: UnboundedSender<Event>,
}

impl ksni::Tray for ClipcatTray {
    fn id(&self) -> String { String::from(clipcat_base::GUI_PROGRAM_NAME) }

    fn title(&self) -> String { String::from(clipcat_base::PROJECT_NAME_WITH_INITIAL_CAPITAL) }

    fn icon_name(&self) -> String { String::from("clipcat-tray") }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> { embedded_tray_icon_pixmap() }

    fn tool_tip(&self) -> ksni::ToolTip {
        ksni::ToolTip {
            title: String::from(clipcat_base::PROJECT_NAME_WITH_INITIAL_CAPITAL),
            description: String::from("Clipboard manager"),
            ..ksni::ToolTip::default()
        }
    }

    fn activate(&mut self, _x: i32, _y: i32, _xdg_activation_token: Option<String>) {
        drop(self.event_tx.send(Event::OpenManager { page: crate::cli::ManagerPage::Clips }));
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let mut items: Vec<MenuItem<Self>> = Vec::new();

        let clips = self.clips.iter().take(self.menu_length).cloned().collect::<Vec<_>>();
        if clips.is_empty() {
            items.push(MenuItem::Standard(StandardItem {
                label: String::from("(No clips)"),
                enabled: false,
                ..StandardItem::default()
            }));
        } else {
            for clip in clips {
                let label = make_label(&clip, self.preview_length);
                let id = clip.id;
                items.push(MenuItem::Standard(StandardItem {
                    label,
                    activate: Box::new(move |tray: &mut Self, _xdg_activation_token| {
                        drop(tray.event_tx.send(Event::PromoteClip { id }));
                    }),
                    ..StandardItem::default()
                }));
            }
        }

        items.push(MenuItem::Separator);
        items.push(MenuItem::Standard(StandardItem {
            label: String::from("Open Clip Manager"),
            icon_name: String::from("clipcat"),
            icon_data: EMBEDDED_TRAY_ICON_PNG.to_vec(),
            activate: Box::new(|tray: &mut Self, _xdg_activation_token| {
                drop(
                    tray.event_tx.send(Event::OpenManager { page: crate::cli::ManagerPage::Clips }),
                );
            }),
            ..StandardItem::default()
        }));
        items.push(MenuItem::Standard(StandardItem {
            label: String::from("System Status..."),
            icon_name: String::from("dialog-information"),
            activate: Box::new(|tray: &mut Self, _xdg_activation_token| {
                drop(
                    tray.event_tx
                        .send(Event::OpenManager { page: crate::cli::ManagerPage::Status }),
                );
            }),
            ..StandardItem::default()
        }));
        items.push(MenuItem::Standard(StandardItem {
            label: String::from("About..."),
            icon_name: String::from("help-about"),
            activate: Box::new(|tray: &mut Self, _xdg_activation_token| {
                drop(
                    tray.event_tx.send(Event::OpenManager { page: crate::cli::ManagerPage::About }),
                );
            }),
            ..StandardItem::default()
        }));
        items.push(MenuItem::Separator);
        items.push(MenuItem::Standard(StandardItem {
            label: String::from("Quit"),
            icon_name: String::from("application-exit"),
            activate: Box::new(|tray: &mut Self, _xdg_activation_token| {
                drop(tray.event_tx.send(Event::Quit));
            }),
            ..StandardItem::default()
        }));

        items
    }
}

fn embedded_tray_icon_pixmap() -> Vec<ksni::Icon> {
    let Ok(image) = image::load_from_memory(EMBEDDED_TRAY_ICON_PNG) else {
        return Vec::new();
    };
    let rgba = image.into_rgba8();
    let (width, height) = rgba.dimensions();
    let mut data = Vec::with_capacity((width * height * 4) as usize);
    let (pixels, _remainder) = rgba.as_raw().as_chunks::<4>();
    for [r, g, b, a] in pixels {
        data.push(*a);
        data.push(*r);
        data.push(*g);
        data.push(*b);
    }
    vec![ksni::Icon {
        width: i32::try_from(width).unwrap_or(0),
        height: i32::try_from(height).unwrap_or(0),
        data,
    }]
}

fn make_label(clip: &ClipEntryMetadata, preview_length: usize) -> String {
    let preview = clip.preview.trim().replace('\n', " ");
    let mut chars = preview.chars();
    let truncated: String = chars.by_ref().take(preview_length).collect();
    if chars.next().is_some() {
        format!("{truncated}...")
    } else if truncated.is_empty() {
        format!("[{}]", clip.mime)
    } else {
        truncated
    }
}

/// Linux tray backend (ksni).
#[derive(Clone, Debug)]
pub struct LinuxTrayBackend {
    preview_length: usize,
    menu_length: usize,
}

impl LinuxTrayBackend {
    #[must_use]
    pub const fn new(config: &tray::Config) -> Self {
        Self { preview_length: config.daemon.preview_length, menu_length: config.menu_length }
    }
}

impl tray::Backend for LinuxTrayBackend {
    type Handle = ksni::Handle<ClipcatTray>;

    async fn spawn(&self, tx: UnboundedSender<Event>) -> Result<Self::Handle, String> {
        let tray = ClipcatTray {
            clips: Vec::new(),
            preview_length: self.preview_length,
            menu_length: self.menu_length,
            event_tx: tx,
        };
        tray.spawn().await.map_err(|err| err.to_string())
    }

    async fn set_clips(handle: &Self::Handle, clips: Vec<ClipEntryMetadata>) {
        let _ = handle
            .update(|tray: &mut ClipcatTray| {
                tray.clips = clips;
            })
            .await;
    }

    async fn apply_event(handle: &Self::Handle, event: clipcat_client::ClipEvent) {
        let _ = handle
            .update(|tray: &mut ClipcatTray| match event {
                clipcat_client::ClipEvent::Inserted { metadata } => {
                    tray.clips.retain(|clip| clip.id != metadata.id);
                    tray.clips.insert(0, metadata);
                }
                clipcat_client::ClipEvent::Removed { id } => {
                    tray.clips.retain(|clip| clip.id != id);
                }
                clipcat_client::ClipEvent::BatchRemoved { ids } => {
                    tray.clips.retain(|clip| !ids.contains(&clip.id));
                }
                clipcat_client::ClipEvent::Cleared => {
                    tray.clips.clear();
                }
                clipcat_client::ClipEvent::Marked { .. } => {}
                clipcat_client::ClipEvent::Replaced { old_id, new_metadata } => {
                    tray.clips.retain(|clip| clip.id != old_id && clip.id != new_metadata.id);
                    tray.clips.insert(0, new_metadata);
                }
            })
            .await;
    }

    async fn shutdown(handle: Self::Handle) { handle.shutdown().await; }
}
