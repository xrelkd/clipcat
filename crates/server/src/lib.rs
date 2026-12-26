pub mod config;
mod coordinator;
mod error;
mod grpc;
mod memory_store;
mod metrics;
mod notification;
mod persistence;
pub mod platform_clipboard;
mod snippets;
mod watcher;

#[cfg(all(
    unix,
    not(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "android",
        target_os = "emscripten"
    ))
))]
mod dbus;

use std::{
    net::SocketAddr,
    path::{Path, PathBuf},
    pin::Pin,
    sync::Arc,
};

use clipcat_proto::{ClipsServer, SystemServer, WatcherServer};
use futures::FutureExt;
use lifeline::{ExitStatus, Handle, LifecycleManager, ServiceSpec, ShutdownPhase, ShutdownSpec};
use snafu::ResultExt;
use tokio::net::UnixListener;
use tokio_stream::wrappers::UnixListenerStream;
use tokio_util::sync::CancellationToken;

pub use self::{
    config::Config,
    error::{Error, Result},
    watcher::{ClipboardWatcherOptions, TransformRule},
};
use self::{
    coordinator::Coordinator,
    memory_store::MemoryStore,
    metrics::Metrics,
    persistence::Persistence,
    watcher::{ClipboardWatcher, ClipboardWatcherWorker},
};

struct RuntimeComponents {
    coordinator: Coordinator,
    clipboard_watcher_worker: ClipboardWatcherWorker,
    notification: notification::Notification,
    notification_worker: notification::NotificationWorker,
}

async fn init_runtime_components(config: &Config) -> Result<RuntimeComponents> {
    let clip_filter =
        Arc::new(config.watcher.generate_clip_filter().context(error::GenerateClipFilterSnafu)?);
    let text_transformer = Arc::new(
        config.watcher.generate_text_transformer().context(error::GenerateTextTransformerSnafu)?,
    );

    let (notification, notification_worker) = notification::Notification::new_desktop(
        config.desktop_notification.timeout,
        config.desktop_notification.long_plaintext_length,
    );

    let platform_clipboard = platform_clipboard::new_shared(
        config.watcher.clipboard_kinds(),
        &clip_filter,
        &[Arc::new(notification.clone())],
    )
    .context(error::CreatePlatformClipboardSnafu)?;

    let snippet_manager =
        snippets::SnippetManager::start(&config.snippets, config.snippet_directory.clone()).await?;
    let initial_clips = snippet_manager.initial_clips();

    let snippet_count = initial_clips.len();
    if snippet_count > 0 {
        tracing::info!("{snippet_count} snippet(s) loaded");
    }

    let history_file_path = resolve_history_persistence_path(&config.history_file_path).await;
    tracing::info!("History file path: `{path}`", path = history_file_path.display());
    let history_persistence =
        Persistence::new(&history_file_path).await.context(error::CreateHistoryRepositorySnafu)?;

    let history_clips = if config.clear_history_on_start {
        tracing::info!("Clearing history at `{path}`", path = history_persistence.path().display());
        if let Err(err) = history_persistence.clear().await {
            tracing::error!("Failed to clear clipboard history, error: {err}");
        }
        Vec::new()
    } else {
        tracing::info!("Load history from `{path}`", path = history_persistence.path().display());
        history_persistence
            .load(config.max_history)
            .await
            .map_err(|err| {
                tracing::error!(
                    "Could not load history, data might be corrupted, please remove `{path}`, \
                     error: {err}",
                    path = history_persistence.path().display()
                );
            })
            .unwrap_or_default()
    };

    let clip_count = history_clips.len();
    if clip_count > 0 {
        tracing::info!("{clip_count} clip(s) loaded");
    }

    let (clipboard_watcher, clipboard_watcher_worker) = ClipboardWatcher::new(
        platform_clipboard.clone(),
        config.watcher.clone(),
        clip_filter,
        text_transformer,
        notification.clone(),
    );

    tracing::info!(
        "Initialize MemoryStore with capacity {max_history}",
        max_history = config.max_history
    );
    let memory_store = MemoryStore::new(
        platform_clipboard,
        memory_store::Config {
            capacity: config.max_history,
            primary_threshold: config.primary_threshold,
            max_incremental_change_chars: config.max_incremental_change_chars,
        },
    )
    .with_image_store(history_persistence.image_store());
    let coordinator = Coordinator::new(
        memory_store,
        history_persistence,
        clipboard_watcher,
        notification.clone(),
        snippet_manager,
        coordinator::Config {
            history_flush_interval: config.history_flush_interval,
            selection_sync_targets: config.selection_sync_targets.clone(),
        },
    );

    tracing::info!("Import {snippet_count} snippet(s) into MemoryStore");
    coordinator.insert_snippets(&initial_clips).await;

    tracing::info!("Import {clip_count} clip(s) into MemoryStore");
    coordinator.import(&history_clips).await;

    Ok(RuntimeComponents {
        coordinator,
        clipboard_watcher_worker,
        notification,
        notification_worker,
    })
}

