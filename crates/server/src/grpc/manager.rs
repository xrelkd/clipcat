use std::{pin::Pin, str::FromStr};

use clipcat_proto as proto;
use futures::Stream;
use tokio_stream::{
    StreamExt,
    wrappers::{BroadcastStream, errors::BroadcastStreamRecvError},
};
use tonic::{Request, Response, Status};

use crate::{ClipboardManager, notification};

pub struct ManagerService<Notification> {
    manager: ClipboardManager<Notification>,
}

impl<Notification> ManagerService<Notification> {
    pub const fn new(manager: ClipboardManager<Notification>) -> Self { Self { manager } }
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
            .manager
            .insert(
                clipcat_base::ClipEntry::new(&data, &mime, kind.into(), None).unwrap_or_default(),
            )
            .await;
        let _unused = self.manager.mark(id, kind.into()).await;
        Ok(Response::new(proto::InsertResponse { id }))
    }

    async fn remove(
        &self,
        request: Request<proto::RemoveRequest>,
    ) -> Result<Response<proto::RemoveResponse>, Status> {
        let id = request.into_inner().id;
        let ok = self.manager.remove(id).await;
        Ok(Response::new(proto::RemoveResponse { ok }))
    }

    async fn batch_remove(
        &self,
        request: Request<proto::BatchRemoveRequest>,
    ) -> Result<Response<proto::BatchRemoveResponse>, Status> {
        let mut ids = Vec::new();
        for id in request.into_inner().ids {
            if self.manager.remove(id).await {
                ids.push(id);
            }
        }
        Ok(Response::new(proto::BatchRemoveResponse { ids }))
    }

    async fn clear(&self, _request: Request<()>) -> Result<Response<()>, Status> {
        self.manager.clear().await;
        Ok(Response::new(()))
    }

    async fn get(
        &self,
        request: Request<proto::GetRequest>,
    ) -> Result<Response<proto::GetResponse>, Status> {
        let proto::GetRequest { id } = request.into_inner();
        let data = self.manager.get(id).await.map(Into::into);
        Ok(Response::new(proto::GetResponse { data }))
    }

    async fn get_current_clip(
        &self,
        request: Request<proto::GetCurrentClipRequest>,
    ) -> Result<Response<proto::GetCurrentClipResponse>, Status> {
        let kind = request.into_inner().kind.into();
        let data = self.manager.get_current_clip(kind).await.map(Into::into);
        Ok(Response::new(proto::GetCurrentClipResponse { data }))
    }

    async fn list(
        &self,
        request: Request<proto::ListRequest>,
    ) -> Result<Response<proto::ListResponse>, Status> {
        let proto::ListRequest { preview_length } = request.into_inner();
        let metadata = self
            .manager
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
        let (ok, new_id) = self.manager.replace(id, &data, &mime).await;
        Ok(Response::new(proto::UpdateResponse { ok, new_id }))
    }

    async fn mark(
        &self,
        request: Request<proto::MarkRequest>,
    ) -> Result<Response<proto::MarkResponse>, Status> {
        let proto::MarkRequest { id, kind } = request.into_inner();
        let ok = self.manager.mark(id, kind.into()).await.is_ok();
        Ok(Response::new(proto::MarkResponse { ok }))
    }

    async fn length(
        &self,
        _request: Request<()>,
    ) -> Result<Response<proto::LengthResponse>, Status> {
        let length = self.manager.len().await as u64;
        Ok(Response::new(proto::LengthResponse { length }))
    }

    async fn subscribe(
        &self,
        request: Request<proto::SubscribeRequest>,
    ) -> Result<Response<Self::SubscribeStream>, Status> {
        let proto::SubscribeRequest { preview_length } = request.into_inner();
        let preview_length = usize::try_from(preview_length).unwrap_or(30);
        let receiver = self.manager.subscribe().await;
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
