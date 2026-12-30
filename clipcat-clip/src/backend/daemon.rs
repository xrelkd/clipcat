use std::time::Duration;

use clipcat_base::ClipboardKind;
use clipcat_client::{Client, Clips as _};
use snafu::ResultExt;
use tokio::time::timeout;

use crate::{
    backend::DaemonTarget,
    error::{self, Error},
};

async fn connect(target: &DaemonTarget) -> Result<Client, Error> {
    let fut = Client::builder()
        .grpc_endpoint(target.endpoint.clone())
        .access_token(target.access_token.clone())
        .max_decoding_message_size(target.grpc_max_message_size)
        .build();
    timeout(target.timeout, fut)
        .await
        .map_err(|_| Error::DaemonTimeout {
            operation: "connect".to_owned(),
            timeout_ms: duration_ms(target.timeout),
        })?
        .map_err(|source| Error::ConnectDaemon {
            endpoint: target.endpoint.clone(),
            source: Box::new(source),
        })
}

/// # Errors
pub async fn probe(target: &DaemonTarget) -> Result<(), Error> {
    let client = connect(target).await?;
    let fut = client.length();
    let _len = timeout(target.timeout, fut)
        .await
        .map_err(|_| Error::DaemonTimeout {
            operation: "probe".to_owned(),
            timeout_ms: duration_ms(target.timeout),
        })?
        .map_err(|source| Error::ClientOperation {
            operation: "length".to_owned(),
            message: source.to_string(),
        })?;
    Ok(())
}

/// # Errors
pub async fn copy(
    target: &DaemonTarget,
    data: &[u8],
    mime: mime::Mime,
    kind: ClipboardKind,
) -> Result<u64, Error> {
    let client = connect(target).await?;
    let fut = client.insert(data, mime, kind);
    timeout(target.timeout, fut)
        .await
        .map_err(|_| Error::DaemonTimeout {
            operation: "insert".to_owned(),
            timeout_ms: duration_ms(target.timeout),
        })?
        .map_err(|source| Error::ClientOperation {
            operation: "insert".to_owned(),
            message: source.to_string(),
        })
}

/// # Errors
pub async fn paste(
    target: &DaemonTarget,
    kind: ClipboardKind,
) -> Result<crate::backend::PasteOutput, Error> {
    let client = connect(target).await?;
    let fut = client.get_current_clip(kind);
    let clip = timeout(target.timeout, fut)
        .await
        .map_err(|_| Error::DaemonTimeout {
            operation: "get_current_clip".to_owned(),
            timeout_ms: duration_ms(target.timeout),
        })?
        .map_err(|source| Error::ClientOperation {
            operation: "get_current_clip".to_owned(),
            message: source.to_string(),
        })?;
    let mime = clip.mime();
    let data = clip.encoded().context(error::EncodeClipEntrySnafu)?;
    Ok(crate::backend::PasteOutput { data, mime })
}

fn duration_ms(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}
