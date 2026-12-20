use crate::notification::traits;

#[derive(Clone, Copy, Debug, Default)]
pub struct Notification;

impl traits::NotificationBackend for Notification {}

pub struct Worker;

impl Worker {
    pub async fn serve(self, shutdown_signal: sigfinn::Shutdown) { shutdown_signal.await; }
}
