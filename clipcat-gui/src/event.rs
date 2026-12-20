/// Events handled by the tray backend loop.
#[derive(Clone, Debug)]
pub enum Event {
    /// Promote a clip to the active clipboard.
    PromoteClip { id: u64 },

    /// Refresh the cached clip list.
    Refresh,

    /// Open the picker window.
    OpenPicker,

    /// Exit requested by the tray menu.
    Quit,

    /// Periodic refresh tick.
    Tick,

    /// Shutdown signal received.
    Shutdown,
}