async fn resolve_history_persistence_path(configured: &Path) -> PathBuf {
    let new_default = clipcat_base::paths::daemon_history_file_path();
    let legacy = clipcat_base::paths::legacy_daemon_history_file_path();
    resolve_history_persistence_path_with(configured, &new_default, &legacy).await
}

async fn resolve_history_persistence_path_with(
    configured: &Path,
    new_default: &Path,
    legacy_default: &Path,
) -> PathBuf {
    if configured != new_default {
        return configured.to_path_buf();
    }

    let new_exists = tokio::fs::try_exists(configured).await.unwrap_or(false);
    if new_exists {
        return configured.to_path_buf();
    }
    let legacy_exists = tokio::fs::try_exists(legacy_default).await.unwrap_or(false);
    if !legacy_exists {
        return configured.to_path_buf();
    }

    if let Some(parent) = configured.parent() {
        drop(tokio::fs::create_dir_all(parent).await);
    }
    if tokio::fs::rename(legacy_default, configured).await.is_ok() {
        tracing::info!(
            "Migrated legacy history file from `{}` to `{}`",
            legacy_default.display(),
            configured.display()
        );
        return configured.to_path_buf();
    }
    match tokio::fs::copy(legacy_default, configured).await {
        Ok(_) => {
            drop(tokio::fs::remove_file(legacy_default).await);
            tracing::info!(
                "Migrated legacy history file from `{}` to `{}`",
                legacy_default.display(),
                configured.display()
            );
            configured.to_path_buf()
        }
        Err(err) => {
            tracing::warn!(
                "Failed to migrate legacy history file from `{}` to `{}`: {err}; using legacy path",
                legacy_default.display(),
                configured.display()
            );
            legacy_default.to_path_buf()
        }
    }
}
/// # Errors
///
/// This function will return an error if the server fails to start.
///
/// # Panics
///
/// Panics if an internal one-shot service factory is called more than once.
#[expect(
    clippy::too_many_lines,
    reason = "Service registration wiring is explicit; splitting further would fragment the \
              startup flow"
)]
pub async fn serve_with_shutdown(config: Config) -> Result<()> {
    let RuntimeComponents {
        coordinator,
        clipboard_watcher_worker,
        notification,
        notification_worker,
    } = init_runtime_components(&config).await?;

    let lifecycle_manager = LifecycleManager::<Error>::builder().staged_shutdown().build();
    let handle = lifecycle_manager.handle();

    if config.desktop_notification.enable {
        let mut worker = Some(notification_worker);
        let _ = lifecycle_manager.handle().spawn_spec(
            ServiceSpec::new("Desktop notification worker")
                .shutdown(ShutdownSpec::phase(ShutdownPhase::SINK)),
            move |ctx| {
                let worker =
                    worker.take().expect("desktop notification worker factory called once");
                create_desktop_notification_worker_future(worker, ctx.service_shutdown_token())
            },
        );
    }

    #[cfg(all(
        unix,
        not(any(
            target_os = "macos",
            target_os = "ios",
            target_os = "android",
            target_os = "emscripten"
        ))
    ))]
    if config.dbus.enable {
        let watcher = coordinator.watcher();
        let coordinator_for_dbus = coordinator.clone();
        let dbus_identifier = config.dbus.identifier.clone();
        let _ = lifecycle_manager.handle().spawn_spec(
            ServiceSpec::new("D-Bus").shutdown(ShutdownSpec::phase(ShutdownPhase::INGRESS)),
            move |ctx| {
                create_dbus_service_future(
                    watcher.clone(),
                    coordinator_for_dbus.clone(),
                    dbus_identifier.clone(),
                    ctx.service_shutdown_token(),
                )
            },
        );
    }

    #[cfg(target_os = "macos")]
    drop(config.dbus);

    if let Some(grpc_listen_address) = config.grpc_listen_address {
        let grpc_access_token = config.grpc_access_token.clone();
        let watcher = coordinator.watcher();
        let coordinator_for_grpc = coordinator.clone();
        let _ = lifecycle_manager.handle().spawn_spec(
            ServiceSpec::new("gRPC HTTP server")
                .shutdown(ShutdownSpec::phase(ShutdownPhase::INGRESS)),
            move |ctx| {
                create_grpc_http_server_future(
                    grpc_listen_address,
                    grpc_access_token.clone(),
                    watcher.clone(),
                    coordinator_for_grpc.clone(),
                    ctx.service_shutdown_token(),
                )
            },
        );
    }

    if let Some(grpc_local_socket) = config.grpc_local_socket.clone() {
        let grpc_access_token = config.grpc_access_token.clone();
        let watcher = coordinator.watcher();
        let coordinator_for_grpc = coordinator.clone();
        let _ = lifecycle_manager.handle().spawn_spec(
            ServiceSpec::new("gRPC local socket server")
                .shutdown(ShutdownSpec::phase(ShutdownPhase::INGRESS)),
            move |ctx| {
                create_grpc_local_socket_server_future(
                    grpc_local_socket.clone(),
                    grpc_access_token.clone(),
                    watcher.clone(),
                    coordinator_for_grpc.clone(),
                    ctx.service_shutdown_token(),
                )
            },
        );
    }

    if config.metrics.enable {
        let metrics = Metrics::new()?;
        let mut metrics = Some(metrics);
        let listen_address = config.metrics.listen_address;
        let _ = lifecycle_manager.handle().spawn_spec(
            ServiceSpec::new("Metrics server").shutdown(ShutdownSpec::phase(ShutdownPhase::SINK)),
            move |ctx| {
                let metrics = metrics.take().expect("metrics server factory called once");
                create_metrics_server_future(listen_address, metrics, ctx.service_shutdown_token())
            },
        );
    }

    {
        let mut watcher_worker = Some(clipboard_watcher_worker);
        let _ = lifecycle_manager.handle().spawn_spec(
            ServiceSpec::new("Clipboard Watcher worker")
                .shutdown(ShutdownSpec::phase(ShutdownPhase::WORKER)),
            move |ctx| {
                let worker =
                    watcher_worker.take().expect("clipboard watcher worker factory called once");
                create_clipboard_watcher_worker_future(worker, ctx.service_shutdown_token())
            },
        );
    }

    {
        let coordinator_for_worker = coordinator.clone();
        let handle_for_worker = handle.clone();
        let _ = lifecycle_manager.handle().spawn_spec(
            ServiceSpec::new("Clipboard worker")
                .shutdown(ShutdownSpec::phase(ShutdownPhase::WORKER)),
            move |ctx| {
                create_clipboard_worker_future(
                    coordinator_for_worker.clone(),
                    handle_for_worker.clone(),
                    ctx.service_shutdown_token(),
                )
            },
        );
    }

    notification.on_started();

    if let Err(err) = lifecycle_manager.serve().await {
        tracing::error!("{err}");
        Err(match err {
            lifeline::Error::FatalTask { error, .. } | lifeline::Error::Task { error, .. } => error,
            lifeline::Error::UnixSignal { signal, source } => Error::UnixSignal { signal, source },
            lifeline::Error::JoinTask { name, source } => Error::JoinTask { name, source },
        })
    } else {
        Ok(())
    }
}

