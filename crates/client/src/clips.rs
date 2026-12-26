use std::pin::Pin;

use clipcat_base::{ClipEntry, ClipEntryMetadata, ClipboardKind};
use clipcat_proto as proto;
use futures::{Stream, StreamExt};
use tonic::Request;

use crate::{
    Client,
    error::{
        BatchRemoveClipError, ClearClipError, FlushClipError, GetClipError, GetCurrentClipError,
        GetLengthError, InsertClipError, ListClipError, MarkClipError, PromoteClipToSnippetError,
        RemoveClipError, SubscribeClipError, UpdateClipError,
    },
};

#[derive(Clone, Debug)]
pub enum ClipEvent {
    Inserted { metadata: ClipEntryMetadata },
    Removed { id: u64 },
    BatchRemoved { ids: Vec<u64> },
    Cleared,
    Marked { id: u64, kind: ClipboardKind },
    Replaced { old_id: u64, new_metadata: ClipEntryMetadata },
}

pub type SubscribeStream =
    Pin<Box<dyn Stream<Item = Result<ClipEvent, SubscribeClipError>> + Send>>;

fn subscribe_event_from_proto(
    kind: proto::subscribe_event::Kind,
) -> Result<ClipEvent, SubscribeClipError> {
    match kind {
        proto::subscribe_event::Kind::Inserted(proto::ClipInserted {
            metadata: Some(metadata),
        }) => Ok(ClipEvent::Inserted { metadata: ClipEntryMetadata::from(metadata) }),
        proto::subscribe_event::Kind::Inserted(proto::ClipInserted { metadata: None }) => {
            Err(SubscribeClipError::Status {
                source: tonic::Status::data_loss("ClipInserted missing metadata"),
            })
        }
        proto::subscribe_event::Kind::Removed(proto::ClipRemoved { id }) => {
            Ok(ClipEvent::Removed { id })
        }
        proto::subscribe_event::Kind::BatchRemoved(proto::ClipBatchRemoved { ids }) => {
            Ok(ClipEvent::BatchRemoved { ids })
        }
        proto::subscribe_event::Kind::Cleared(proto::ClipboardCleared {}) => Ok(ClipEvent::Cleared),
        proto::subscribe_event::Kind::Marked(proto::ClipMarked { id, kind }) => {
            let kind = proto::ClipboardKind::try_from(kind)
                .unwrap_or(proto::ClipboardKind::Clipboard)
                .into();
            Ok(ClipEvent::Marked { id, kind })
        }
        proto::subscribe_event::Kind::Replaced(proto::ClipReplaced {
            old_id,
            new_metadata: Some(new_metadata),
        }) => {
            Ok(ClipEvent::Replaced { old_id, new_metadata: ClipEntryMetadata::from(new_metadata) })
        }
        proto::subscribe_event::Kind::Replaced(proto::ClipReplaced {
            old_id: _,
            new_metadata: None,
        }) => Err(SubscribeClipError::Status {
            source: tonic::Status::data_loss("ClipReplaced missing new_metadata"),
        }),
    }
}

pub trait Clips {
    async fn get(&self, id: u64) -> Result<ClipEntry, GetClipError>;

    async fn get_current_clip(&self, kind: ClipboardKind)
    -> Result<ClipEntry, GetCurrentClipError>;

    async fn update(
        &self,
        id: u64,
        data: &[u8],
        mime: mime::Mime,
    ) -> Result<(bool, u64), UpdateClipError>;

    async fn mark(&self, id: u64, kind: ClipboardKind) -> Result<bool, MarkClipError>;

    async fn insert(
        &self,
        data: &[u8],
        mime: mime::Mime,
        clipboard_kind: ClipboardKind,
    ) -> Result<u64, InsertClipError>;

    async fn insert_clipboard(
        &self,
        data: &[u8],
        mime: mime::Mime,
    ) -> Result<u64, InsertClipError> {
        self.insert(data, mime, ClipboardKind::Clipboard).await
    }

    async fn insert_primary(&self, data: &[u8], mime: mime::Mime) -> Result<u64, InsertClipError> {
        self.insert(data, mime, ClipboardKind::Primary).await
    }

    async fn insert_snippet(
        &self,
        data: &[u8],
        mime: mime::Mime,
        name: Option<String>,
    ) -> Result<u64, InsertClipError>;

    async fn promote_to_snippet(
        &self,
        id: u64,
        name: Option<String>,
    ) -> Result<u64, PromoteClipToSnippetError>;

