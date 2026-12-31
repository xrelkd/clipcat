pub mod daemon;
pub mod direct;

use std::{env, time::Duration};

use crate::{
    config::{Mode, OnUnavailable},
    error::Error,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BackendKind {
    Daemon,
    Direct,
}

#[derive(Clone, Debug)]
pub struct DaemonTarget {
    pub endpoint: http::Uri,
    pub access_token: Option<String>,
    pub grpc_max_message_size: usize,
    pub timeout: Duration,
}

#[derive(Clone, Debug)]
pub struct ResolvedBackend {
    pub kind: BackendKind,
    pub daemon: Option<DaemonTarget>,
}

#[derive(Clone, Debug)]
pub struct PasteOutput {
    pub data: Vec<u8>,
    pub mime: mime::Mime,
}

#[derive(Clone, Debug)]
pub struct ResolveInput {
    pub mode: Mode,
    pub endpoint: Option<String>,
    pub ssh_endpoint: Option<String>,
    pub access_token: Option<String>,
    pub grpc_max_message_size: usize,
    pub timeout: Duration,
    pub on_unavailable: OnUnavailable,
}

impl ResolveInput {
    /// # Errors
    pub async fn resolve(&self) -> Result<ResolvedBackend, Error> {
        match self.mode {
            Mode::Direct => Ok(ResolvedBackend { kind: BackendKind::Direct, daemon: None }),
            Mode::Daemon => {
                let endpoint = self.explicit_or_default_endpoint()?.ok_or_else(|| {
                    Error::DaemonUnavailable {
                        reason: "no daemon endpoint configured (use --endpoint or config)"
                            .to_string(),
                    }
                })?;
                Ok(ResolvedBackend {
                    kind: BackendKind::Daemon,
                    daemon: Some(self.daemon_target(endpoint)),
                })
            }
            Mode::Auto => self.resolve_auto().await,
        }
    }

    fn daemon_target(&self, endpoint: http::Uri) -> DaemonTarget {
        DaemonTarget {
            endpoint,
            access_token: self.access_token.clone(),
            grpc_max_message_size: self.grpc_max_message_size,
            timeout: self.timeout,
        }
    }

    fn parse_endpoint(value: &str) -> Result<http::Uri, Error> {
        value.parse().map_err(|source| Error::ParseEndpoint { value: value.to_owned(), source })
    }

    fn explicit_or_default_endpoint(&self) -> Result<Option<http::Uri>, Error> {
        self.endpoint.as_deref().map(Self::parse_endpoint).transpose()
    }

    fn ssh_endpoint(&self) -> Result<Option<http::Uri>, Error> {
        if let Some(endpoint) = self.ssh_endpoint.as_deref() {
            return Ok(Some(Self::parse_endpoint(endpoint)?));
        }
        if let Some(endpoint) = self.endpoint.as_deref() {
            return Ok(Some(Self::parse_endpoint(endpoint)?));
        }
        Ok(Some(Self::parse_endpoint(clipcat_base::DEFAULT_CLIP_SSH_FORWARD_ENDPOINT)?))
    }

    async fn resolve_auto(&self) -> Result<ResolvedBackend, Error> {
        if let Some(endpoint) = self.explicit_or_default_endpoint()? {
            return self.resolve_explicit_daemon(endpoint).await;
        }

        if is_ssh_session() {
            let endpoint = self.ssh_endpoint()?.ok_or_else(|| Error::DaemonUnavailable {
                reason: "SSH session detected but no SSH endpoint resolved".to_string(),
            })?;
            return match daemon::probe(&self.daemon_target(endpoint.clone())).await {
                Ok(()) => Ok(ResolvedBackend {
                    kind: BackendKind::Daemon,
                    daemon: Some(self.daemon_target(endpoint)),
                }),
                Err(err) => Err(Error::DaemonUnavailable {
                    reason: format!("SSH session detected but daemon endpoint unavailable: {err}"),
                }),
            };
        }

        if has_local_display() {
            let local = clipcat_base::config::default_server_endpoint();
            if daemon::probe(&self.daemon_target(local.clone())).await.is_ok() {
                return Ok(ResolvedBackend {
                    kind: BackendKind::Daemon,
                    daemon: Some(self.daemon_target(local)),
                });
            }
            return Ok(ResolvedBackend { kind: BackendKind::Direct, daemon: None });
        }

        let local = clipcat_base::config::default_server_endpoint();
        match daemon::probe(&self.daemon_target(local.clone())).await {
            Ok(()) => Ok(ResolvedBackend {
                kind: BackendKind::Daemon,
                daemon: Some(self.daemon_target(local)),
            }),
            Err(err) => Err(Error::DaemonUnavailable {
                reason: format!("no usable clipboard backend found: {err}"),
            }),
        }
    }

    async fn resolve_explicit_daemon(&self, endpoint: http::Uri) -> Result<ResolvedBackend, Error> {
        let target = self.daemon_target(endpoint);
        match daemon::probe(&target).await {
            Ok(()) => Ok(ResolvedBackend { kind: BackendKind::Daemon, daemon: Some(target) }),
            Err(err) => match self.on_unavailable {
                OnUnavailable::Fail => Err(Error::DaemonUnavailable {
                    reason: format!("explicit endpoint unavailable: {err}"),
                }),
                OnUnavailable::FallbackDirect => {
                    tracing::warn!("Daemon unavailable ({err}), falling back to direct backend");
                    Ok(ResolvedBackend { kind: BackendKind::Direct, daemon: None })
                }
            },
        }
    }
}

#[must_use]
pub fn is_ssh_session() -> bool {
    is_ssh_session_env(|key| env::var_os(key).map(|v| v.to_string_lossy().into_owned()))
}

#[must_use]
pub fn has_local_display() -> bool {
    has_local_display_env(|key| env::var_os(key).map(|v| v.to_string_lossy().into_owned()))
}

fn is_ssh_session_env<F>(get: F) -> bool
where
    F: Fn(&str) -> Option<String>,
{
    ["SSH_CONNECTION", "SSH_TTY", "SSH_CLIENT"]
        .into_iter()
        .any(|key| get(key).is_some_and(|v| !v.is_empty()))
}

fn has_local_display_env<F>(get: F) -> bool
where
    F: Fn(&str) -> Option<String>,
{
    ["WAYLAND_DISPLAY", "DISPLAY"].into_iter().any(|key| get(key).is_some_and(|v| !v.is_empty()))
}

#[cfg(test)]
mod tests {
    use std::{collections::HashMap, time::Duration};

    use super::{ResolveInput, has_local_display_env, is_ssh_session_env};
    use crate::{
        config::{Mode, OnUnavailable},
        error::Error,
    };

    fn env(map: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let map: HashMap<String, String> =
            map.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect();
        move |key| map.get(key).cloned()
    }

    #[test]
    fn parse_endpoint_accepts_http_uri() {
        let uri =
            ResolveInput::parse_endpoint(clipcat_base::DEFAULT_CLIP_SSH_FORWARD_ENDPOINT).unwrap();
        assert_eq!(
            uri.to_string(),
            format!("{}/", clipcat_base::DEFAULT_CLIP_SSH_FORWARD_ENDPOINT)
        );
    }

    #[test]
    fn parse_endpoint_rejects_invalid_uri() {
        let err = ResolveInput::parse_endpoint("http://[::1").unwrap_err();
        assert!(matches!(err, Error::ParseEndpoint { .. }));
    }

    #[test]
    fn ssh_session_detection_requires_non_empty_value() {
        assert!(is_ssh_session_env(env(&[("SSH_CONNECTION", "1")])));
        assert!(is_ssh_session_env(env(&[("SSH_TTY", "/dev/pts/0")])));
        assert!(!is_ssh_session_env(env(&[("SSH_CONNECTION", "")])));
        assert!(!is_ssh_session_env(env(&[])));
    }

    #[test]
    fn local_display_detection_requires_non_empty_value() {
        assert!(has_local_display_env(env(&[("WAYLAND_DISPLAY", "wayland-0")])));
        assert!(has_local_display_env(env(&[("DISPLAY", ":0")])));
        assert!(!has_local_display_env(env(&[("DISPLAY", "")])));
        assert!(!has_local_display_env(env(&[])));
    }

    #[test]
    fn ssh_endpoint_defaults_to_forward_port() {
        let input = ResolveInput {
            mode: Mode::Auto,
            endpoint: None,
            ssh_endpoint: None,
            access_token: None,
            grpc_max_message_size: 1024,
            timeout: Duration::from_millis(100),
            on_unavailable: OnUnavailable::Fail,
        };
        let uri = input.ssh_endpoint().unwrap().unwrap();
        assert_eq!(
            uri.to_string(),
            format!("{}/", clipcat_base::DEFAULT_CLIP_SSH_FORWARD_ENDPOINT)
        );
    }

    #[test]
    fn ssh_endpoint_prefers_explicit_ssh_endpoint() {
        let input = ResolveInput {
            mode: Mode::Auto,
            endpoint: Some("http://127.0.0.1:45045".to_owned()),
            ssh_endpoint: Some("http://127.0.0.1:19999".to_owned()),
            access_token: None,
            grpc_max_message_size: 1024,
            timeout: Duration::from_millis(100),
            on_unavailable: OnUnavailable::Fail,
        };
        let uri = input.ssh_endpoint().unwrap().unwrap();
        assert_eq!(uri.to_string(), "http://127.0.0.1:19999/");
    }

    #[tokio::test]
    async fn daemon_mode_without_endpoint_fails() {
        let input = ResolveInput {
            mode: Mode::Daemon,
            endpoint: None,
            ssh_endpoint: None,
            access_token: None,
            grpc_max_message_size: 1024,
            timeout: Duration::from_millis(100),
            on_unavailable: OnUnavailable::Fail,
        };
        let err = input.resolve().await.unwrap_err();
        assert!(matches!(err, Error::DaemonUnavailable { .. }));
    }

    #[tokio::test]
    async fn direct_mode_resolves_without_probe() {
        let input = ResolveInput {
            mode: Mode::Direct,
            endpoint: None,
            ssh_endpoint: None,
            access_token: None,
            grpc_max_message_size: 1024,
            timeout: Duration::from_millis(100),
            on_unavailable: OnUnavailable::Fail,
        };
        let resolved = input.resolve().await.unwrap();
        assert!(matches!(resolved.kind, super::BackendKind::Direct));
        assert!(resolved.daemon.is_none());
    }
}
