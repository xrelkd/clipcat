use std::time::Duration;

use clipcat_base::ClipboardKind;

#[derive(Clone, Debug)]
pub struct Config {
    pub history_flush_interval: Duration,
    pub selection_sync_targets: [Vec<ClipboardKind>; ClipboardKind::MAX_LENGTH],
}

impl Config {
    #[must_use]
    pub fn targets_for(&self, source: ClipboardKind) -> &[ClipboardKind] {
        &self.selection_sync_targets[usize::from(source)]
    }
}