    async fn length(&self) -> Result<usize, GetLengthError>;

    async fn list(&self, preview_length: usize) -> Result<Vec<ClipEntryMetadata>, ListClipError>;

    async fn subscribe(&self, preview_length: usize)
    -> Result<SubscribeStream, SubscribeClipError>;

    async fn remove(&self, id: u64) -> Result<bool, RemoveClipError>;

    async fn batch_remove(&self, ids: &[u64]) -> Result<Vec<u64>, BatchRemoveClipError>;

    async fn clear(&self) -> Result<(), ClearClipError>;

    async fn flush(&self) -> Result<(), FlushClipError>;
}

impl Clips for Client {
    async fn get(&self, id: u64) -> Result<ClipEntry, GetClipError> {
        proto::ClipsClient::with_interceptor(self.channel.clone(), self.interceptor.clone())
            .max_decoding_message_size(self.max_decoding_message_size)
            .get(Request::new(proto::GetRequest { id }))
            .await
            .map_err(|source| GetClipError::Status { source, id })?
            .into_inner()
            .data
            .map_or_else(|| Err(GetClipError::Empty), |data| Ok(data.into()))
    }

    async fn get_current_clip(
        &self,
        kind: ClipboardKind,
    ) -> Result<ClipEntry, GetCurrentClipError> {
        proto::ClipsClient::with_interceptor(self.channel.clone(), self.interceptor.clone())
            .max_decoding_message_size(self.max_decoding_message_size)
            .get_current_clip(Request::new(proto::GetCurrentClipRequest { kind: kind.into() }))
            .await
            .map_err(|source| GetCurrentClipError::Status { source, kind })?
            .into_inner()
            .data
            .map_or_else(|| Err(GetCurrentClipError::Empty), |data| Ok(data.into()))
    }

    async fn update(
        &self,
        id: u64,
        data: &[u8],
        mime: mime::Mime,
    ) -> Result<(bool, u64), UpdateClipError> {
        let proto::UpdateResponse { ok, new_id } =
            proto::ClipsClient::with_interceptor(self.channel.clone(), self.interceptor.clone())
                .max_decoding_message_size(self.max_decoding_message_size)
                .update(Request::new(proto::UpdateRequest {
                    id,
                    data: data.to_owned(),
                    mime: mime.essence_str().to_owned(),
                }))
                .await
                .map_err(|source| UpdateClipError::Status { source })?
                .into_inner();
        Ok((ok, new_id))
    }

    async fn mark(&self, id: u64, kind: ClipboardKind) -> Result<bool, MarkClipError> {
        let proto::MarkResponse { ok } =
            proto::ClipsClient::with_interceptor(self.channel.clone(), self.interceptor.clone())
                .max_decoding_message_size(self.max_decoding_message_size)
                .mark(Request::new(proto::MarkRequest { id, kind: kind.into() }))
                .await
                .map_err(|source| MarkClipError::Status { source, id, kind })?
                .into_inner();
        Ok(ok)
    }

    async fn insert(
        &self,
        data: &[u8],
        mime: mime::Mime,
        clipboard_kind: ClipboardKind,
    ) -> Result<u64, InsertClipError> {
        let proto::InsertResponse { id } =
            proto::ClipsClient::with_interceptor(self.channel.clone(), self.interceptor.clone())
                .max_decoding_message_size(self.max_decoding_message_size)
                .insert(Request::new(proto::InsertRequest {
                    data: data.to_owned(),
                    mime: mime.essence_str().to_owned(),
                    target: Some(proto::insert_request::Target::Clipboard(
                        proto::ClipboardInsertTarget { kind: clipboard_kind.into() },
                    )),
                }))
                .await
                .map_err(|source| InsertClipError::Status { source })?
                .into_inner();
        Ok(id)
    }

    async fn insert_snippet(
        &self,
        data: &[u8],
        mime: mime::Mime,
        name: Option<String>,
    ) -> Result<u64, InsertClipError> {
        let proto::InsertResponse { id } =
            proto::ClipsClient::with_interceptor(self.channel.clone(), self.interceptor.clone())
                .max_decoding_message_size(self.max_decoding_message_size)
                .insert(Request::new(proto::InsertRequest {
                    data: data.to_owned(),
                    mime: mime.essence_str().to_owned(),
                    target: Some(proto::insert_request::Target::Snippet(
                        proto::SnippetInsertTarget { name },
                    )),
                }))
                .await
                .map_err(|source| InsertClipError::Status { source })?
                .into_inner();
        Ok(id)
    }