fn build_grpc_router(
    grpc_access_token: Option<String>,
    clipboard_watcher: ClipboardWatcher,
    coordinator: Coordinator,
    shutdown_token: CancellationToken,
) -> tonic::transport::server::Router {
    let interceptor = grpc::Interceptor::new(grpc_access_token);
    tonic::transport::Server::builder()
        .add_service(SystemServer::with_interceptor(
            grpc::SystemService::new(),
            interceptor.clone(),
        ))
        .add_service(WatcherServer::with_interceptor(
            grpc::WatcherService::new(clipboard_watcher),
            interceptor.clone(),
        ))
        .add_service(ClipsServer::with_interceptor(
            grpc::ClipsService::new(coordinator, shutdown_token),
            interceptor,
        ))
}

async fn bind_unix_listener(path: &Path) -> Result<UnixListener> {
    let bind_err = match UnixListener::bind(path) {
        Ok(listener) => return Ok(listener),
        Err(err) => err,
    };
    let context = || error::CreateUnixListenerSnafu { socket_path: path.to_path_buf() };

    if bind_err.kind() != std::io::ErrorKind::AddrInUse {
        return Err(bind_err).context(context());
    }

    // After an unclean shutdown the socket file may remain without a live
    // listener.
    match tokio::net::UnixStream::connect(path).await {
        Err(connect_err)
            if matches!(
                connect_err.kind(),
                std::io::ErrorKind::ConnectionRefused | std::io::ErrorKind::NotFound
            ) =>
        {
            tracing::warn!("Remove stale Unix domain socket `{}`", path.display());
            tokio::fs::remove_file(path).await.context(context())?;
            UnixListener::bind(path).context(context())
        }
        _ => Err(bind_err).context(context()),
    }
}

