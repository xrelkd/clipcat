use std::{pin::Pin, str::FromStr};

use clipcat_proto as proto;
use futures::{Stream, StreamExt as FuturesStreamExt};
use tokio_stream::{
    StreamExt as TokioStreamExt,
    wrappers::{BroadcastStream, errors::BroadcastStreamRecvError},
};
use tokio_util::sync::CancellationToken;
use tonic::{Request, Response, Status};

use crate::{coordinator::Coordinator, memory_store::ClipStoreEvent};

fn store_event_to_proto(event: ClipStoreEvent, preview_length: usize) -> proto::SubscribeEvent {
    let kind = match event {
        ClipStoreEvent::Inserted { entry, category } => {
            proto::subscribe_event::Kind::Inserted(proto::ClipInserted {
                metadata: Some(proto::ClipEntryMetadata::from(
                    entry.metadata(Some(preview_length), category),
                )),
            })
        }
        ClipStoreEvent::Removed { id } => {
            proto::subscribe_event::Kind::Removed(proto::ClipRemoved { id })
        }
        ClipStoreEvent::BatchRemoved { ids } => {
            proto::subscribe_event::Kind::BatchRemoved(proto::ClipBatchRemoved { ids })
        }
        ClipStoreEvent::Cleared => {
            proto::subscribe_event::Kind::Cleared(proto::ClipboardCleared {})
        }
        ClipStoreEvent::Marked { id, kind } => {
            proto::subscribe_event::Kind::Marked(proto::ClipMarked {
                id,
                kind: proto::ClipboardKind::from(kind) as i32,
            })
        }
        ClipStoreEvent::Replaced { old_id, new_entry, category } => {
            proto::subscribe_event::Kind::Replaced(proto::ClipReplaced {
                old_id,
                new_metadata: Some(proto::ClipEntryMetadata::from(
                    new_entry.metadata(Some(preview_length), category),
                )),
            })
        }
    };

    proto::SubscribeEvent { kind: Some(kind) }
}

pub struct ClipsService {
    service: Coordinator,
    shutdown: CancellationToken,
}

impl ClipsService {
    pub const fn new(service: Coordinator, shutdown: CancellationToken) -> Self {
        Self { service, shutdown }
    }
}

#[tonic::async_trait]
impl proto::Clips for ClipsService {
    type SubscribeStream =
        Pin<Box<dyn Stream<Item = Result<proto::SubscribeEvent, Status>> + Send + 'static>>;

    async fn insert(
        &self,
        request: Request<proto::InsertRequest>,
    ) -> Result<Response<proto::InsertResponse>, Status> {
        let proto::InsertRequest { data, mime, target } = request.into_inner();
        let mime = mime::Mime::from_str(&mime).unwrap_or(mime::APPLICATION_OCTET_STREAM);

        let id = match target {
            Some(proto::insert_request::Target::Snippet(snippet)) => self
                .service
                .insert_snippet(snippet.name, &data, &mime)
                .await
                .map_err(|err| Status::internal(format!("Failed to insert snippet: {err}")))?,
            Some(proto::insert_request::Target::Clipboard(clipboard)) => {
                let kind = clipcat_base::ClipboardKind::from(clipboard.kind);
                let entry =
                    clipcat_base::ClipEntry::new(&data, &mime, kind, None).unwrap_or_default();
                let id = self
                    .service
                    .insert_normal(entry)
                    .await
                    .map_err(|err| Status::internal(format!("Failed to insert clip: {err}")))?;
                if let Err(err) = self.service.mark(id, kind).await {
                    tracing::warn!("Failed to mark inserted clip {id}: {err}");
                }
                id
            }
            None => {
                return Err(Status::invalid_argument("InsertRequest.target is required"));
            }
        };

        Ok(Response::new(proto::InsertResponse { id }))
    }