    async fn promote_to_snippet(
        &self,
        id: u64,
        name: Option<String>,
    ) -> Result<u64, PromoteClipToSnippetError> {
        let proto::PromoteToSnippetResponse { new_id } =
            proto::ClipsClient::with_interceptor(self.channel.clone(), self.interceptor.clone())
                .max_decoding_message_size(self.max_decoding_message_size)
                .promote_to_snippet(Request::new(proto::PromoteToSnippetRequest { id, name }))
                .await
                .map_err(|source| PromoteClipToSnippetError::Status { source, id })?
                .into_inner();
        Ok(new_id)
    }

    async fn length(&self) -> Result<usize, GetLengthError> {
        let proto::LengthResponse { length } =
            proto::ClipsClient::with_interceptor(self.channel.clone(), self.interceptor.clone())
                .max_decoding_message_size(self.max_decoding_message_size)
                .length(Request::new(()))
                .await
                .map_err(|source| GetLengthError::Status { source })?
                .into_inner();
        Ok(usize::try_from(length).unwrap_or(0))
    }

    async fn list(&self, preview_length: usize) -> Result<Vec<ClipEntryMetadata>, ListClipError> {
        // The server returns clips in copy/use order (newest first).
        let list =
            proto::ClipsClient::with_interceptor(self.channel.clone(), self.interceptor.clone())
                .max_decoding_message_size(self.max_decoding_message_size)
                .list(Request::new(proto::ListRequest {
                    preview_length: u64::try_from(preview_length).unwrap_or(30),
                }))
                .await
                .map_err(|source| ListClipError::Status { source })?
                .into_inner()
                .metadata
                .into_iter()
                .map(ClipEntryMetadata::from)
                .collect();
        Ok(list)
    }

    async fn subscribe(
        &self,
        preview_length: usize,
    ) -> Result<SubscribeStream, SubscribeClipError> {
        let stream =
            proto::ClipsClient::with_interceptor(self.channel.clone(), self.interceptor.clone())
                .max_decoding_message_size(self.max_decoding_message_size)
                .subscribe(Request::new(proto::SubscribeRequest {
                    preview_length: u64::try_from(preview_length).unwrap_or(30),
                }))
                .await
                .map_err(|source| SubscribeClipError::Status { source })?
                .into_inner();
        let mapped = stream.map(|item| match item {
            Ok(proto::SubscribeEvent { kind: Some(kind) }) => subscribe_event_from_proto(kind),
            Ok(proto::SubscribeEvent { kind: None }) => Err(SubscribeClipError::Status {
                source: tonic::Status::data_loss("SubscribeEvent missing kind"),
            }),
            Err(source) => Err(SubscribeClipError::Status { source }),
        });
        Ok(Box::pin(mapped))
    }

    async fn remove(&self, id: u64) -> Result<bool, RemoveClipError> {
        let proto::RemoveResponse { ok } =
            proto::ClipsClient::with_interceptor(self.channel.clone(), self.interceptor.clone())
                .max_decoding_message_size(self.max_decoding_message_size)
                .remove(Request::new(proto::RemoveRequest { id }))
                .await
                .map_err(|source| RemoveClipError::Status { source })?
                .into_inner();
        Ok(ok)
    }

    async fn batch_remove(&self, ids: &[u64]) -> Result<Vec<u64>, BatchRemoveClipError> {
        let proto::BatchRemoveResponse { ids } =
            proto::ClipsClient::with_interceptor(self.channel.clone(), self.interceptor.clone())
                .max_decoding_message_size(self.max_decoding_message_size)
                .batch_remove(Request::new(proto::BatchRemoveRequest { ids: Vec::from(ids) }))
                .await
                .map_err(|source| BatchRemoveClipError::Status { source })?
                .into_inner();
        Ok(ids)
    }

    async fn clear(&self) -> Result<(), ClearClipError> {
        proto::ClipsClient::with_interceptor(self.channel.clone(), self.interceptor.clone())
            .max_decoding_message_size(self.max_decoding_message_size)
            .clear(Request::new(()))
            .await
            .map(|_| ())
            .map_err(|source| ClearClipError::Status { source })
    }

    async fn flush(&self) -> Result<(), FlushClipError> {
        proto::ClipsClient::with_interceptor(self.channel.clone(), self.interceptor.clone())
            .max_decoding_message_size(self.max_decoding_message_size)
            .flush(Request::new(()))
            .await
            .map(|_| ())
            .map_err(|source| FlushClipError::Status { source })
    }
}
