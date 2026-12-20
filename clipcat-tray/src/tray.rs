use std::sync::mpsc::Sender;

use clipcat_base::ClipEntryMetadata;
use ksni::menu::{MenuItem, StandardItem};
use tokio::sync::mpsc::UnboundedSender;

use crate::{Command, UiEvent};

pub struct ClipcatTray {
    pub clips: Vec<ClipEntryMetadata>,
    pub preview_length: usize,
    pub menu_length: usize,
    pub icon_name: String,
    pub command_tx: UnboundedSender<Command>,
    pub ui_tx: Sender<UiEvent>,
}

impl ksni::Tray for ClipcatTray {
    fn id(&self) -> String { String::from(clipcat_base::TRAY_PROGRAM_NAME) }

    fn title(&self) -> String { String::from(clipcat_base::PROJECT_NAME_WITH_INITIAL_CAPITAL) }

    fn icon_name(&self) -> String { self.icon_name.clone() }

    fn tool_tip(&self) -> ksni::ToolTip {
        ksni::ToolTip {
            title: String::from(clipcat_base::PROJECT_NAME_WITH_INITIAL_CAPITAL),
            description: String::from("Clipboard manager"),
            ..ksni::ToolTip::default()
        }
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        drop(self.ui_tx.send(UiEvent::ShowWindow));
        drop(self.command_tx.send(Command::Refresh));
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
                    activate: Box::new(move |tray: &mut Self| {
                        drop(tray.command_tx.send(Command::Promote(id)));
                    }),
                    ..StandardItem::default()
                }));
            }
        }

        items.push(MenuItem::Separator);
        items.push(MenuItem::Standard(StandardItem {
            label: String::from("Exit"),
            activate: Box::new(|tray: &mut Self| {
                drop(tray.command_tx.send(Command::Quit));
            }),
            ..StandardItem::default()
        }));

        items
    }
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
