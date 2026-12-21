/// Events handled by the tray event loop.
#[derive(Clone, Debug)]
pub enum Event {
    /// Promote a clip to the active clipboard.
    PromoteClip { id: u64 },

    /// Refresh the cached clip list.
    Refresh,

    /// Open the manager window.
    OpenManager { page: crate::cli::ManagerPage },

    /// Exit requested by the tray menu.
    Quit,

    /// Shutdown signal received.
    Shutdown,

    /// Clipboard change event received from gRPC subscription.
    ClipSubscription(clipcat_client::ClipEvent),

    /// Subscription stream ended or failed; a resync is needed.
    SubscriptionDisconnected,
}
