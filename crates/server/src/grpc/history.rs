use clipcat_proto as proto;
use tonic::{Response, Status};

use crate::coordinator::Coordinator;

pub struct HistoryService<Notification> {
    service: Coordinator<Notification>,
}

impl<Notification> HistoryService<Notification> {
    pub const fn new(service: Coordinator<Notification>) -> Self { Self { service } }
}

#[tonic::async_trait]
impl<Notification> proto::History for HistoryService<Notification>
where
    Notification: crate::notification::Notification + 'static,
{
    async fn clear(&self, _request: tonic::Request<()>) -> Result<Response<()>, Status> {
        self.service.clear().await.map_err(|err| {
            let message = format!("Failed to clear history: {err}");
            tracing::error!(message);
            Status::internal(message)
        })?;
        Ok(Response::new(()))
    }
}
