use std::time::Duration;

#[derive(Clone, Copy, Debug)]
pub struct Config {
    pub history_flush_interval: Duration,
    pub synchronize_selection_with_clipboard: bool,
}
