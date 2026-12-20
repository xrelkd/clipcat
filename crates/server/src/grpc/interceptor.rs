use std::fmt;

use tonic::{Request, Status, metadata::AsciiMetadataValue};

use crate::metrics;

#[derive(Clone, Debug, Default)]
pub struct Interceptor {
    authorization_metadata_value: Option<AsciiMetadataValue>,
}

impl Interceptor {
    pub fn new<S>(access_token: Option<S>) -> Self
    where
        S: fmt::Display,
    {
        let authorization_metadata_value = match access_token {
            Some(token) if token.to_string().is_empty() => None,
            Some(token) => AsciiMetadataValue::try_from(format!("Bearer {token}"))
                .map_err(|err| {
                    tracing::warn!("{err}");
                })
                .ok(),
            None => None,
        };

        Self { authorization_metadata_value }
    }
}

impl tonic::service::Interceptor for Interceptor {
    fn call(&mut self, req: Request<()>) -> Result<Request<()>, Status> {
        metrics::grpc::REQUESTS_TOTAL.inc();

        if let Some(ref expected) = self.authorization_metadata_value {
            match req.metadata().get("authorization") {
                Some(token) if expected == token => Ok(req),
                _ => Err(Status::unauthenticated("No valid authorization token")),
            }
        } else {
            Ok(req)
        }
    }
}

#[cfg(test)]
mod tests {
    use tonic::{Request, metadata::MetadataValue, service::Interceptor as _};

    use super::Interceptor;

    #[test]
    fn allows_requests_when_no_access_token_is_configured() {
        let mut interceptor = Interceptor::new(None::<String>);
        let req = Request::new(());
        assert!(interceptor.call(req).is_ok());
    }

    #[test]
    fn empty_access_token_disables_authentication() {
        let mut interceptor = Interceptor::new(Some(String::new()));
        let req = Request::new(());
        assert!(interceptor.call(req).is_ok());
    }

    #[test]
    fn rejects_missing_or_invalid_authorization_header() {
        let mut interceptor = Interceptor::new(Some("secret-token".to_string()));

        let missing = Request::new(());
        let err = interceptor.call(missing).unwrap_err();
        assert_eq!(err.code(), tonic::Code::Unauthenticated);

        let mut invalid = Request::new(());
        let _unused = invalid
            .metadata_mut()
            .insert("authorization", MetadataValue::from_static("Bearer wrong"));
        let err = interceptor.call(invalid).unwrap_err();
        assert_eq!(err.code(), tonic::Code::Unauthenticated);
    }

    #[test]
    fn accepts_valid_bearer_token() {
        let mut interceptor = Interceptor::new(Some("secret-token".to_string()));
        let mut req = Request::new(());
        let _unused = req
            .metadata_mut()
            .insert("authorization", MetadataValue::from_static("Bearer secret-token"));
        assert!(interceptor.call(req).is_ok());
    }
}
