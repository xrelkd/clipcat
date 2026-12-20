use std::path::{Path, PathBuf};

use directories::BaseDirs;

/// Returns the default Unix domain socket path for the gRPC service.
#[inline]
#[must_use]
pub fn default_unix_domain_socket() -> PathBuf {
    let runtime_dir = BaseDirs::new()
        .and_then(|base_dirs| base_dirs.runtime_dir().map(Path::to_path_buf))
        .unwrap_or_else(std::env::temp_dir);
    [runtime_dir, PathBuf::from(crate::PROJECT_NAME), PathBuf::from("grpc.sock")]
        .into_iter()
        .collect()
}

/// Returns the default gRPC server endpoint URI.
///
/// Falls back to the local TCP endpoint if the socket path cannot be
/// represented as a URI.
#[inline]
#[must_use]
pub fn default_server_endpoint() -> http::Uri {
    let socket = default_unix_domain_socket().display().to_string();
    http::Uri::try_from(socket).unwrap_or_else(|_| http::Uri::from_static("http://127.0.0.1:45045"))
}