async fn cleanup_stale_legacy_grpc_socket(configured: &Path) {
    let new_default = clipcat_base::paths::daemon_grpc_socket_path();
    if configured != new_default {
        return;
    }
    let legacy = clipcat_base::paths::legacy_daemon_grpc_socket_path();
    if legacy == new_default {
        return;
    }
    match tokio::net::UnixStream::connect(&legacy).await {
        Ok(_stream) => {
            tracing::warn!(
                "Legacy gRPC socket `{}` is still accepting connections; leaving it in place",
                legacy.display()
            );
        }
        Err(_err) => {
            drop(tokio::fs::remove_file(&legacy).await);
        }
    }
}

fn create_grpc_local_socket_server_future(
    local_socket: PathBuf,
    grpc_access_token: Option<String>,
    clipboard_watcher: ClipboardWatcher,
    coordinator: Coordinator,
    shutdown_token: CancellationToken,
) -> Pin<Box<dyn Future<Output = ExitStatus<Error>> + Send>> {
    async move {
        tracing::info!("Listen Clipcat gRPC endpoint on {}", local_socket.display());
        cleanup_stale_legacy_grpc_socket(&local_socket).await;
        if let Some(local_socket_parent) = local_socket.parent()
            && let Err(err) = tokio::fs::create_dir_all(&local_socket_parent)
                .await
                .context(error::CreateUnixListenerSnafu { socket_path: local_socket.clone() })
        {
            return ExitStatus::FatalError(err);
        }

        let uds_stream = match bind_unix_listener(&local_socket).await {
            Ok(uds) => UnixListenerStream::new(uds),
            Err(err) => return ExitStatus::FatalError(err),
        };

        let shutdown_signal = {
            let shutdown_token = shutdown_token.clone();
            async move {
                shutdown_token.cancelled().await;
            }
        };
        let result =
            build_grpc_router(grpc_access_token, clipboard_watcher, coordinator, shutdown_token)
                .serve_with_incoming_shutdown(uds_stream, shutdown_signal)
                .await
                .context(error::StartTonicLocalServerSnafu { socket_path: local_socket.clone() });

        match result {
            Ok(()) => {
                tracing::info!("Remove Unix domain socket `{path}`", path = local_socket.display());
                drop(tokio::fs::remove_file(local_socket).await);
                tracing::info!("gRPC local socket server is shut down gracefully");
                ExitStatus::Success
            }
            Err(err) => ExitStatus::FatalError(err),
        }
    }
    .boxed()
}

