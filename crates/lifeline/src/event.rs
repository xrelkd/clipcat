use std::borrow::Cow;

use crate::health::TaskState;

/// A lifecycle event emitted by the runtime.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum LifecycleEvent {
    /// A task was registered/spawned.
    Spawned {
        /// Task id.
        id: u64,
        /// Task name.
        name: Cow<'static, str>,
    },
    /// A task state changed.
    StateChanged {
        /// Task id.
        id: u64,
        /// Task name.
        name: Cow<'static, str>,
        /// New state.
        state: TaskState,
    },
    /// A task restart was scheduled.
    RestartScheduled {
        /// Task id.
        id: u64,
        /// Task name.
        name: Cow<'static, str>,
        /// Restart attempt number (1-based).
        attempt: u32,
    },
    /// Global shutdown was requested.
    ShutdownRequested {
        /// Reason.
        reason: Cow<'static, str>,
    },
}
