use clipcat_proto as proto;
use tonic::{Response, Status};

use crate::coordinator::Coordinator;

pub struct HistoryService {
    service: Coordinator,
}

impl HistoryService {
    pub const fn new(service: Coordinator) -> Self { Self { service } }
}

#[tonic::async_trait]
impl proto::History for HistoryService {
    async fn clear(&self, _request: tonic::Request<()>) -> Result<Response<()>, Status> {
        self.service.clear().await.map_err(|err| {
            let message = format!("Failed to clear history: {err}");
            tracing::error!(message);
            Status::internal(message)
        })?;
        Ok(Response::new(()))
    }

    async fn flush(&self, _request: tonic::Request<()>) -> Result<Response<()>, Status> {
        self.service.flush().await.map_err(|err| {
            let message = format!("Failed to flush history: {err}");
            tracing::error!(message);
            Status::internal(message)
        })?;
        Ok(Response::new(()))
    }
}