#[cfg(all(
    unix,
    not(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "android",
        target_os = "emscripten"
    ))
))]
fn create_dbus_service_future(
    clipboard_watcher: ClipboardWatcher,
    coordinator: Coordinator,
    identifier: Option<String>,
    shutdown_token: CancellationToken,
) -> Pin<Box<dyn Future<Output = ExitStatus<Error>> + Send>> {
    async move {
        match serve_dbus(clipboard_watcher, coordinator, identifier, shutdown_token).await {
            Ok(()) => {
                tracing::info!("D-Bus service is shut down gracefully");
                ExitStatus::Success
            }
            Err(err) => ExitStatus::FatalError(err),
        }
    }
    .boxed()
}

fn create_desktop_notification_worker_future(
    worker: notification::NotificationWorker,
    shutdown_token: CancellationToken,
) -> Pin<Box<dyn Future<Output = ExitStatus<Error>> + Send>> {
    async move {
        tracing::info!("Desktop notification worker is started");
        worker.serve(shutdown_token.clone()).await;
        tracing::info!("Desktop notification worker is shut down gracefully");
        ExitStatus::Success
    }
    .boxed()
}

fn create_clipboard_watcher_worker_future(
    worker: ClipboardWatcherWorker,
    shutdown_token: CancellationToken,
) -> Pin<Box<dyn Future<Output = ExitStatus<Error>> + Send>> {
    async move {
        tracing::info!("Clipboard Watcher worker is started");
        let result =
            worker.serve(shutdown_token).await.context(error::ServeClipboardWatcherWorkerSnafu);
        match result {
            Ok(()) => {
                tracing::info!("Clipboard Watcher worker is shut down gracefully");
                ExitStatus::Success
            }
            Err(err) => ExitStatus::FatalError(err),
        }
    }
    .boxed()
}

fn create_grpc_http_server_future(
    listen_address: SocketAddr,
    grpc_access_token: Option<String>,
    clipboard_watcher: ClipboardWatcher,
    coordinator: Coordinator,
    shutdown_token: CancellationToken,
) -> Pin<Box<dyn Future<Output = ExitStatus<Error>> + Send>> {
    async move {
        tracing::info!("Listen Clipcat gRPC endpoint on {listen_address}");

        let shutdown_signal = {
            let shutdown_token = shutdown_token.clone();
            async move {
                shutdown_token.cancelled().await;
            }
        };
        let result =
            build_grpc_router(grpc_access_token, clipboard_watcher, coordinator, shutdown_token)
                .serve_with_shutdown(listen_address, shutdown_signal)
                .await
                .context(error::StartTonicServerSnafu { listen_address });

        match result {
            Ok(()) => {
                tracing::info!("gRPC HTTP server is shut down gracefully");
                ExitStatus::Success
            }
            Err(err) => ExitStatus::FatalError(err),
        }
    }
    .boxed()
}

fn create_clipboard_worker_future(
    coordinator: Coordinator,
    handle: Handle<Error, true>,
    shutdown_token: CancellationToken,
) -> Pin<Box<dyn Future<Output = ExitStatus<Error>> + Send>> {
    async move {
        match coordinator.run(handle, shutdown_token).await {
            Ok(()) => {
                tracing::info!("Clipboard worker is shut down gracefully");
                ExitStatus::Success
            }
            Err(err) => ExitStatus::FatalError(err),
        }
    }
    .boxed()
}

fn create_metrics_server_future<Metrics>(
    listen_address: SocketAddr,
    metrics: Metrics,
    shutdown_token: CancellationToken,
) -> Pin<Box<dyn Future<Output = ExitStatus<Error>> + Send>>
where
    Metrics: clipcat_metrics::Metrics + 'static,
{
    async move {
        tracing::info!("Listen metrics endpoint on {listen_address}");
        let result = clipcat_metrics::start_metrics_server(listen_address, metrics, async move {
            shutdown_token.cancelled().await;
        })
        .await;
        match result {
            Ok(()) => {
                tracing::info!("Metrics server is shut down gracefully");
                ExitStatus::Success
            }
            Err(err) => ExitStatus::FatalError(Error::from(err)),
        }
    }
    .boxed()
}

