/// Commands sent between the tray UI and the backend task.
#[derive(Clone, Debug)]
pub enum Command {
    /// Promote a clip to the active clipboard.
    Promote(u64),
    /// Refresh the cached clip list.
    Refresh,
    /// Open the picker window.
    OpenPicker,
    /// Exit the tray process.
    Quit,
}
