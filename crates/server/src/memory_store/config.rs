use time::Duration;

pub const DEFAULT_CAPACITY: usize = 40;

#[derive(Clone, Copy, Debug)]
pub struct Config {
    pub capacity: usize,

    pub primary_threshold: Duration,

    pub max_incremental_change_chars: Option<usize>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            capacity: DEFAULT_CAPACITY,
            primary_threshold: Duration::milliseconds(0),
            max_incremental_change_chars: None,
        }
    }
}
