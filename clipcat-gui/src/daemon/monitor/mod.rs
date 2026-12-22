mod config;
pub mod error;
mod ownership;

use std::{process::Stdio, time::Duration};

use clipcat_client::{Client, System};
use snafu::ResultExt;
use tokio::{process::Command, time};

use self::error::{SpawnDaemonProgramSnafu, WaitDaemonProcessSnafu};
pub use self::{
    config::MonitorConfig,
    error::{Error, Result},
    ownership::Ownership,
};
use crate::config::DaemonAutostart;

/// Monitors and optionally manages a `clipcatd` child process.
#[derive(Debug)]
pub struct DaemonMonitor {
    ownership: Ownership,
    child: Option<tokio::process::Child>,
}

impl DaemonMonitor {
    /// Ensures a daemon is available according to config.
    ///
    /// If a daemon is already reachable, attaches to it. If not reachable and
    /// autostart is enabled for a local endpoint, spawns `clipcatd` and waits
    /// for readiness.
    ///
    /// # Errors
    ///
    /// Returns an error when spawning the daemon or waiting for readiness
    /// fails.
    pub async fn ensure_running(config: &MonitorConfig) -> Result<Self> {
        if probe_daemon(config).await {
            tracing::info!("Connected to existing clipcatd at `{}`", config.endpoint);
            return Ok(Self { ownership: Ownership::External, child: None });
        }

        if config.autostart != DaemonAutostart::IfNeeded {
            tracing::info!(
                "clipcatd is not reachable at `{}` and autostart is disabled",
                config.endpoint
            );
            return Ok(Self { ownership: Ownership::External, child: None });
        }

        if !is_local_endpoint(&config.endpoint) {
            tracing::warn!(
                "clipcatd is not reachable at `{}`; refusing to auto-start non-local endpoint",
                config.endpoint
            );
            return Ok(Self { ownership: Ownership::External, child: None });
        }

        tracing::info!(
            "clipcatd is not reachable at `{}`; starting `{}`",
            config.endpoint,
            config.program.display()
        );
        let mut child = spawn_daemon(config)?;

        if let Some(status) = child.try_wait().context(WaitDaemonProcessSnafu)? {
            tracing::warn!(
                "Spawned clipcatd exited early with status {status}; it may have failed to start"
            );
        }

        wait_for_ready(config, &mut child).await?;

        tracing::info!(
            "Started clipcatd (pid: {:?}) for endpoint `{}`",
            child.id(),
            config.endpoint
        );

        Ok(Self { ownership: Ownership::GuiChild, child: Some(child) })
    }

    #[must_use]
    pub const fn ownership(&self) -> Ownership { self.ownership }

    /// Stops the owned daemon process, if any.
    pub async fn shutdown(&mut self) {
        let Some(child) = self.child.as_mut() else {
            return;
        };

        let Some(pid) = child.id() else {
            return;
        };

        tracing::info!("Stopping GUI-managed clipcatd (pid: {pid})");
        terminate_child(child);

        match time::timeout(Duration::from_secs(5), child.wait()).await {
            Ok(Ok(status)) => {
                tracing::info!("GUI-managed clipcatd exited with status {status}");
            }
            Ok(Err(err)) => {
                tracing::warn!("Failed to wait for GUI-managed clipcatd: {err}");
            }
            Err(_) => {
                tracing::warn!("Timed out waiting for GUI-managed clipcatd to exit; killing it");
                if let Err(err) = child.start_kill() {
                    tracing::warn!("Failed to kill GUI-managed clipcatd: {err}");
                }
                match child.wait().await {
                    Ok(status) => {
                        tracing::info!("GUI-managed clipcatd killed, status {status}");
                    }
                    Err(err) => {
                        tracing::warn!("Failed to wait for killed GUI-managed clipcatd: {err}");
                    }
                }
            }
        }

        self.child = None;
    }
}

async fn probe_daemon(config: &MonitorConfig) -> bool {
    let Ok(client) = Client::builder()
        .grpc_endpoint(config.endpoint.clone())
        .access_token(config.access_token.clone())
        .max_decoding_message_size(config.grpc_max_message_size)
        .build()
        .await
    else {
        return false;
    };

    time::timeout(Duration::from_secs(2), client.get_version()).await.is_ok_and(|r| r.is_ok())
}

async fn wait_for_ready(config: &MonitorConfig, child: &mut tokio::process::Child) -> Result<()> {
    let deadline = time::Instant::now() + Duration::from_secs(10);
    loop {
        if probe_daemon(config).await {
            return Ok(());
        }

        if let Some(status) = child.try_wait().context(WaitDaemonProcessSnafu)? {
            tracing::warn!("clipcatd exited before becoming ready: {status}");
            return Err(Error::SpawnedDaemonExited { status: status.to_string() });
        }

        if time::Instant::now() >= deadline {
            return Err(Error::WaitDaemonReadyTimeout { endpoint: config.endpoint.clone() });
        }

        time::sleep(Duration::from_millis(200)).await;
    }
}

fn spawn_daemon(config: &MonitorConfig) -> Result<tokio::process::Child> {
    let mut command = Command::new(&config.program);
    let _ = command.arg("--no-daemon");
    let _ = command.stdin(Stdio::null());
    let _ = command.stdout(Stdio::null());
    let _ = command.stderr(Stdio::null());
    let _ = command.kill_on_drop(true);

    apply_endpoint_args(&mut command, &config.endpoint);

    command.spawn().with_context(|_| SpawnDaemonProgramSnafu { program: config.program.clone() })
}

fn apply_endpoint_args(command: &mut Command, endpoint: &http::Uri) {
    match endpoint.scheme_str() {
        Some("unix") => {
            let path = endpoint.path();
            if !path.is_empty() {
                let _ = command.arg("--grpc-socket-path").arg(path);
            }
        }
        Some("http" | "https") => {
            if let Some(host) = endpoint.host() {
                let _ = command.arg("--grpc-host").arg(host);
            }
            if let Some(port) = endpoint.port_u16() {
                let _ = command.arg("--grpc-port").arg(port.to_string());
            }
        }
        _ => {}
    }
}

fn is_local_endpoint(uri: &http::Uri) -> bool {
    match uri.scheme_str() {
        Some("unix") => true,
        Some("http" | "https") => {
            matches!(uri.host(), Some("localhost" | "127.0.0.1" | "::1" | "[::1]"))
        }
        _ => false,
    }
}

#[cfg(unix)]
fn send_sigterm(pid: u32) -> std::io::Result<()> {
    let pid = i32::try_from(pid).map_err(|_| {
        std::io::Error::new(std::io::ErrorKind::InvalidInput, "process id does not fit i32")
    })?;
    #[expect(
        unsafe_code,
        reason = "Sending SIGTERM to a spawned child process requires libc::kill"
    )]
    let ret = unsafe { libc::kill(pid, libc::SIGTERM) };
    if ret == -1 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(unix)]
fn terminate_child(child: &tokio::process::Child) {
    let Some(pid) = child.id() else {
        return;
    };
    if let Err(err) = send_sigterm(pid) {
        tracing::warn!("Failed to send SIGTERM to GUI-managed clipcatd (pid: {pid}): {err}");
    }
}

#[cfg(not(unix))]
fn terminate_child(_child: &tokio::process::Child) {
    // Best-effort fallback: no graceful SIGTERM path implemented for non-unix.
}
