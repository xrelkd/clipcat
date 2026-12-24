use std::{net::SocketAddr, str::FromStr, sync::LazyLock};

use axum::{
    Router,
    body::Body,
    extract::Extension,
    http::{HeaderValue, StatusCode, header},
    response::Response,
    routing,
};
use bytes::{BufMut, BytesMut};
use mime::Mime;
use prometheus::{Encoder, TextEncoder};
use snafu::ResultExt;
use tokio::net::TcpListener;

use crate::{
    error::{self, Error},
    traits,
};

#[cfg_attr(
    not(test),
    expect(dead_code, reason = "Kept for future use when OpenMetrics format is supported")
)]
static OPENMETRICS_TEXT: LazyLock<Mime> = LazyLock::new(|| {
    Mime::from_str("application/openmetrics-text; version=1.0.0; charset=utf-8")
        .unwrap_or(mime::TEXT_PLAIN)
});
static ENCODER: LazyLock<TextEncoder> = LazyLock::new(TextEncoder::new);

async fn metrics<Metrics>(Extension(metrics): Extension<Metrics>) -> Response<Body>
where
    Metrics: traits::Metrics + 'static,
{
    let mut buffer = BytesMut::new().writer();
    if let Err(err) = ENCODER.encode(&metrics.gather(), &mut buffer) {
        tracing::error!("Failed to encode metrics: {err}");
        let mut res = Response::new(Body::from("failed to encode metrics"));
        *res.status_mut() = StatusCode::INTERNAL_SERVER_ERROR;
        return res;
    }

    let mut res = Response::new(Body::from(buffer.into_inner().freeze()));
    drop(
        res.headers_mut()
            .insert(header::CONTENT_TYPE, HeaderValue::from_static(ENCODER.format_type())),
    );
    res
}

fn metrics_index<Metrics>(m: Metrics) -> Router
where
    Metrics: traits::Metrics + 'static,
{
    Router::new().route("/metrics", routing::get(metrics::<Metrics>)).layer(Extension(m))
}

/// # Errors
///
/// * if it cannot bind server
pub async fn start_metrics_server<Metrics, ShutdownSignal>(
    listen_address: SocketAddr,
    metrics: Metrics,
    shutdown_signal: ShutdownSignal,
) -> Result<(), Error>
where
    Metrics: Clone + traits::Metrics + Send + 'static,
    ShutdownSignal: Future<Output = ()> + Send + 'static,
{
    let middleware_stack = tower::ServiceBuilder::new();

    let router = Router::new()
        .merge(metrics_index(metrics))
        .layer(middleware_stack)
        .into_make_service_with_connect_info::<SocketAddr>();

    let listener = TcpListener::bind(&listen_address)
        .await
        .context(error::BindMetricsServerSnafu { listen_address })?;
    axum::serve(listener, router)
        .with_graceful_shutdown(shutdown_signal)
        .await
        .map_err(|err| Error::ServeMetricsServer { message: err.to_string() })
}

#[cfg(test)]
mod tests {
    use std::sync::LazyLock;

    use crate::server::{ENCODER, OPENMETRICS_TEXT};

    #[test]
    fn test_lazy_lock() {
        let _ = LazyLock::force(&OPENMETRICS_TEXT);
        let _ = LazyLock::force(&ENCODER);
    }

    #[test]
    fn test_openmetrics_text_content_type() {
        assert_eq!(OPENMETRICS_TEXT.type_(), "application");
        assert_eq!(OPENMETRICS_TEXT.subtype(), "openmetrics-text");
        assert!(OPENMETRICS_TEXT.suffix().is_none());
        assert_eq!(OPENMETRICS_TEXT.get_param("charset").unwrap(), "utf-8");
        assert_eq!(OPENMETRICS_TEXT.get_param("version").unwrap(), "1.0.0");
    }
}