    async fn promote_to_snippet(
        &self,
        request: Request<proto::PromoteToSnippetRequest>,
    ) -> Result<Response<proto::PromoteToSnippetResponse>, Status> {
        let proto::PromoteToSnippetRequest { id, name } = request.into_inner();
        let new_id = self.service.promote_to_snippet(id, name).await.map_err(|err| match err {
            crate::error::Error::ClipNotFound { .. } => Status::not_found(err.to_string()),
            crate::error::Error::ClipAlreadySnippet { .. }
            | crate::error::Error::UnsupportedSnippetMime { .. }
            | crate::error::Error::EmptySnippetContent
            | crate::error::Error::InvalidSnippetUtf8 { .. }
            | crate::error::Error::InvalidSnippetContent => {
                Status::invalid_argument(err.to_string())
            }
            _ => Status::internal(format!("Failed to promote clip to snippet: {err}")),
        })?;

        Ok(Response::new(proto::PromoteToSnippetResponse { new_id }))
    }

    async fn remove(
        &self,
        request: Request<proto::RemoveRequest>,
    ) -> Result<Response<proto::RemoveResponse>, Status> {
        let id = request.into_inner().id;
        let ok = self
            .service
            .remove(id)
            .await
            .map_err(|err| Status::internal(format!("Failed to remove clip/snippet: {err}")))?;
        Ok(Response::new(proto::RemoveResponse { ok }))
    }

    async fn batch_remove(
        &self,
        request: Request<proto::BatchRemoveRequest>,
    ) -> Result<Response<proto::BatchRemoveResponse>, Status> {
        let ids = self.service.batch_remove(&request.into_inner().ids).await;
        Ok(Response::new(proto::BatchRemoveResponse { ids }))
    }

    async fn clear(&self, _request: Request<()>) -> Result<Response<()>, Status> {
        self.service
            .clear()
            .await
            .map_err(|err| Status::internal(format!("Failed to clear clips: {err}")))?;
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
        let (ok, new_id) =
            self.service.replace(id, &data, &mime).await.map_err(|err| match err {
                crate::error::Error::ClipNotFound { .. } => Status::not_found(err.to_string()),
                crate::error::Error::SnippetNotEditable { .. }
                | crate::error::Error::SnippetImageEditUnsupported
                | crate::error::Error::UnsupportedSnippetMime { .. }
                | crate::error::Error::EmptySnippetContent
                | crate::error::Error::InvalidSnippetUtf8 { .. }
                | crate::error::Error::InvalidSnippetContent => {
                    Status::invalid_argument(err.to_string())
                }
                _ => Status::internal(format!("Failed to update clip: {err}")),
            })?;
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
        Ok(Response::new(proto::MarkResponse { ok }))
    }

    async fn length(
        &self,
        _request: Request<()>,
    ) -> Result<Response<proto::LengthResponse>, Status> {
        let length = self.service.len().await as u64;
        Ok(Response::new(proto::LengthResponse { length }))
    }

    async fn flush(&self, _request: Request<()>) -> Result<Response<()>, Status> {
        self.service
            .flush()
            .await
            .map_err(|err| Status::internal(format!("Failed to flush clips: {err}")))?;
        Ok(Response::new(()))
    }

    async fn subscribe(
        &self,
        request: Request<proto::SubscribeRequest>,
    ) -> Result<Response<Self::SubscribeStream>, Status> {
        let proto::SubscribeRequest { preview_length } = request.into_inner();
        let preview_length = usize::try_from(preview_length).unwrap_or(30);
        let receiver = self.service.subscribe().await;
        let stream =
            TokioStreamExt::filter_map(
                BroadcastStream::new(receiver),
                move |result| match result {
                    Ok(event) => Some(Ok(store_event_to_proto(event, preview_length))),
                    Err(BroadcastStreamRecvError::Lagged(skipped)) => {
                        tracing::warn!("Subscriber lagged, skipped {skipped} clip events");
                        None
                    }
                },
            );

        let shutdown = self.shutdown.clone();
        let stream = FuturesStreamExt::take_until(stream, async move {
            shutdown.cancelled().await;
        });

        Ok(Response::new(Box::pin(stream)))
    }
}
