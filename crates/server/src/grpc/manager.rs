use std::{pin::Pin, str::FromStr};

use clipcat_proto as proto;
use futures::Stream;
use tokio_stream::{
    StreamExt,
    wrappers::{BroadcastStream, errors::BroadcastStreamRecvError},
};
use tonic::{Request, Response, Status};

use crate::{coordinator::Coordinator, notification};

pub struct ManagerService<Notification> {
    service: Coordinator<Notification>,
}

impl<Notification> ManagerService<Notification> {
    pub const fn new(service: Coordinator<Notification>) -> Self { Self { service } }
}

#[tonic::async_trait]
impl<Notification> proto::Manager for ManagerService<Notification>
where
    Notification: notification::Notification + 'static,
{
    type SubscribeStream =
        Pin<Box<dyn Stream<Item = Result<proto::SubscribeEvent, Status>> + Send + 'static>>;

    async fn insert(
        &self,
        request: Request<proto::InsertRequest>,
    ) -> Result<Response<proto::InsertResponse>, Status> {
        let proto::InsertRequest { data, mime, kind } = request.into_inner();
        let mime = mime::Mime::from_str(&mime).unwrap_or(mime::APPLICATION_OCTET_STREAM);
        let id = self
            .service
            .insert(
                clipcat_base::ClipEntry::new(&data, &mime, kind.into(), None).unwrap_or_default(),
            )
            .await
            .map_err(|err| Status::internal(format!("Failed to insert clip: {err}")))?;
        if let Err(err) = self.service.mark(id, kind.into()).await {
            tracing::warn!("Failed to mark inserted clip {id}: {err}");
        }
        Ok(Response::new(proto::InsertResponse { id }))
    }

    async fn remove(
        &self,
        request: Request<proto::RemoveRequest>,
    ) -> Result<Response<proto::RemoveResponse>, Status> {
        let id = request.into_inner().id;
        let ok = self.service.remove(id).await;
        self.service
            .flush_if_dirty()
            .await
            .map_err(|err| Status::internal(format!("Failed to persist history: {err}")))?;
        Ok(Response::new(proto::RemoveResponse { ok }))
    }

    async fn batch_remove(
        &self,
        request: Request<proto::BatchRemoveRequest>,
    ) -> Result<Response<proto::BatchRemoveResponse>, Status> {
        let ids = self.service.batch_remove(&request.into_inner().ids).await;
        self.service
            .flush_if_dirty()
            .await
            .map_err(|err| Status::internal(format!("Failed to persist history: {err}")))?;
        Ok(Response::new(proto::BatchRemoveResponse { ids }))
    }

    async fn clear(&self, _request: Request<()>) -> Result<Response<()>, Status> {
        self.service
            .clear()
            .await
            .map_err(|err| Status::internal(format!("Failed to clear history: {err}")))?;
        Ok(Response::new(()))
    }

    async fn get(
        &self,
        request: Request<proto::GetRequest>,
    ) -> Result<Response<proto::GetResponse>, Status> {
        let proto::GetRequest { id } = request.into_inner();
        let data = self.service.get(id).await.map(Into::into);
        Ok(Response::new(proto::GetResponse { data }))
    }

    async fn get_current_clip(
        &self,
        request: Request<proto::GetCurrentClipRequest>,
    ) -> Result<Response<proto::GetCurrentClipResponse>, Status> {
        let kind = request.into_inner().kind.into();
        let data = self.service.get_current_clip(kind).await.map(Into::into);
        Ok(Response::new(proto::GetCurrentClipResponse { data }))
    }

    async fn list(
        &self,
        request: Request<proto::ListRequest>,
    ) -> Result<Response<proto::ListResponse>, Status> {
        let proto::ListRequest { preview_length } = request.into_inner();
        let metadata = self
            .service
            .list(usize::try_from(preview_length).unwrap_or(30))
            .await
            .into_iter()
            .map(proto::ClipEntryMetadata::from)
            .collect();
        Ok(Response::new(proto::ListResponse { metadata }))
    }

    async fn update(
        &self,
        request: Request<proto::UpdateRequest>,
    ) -> Result<Response<proto::UpdateResponse>, Status> {
        let proto::UpdateRequest { id, data, mime } = request.into_inner();
        let mime = mime::Mime::from_str(&mime).unwrap_or(mime::APPLICATION_OCTET_STREAM);
        let (ok, new_id) = self.service.replace(id, &data, &mime).await;
        if ok {
            self.service
                .flush_if_dirty()
                .await
                .map_err(|err| Status::internal(format!("Failed to persist history: {err}")))?;
        }
        Ok(Response::new(proto::UpdateResponse { ok, new_id }))
    }

    async fn mark(
        &self,
        request: Request<proto::MarkRequest>,
    ) -> Result<Response<proto::MarkResponse>, Status> {
        let proto::MarkRequest { id, kind } = request.into_inner();
        let ok = self
            .service
            .mark(id, kind.into())
            .await
            .map_err(|err| Status::internal(format!("Failed to mark clip: {err}")))?;
        if ok {
            self.service
                .flush_if_dirty()
                .await
                .map_err(|err| Status::internal(format!("Failed to persist history: {err}")))?;
        }
        Ok(Response::new(proto::MarkResponse { ok }))
    }

    async fn length(
        &self,
        _request: Request<()>,
    ) -> Result<Response<proto::LengthResponse>, Status> {
        let length = self.service.len().await as u64;
        Ok(Response::new(proto::LengthResponse { length }))
    }

    async fn subscribe(
        &self,
        request: Request<proto::SubscribeRequest>,
    ) -> Result<Response<Self::SubscribeStream>, Status> {
        let proto::SubscribeRequest { preview_length } = request.into_inner();
        let preview_length = usize::try_from(preview_length).unwrap_or(30);
        let receiver = self.service.subscribe().await;
        let stream = BroadcastStream::new(receiver).filter_map(move |result| match result {
            Ok(entry) => {
                let metadata = proto::ClipEntryMetadata::from(entry.metadata(Some(preview_length)));
                Some(Ok(proto::SubscribeEvent { metadata: Some(metadata) }))
            }
            Err(BroadcastStreamRecvError::Lagged(skipped)) => {
                tracing::warn!("Subscriber lagged, skipped {skipped} clip events");
                None
            }
        });

        Ok(Response::new(Box::pin(stream)))
    }
}