#[cfg(all(
    unix,
    not(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "android",
        target_os = "emscripten"
    ))
))]
async fn serve_dbus(
    clipboard_watcher: ClipboardWatcher,
    coordinator: Coordinator,
    identifier: Option<String>,
    shutdown_token: CancellationToken,
) -> Result<()> {
    let dbus_service_name = identifier.map_or_else(
        || clipcat_base::DBUS_SERVICE_NAME.to_string(),
        |identifier| format!("{}.{identifier}", clipcat_base::DBUS_SERVICE_NAME),
    );

    tracing::info!("Provide Clipcat D-Bus service at {dbus_service_name}");

    let system = dbus::SystemService::new();
    let watcher = dbus::WatcherService::new(clipboard_watcher);
    let clips = dbus::ClipsService::new(coordinator);
    let _conn = zbus::connection::Builder::session()
        .name(dbus_service_name)
        .serve_at(clipcat_base::DBUS_SYSTEM_OBJECT_PATH, system)
        .serve_at(clipcat_base::DBUS_WATCHER_OBJECT_PATH, watcher)
        .serve_at(clipcat_base::DBUS_CLIPS_OBJECT_PATH, clips)
        .build()
        .await?;

    tracing::info!("D-Bus service is created");
    shutdown_token.cancelled().await;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{bind_unix_listener, resolve_history_persistence_path_with};

    #[tokio::test]
    async fn bind_unix_listener_removes_stale_socket() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("grpc.sock");
        drop(tokio::net::UnixListener::bind(&path).expect("bind initial socket"));

        let _listener = bind_unix_listener(&path).await.expect("rebind stale socket");
        assert!(path.exists());
    }

    #[tokio::test]
    async fn bind_unix_listener_keeps_live_socket() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("grpc.sock");
        let _listener = tokio::net::UnixListener::bind(&path).expect("bind initial socket");

        assert!(bind_unix_listener(&path).await.is_err());
        assert!(path.exists());
    }

    #[tokio::test]
    async fn history_migration_uses_legacy_when_new_missing() {
        let dir = tempfile::tempdir().expect("tempdir");
        let new_default = dir.path().join("state/clipcatd/history");
        let legacy = dir.path().join("cache/clipcatd-history");
        tokio::fs::create_dir_all(legacy.parent().expect("legacy parent"))
            .await
            .expect("create legacy dir");
        tokio::fs::write(&legacy, b"old").await.expect("write legacy history");

        let resolved =
            resolve_history_persistence_path_with(&new_default, &new_default, &legacy).await;
        assert_eq!(resolved, new_default);
        assert!(new_default.exists());
        assert!(!legacy.exists());
        assert_eq!(tokio::fs::read(&new_default).await.expect("read new"), b"old");
    }

    #[tokio::test]
    async fn history_migration_respects_custom_path() {
        let dir = tempfile::tempdir().expect("tempdir");
        let configured = dir.path().join("custom-history");
        let new_default = dir.path().join("state/clipcatd/history");
        let legacy = dir.path().join("cache/clipcatd-history");
        tokio::fs::create_dir_all(legacy.parent().expect("legacy parent"))
            .await
            .expect("create legacy dir");
        tokio::fs::write(&legacy, b"old").await.expect("write legacy history");

        let resolved =
            resolve_history_persistence_path_with(&configured, &new_default, &legacy).await;
        assert_eq!(resolved, configured);
        assert!(!new_default.exists());
        assert!(legacy.exists());
    }

    #[tokio::test]
    async fn history_migration_prefers_new_default_when_present() {
        let dir = tempfile::tempdir().expect("tempdir");
        let new_default = dir.path().join("state/clipcatd/history");
        let legacy = dir.path().join("cache/clipcatd-history");
        tokio::fs::create_dir_all(new_default.parent().expect("new parent"))
            .await
            .expect("create new dir");
        tokio::fs::create_dir_all(legacy.parent().expect("legacy parent"))
            .await
            .expect("create legacy dir");
        tokio::fs::write(&new_default, b"new").await.expect("write new history");
        tokio::fs::write(&legacy, b"old").await.expect("write legacy history");

        let resolved =
            resolve_history_persistence_path_with(&new_default, &new_default, &legacy).await;
        assert_eq!(resolved, new_default);
        assert_eq!(tokio::fs::read(&new_default).await.expect("read new"), b"new");
        assert_eq!(tokio::fs::read(&legacy).await.expect("read legacy"), b"old");
    }
}
