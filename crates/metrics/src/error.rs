use std::net::SocketAddr;

use snafu::{Backtrace, Snafu};

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Snafu)]
#[snafu(visibility(pub))]
pub enum Error {
    #[snafu(display("Could not setup metrics, error: {source}"))]
    SetupMetrics { source: prometheus::Error, backtrace: Backtrace },

    #[snafu(display(
        "Error occurs while binding metrics server on `{listen_address}`, error: {source}"
    ))]
    BindMetricsServer { listen_address: SocketAddr, source: std::io::Error },

    #[snafu(display("Error occurs while serving metrics server, error: {message}"))]
    ServeMetricsServer { message: String },
}
