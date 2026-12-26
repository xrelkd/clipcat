use std::path::PathBuf;

/// Returns the default Unix domain socket path for the gRPC service.
#[inline]
#[must_use]
pub fn default_unix_domain_socket() -> PathBuf {
    crate::paths::project_runtime_dir().join("grpc.sock")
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
