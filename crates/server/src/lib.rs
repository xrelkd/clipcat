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

use std::{net::SocketAddr, path::PathBuf, pin::Pin, sync::Arc};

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
    watcher::ClipboardWatcherOptions,
};
use self::{
    coordinator::Coordinator,
    memory_store::MemoryStore,
    metrics::Metrics,
    persistence::Persistence,
    watcher::{ClipboardWatcher, ClipboardWatcherWorker},
};
use crate::snippets::SnippetWatcherEventReceiver;

/// # Errors
///
/// This function will return an error if the server fails to start.
///
/// # Panics
///
/// Panics if an internal one-shot service factory is called more than once.
#[expect(
    clippy::cognitive_complexity,
    clippy::too_many_lines,
    reason = "Main event loop contains many branches; refactoring would reduce readability"
)]
pub async fn serve_with_shutdown(
    Config {
        grpc_listen_address,
        grpc_local_socket,
        grpc_access_token,
        primary_threshold,
        max_incremental_change_chars,
        max_history,
        clear_history_on_start,
        history_file_path,
        history_flush_interval,
        synchronize_selection_with_clipboard,
        watcher: watcher_opts,
        desktop_notification: desktop_notification_config,
        dbus,
        metrics: metrics_config,
        snippets,
    }: Config,
) -> Result<()> {
    let clip_filter =
        Arc::new(watcher_opts.generate_clip_filter().context(error::GenerateClipFilterSnafu)?);

    let (notification, notification_worker) = notification::Notification::new_desktop(
        desktop_notification_config.timeout,
        desktop_notification_config.long_plaintext_length,
    );

    let platform_clipboard = platform_clipboard::new_shared(
        watcher_opts.clipboard_kinds(),
        &clip_filter,
        &[Arc::new(notification.clone())],
    )
    .context(error::CreatePlatformClipboardSnafu)?;

    let (coordinator, snippets_watcher, snippet_event_receiver, clipboard_watcher_worker) = {
        let ((snippets_watcher, snippet_event_receiver), snippets) =
            snippets::load_and_create_watcher(&snippets).await?;

        let snippet_count = snippets.len();
        if snippet_count > 0 {
            tracing::info!("{snippet_count} snippet(s) loaded");
        }

        tracing::info!("History file path: `{path}`", path = history_file_path.display());
        let history_persistence = Persistence::new(&history_file_path)
            .await
            .context(error::CreateHistoryRepositorySnafu)?;

        let history_clips = if clear_history_on_start {
            tracing::info!(
                "Clearing history at `{path}`",
                path = history_persistence.path().display()
            );
            if let Err(err) = history_persistence.clear().await {
                tracing::error!("Failed to clear clipboard history, error: {err}");
            }
            Vec::new()
        } else {
            tracing::info!(
                "Load history from `{path}`",
                path = history_persistence.path().display()
            );
            history_persistence
                .load()
                .await
                .map_err(|err| {
                    tracing::error!(
                        "Could not load history, data might be corrupted, please remove `{path}`, \
                         error: {err}",
                        path = history_file_path.display()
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
            watcher_opts.clone(),
            clip_filter,
            notification.clone(),
        );
        let coordinator = {
            tracing::info!("Initialize MemoryStore with capacity {max_history}");
            let memory_store = MemoryStore::new(
                platform_clipboard,
                memory_store::Config {
                    capacity: max_history,
                    primary_threshold,
                    max_incremental_change_chars,
                },
            );
            let coordinator = Coordinator::new(
                memory_store,
                history_persistence,
                clipboard_watcher,
                notification.clone(),
                history_flush_interval,
            );

            tracing::info!("Import {clip_count} clip(s) into MemoryStore");
            coordinator.import(&history_clips).await;

            tracing::info!("Import {snippet_count} snippet(s) into MemoryStore");
            coordinator.insert_snippets(&snippets).await;

            coordinator
        };

        (coordinator, snippets_watcher, snippet_event_receiver, clipboard_watcher_worker)
    };

    let lifecycle_manager = LifecycleManager::<Error>::builder().staged_shutdown(true).build();
    let handle = lifecycle_manager.handle();
    let shutdown_token = handle.shutdown_token();

    if desktop_notification_config.enable {
        let shutdown_token = shutdown_token.clone();
        let mut worker = Some(notification_worker);
        let _ = lifecycle_manager.handle().spawn_spec(
            ServiceSpec::new("Desktop notification worker")
                .shutdown(ShutdownSpec::phase(ShutdownPhase::SINK)),
            move |_ctx| {
                let worker =
                    worker.take().expect("desktop notification worker factory called once");
                create_desktop_notification_worker_future(worker, shutdown_token.clone())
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
    if dbus.enable {
        let watcher = coordinator.watcher();
        let coordinator = coordinator.clone();
        let shutdown_token = shutdown_token.clone();
        let dbus_identifier = dbus.identifier.clone();
        let _ = lifecycle_manager.handle().spawn_spec(
            ServiceSpec::new("D-Bus").shutdown(ShutdownSpec::phase(ShutdownPhase::INGRESS)),
            move |_ctx| {
                create_dbus_service_future(
                    watcher.clone(),
                    coordinator.clone(),
                    dbus_identifier.clone(),
                    shutdown_token.clone(),
                )
            },
        );
    }

    #[cfg(target_os = "macos")]
    drop(dbus);

    if let Some(grpc_listen_address) = grpc_listen_address {
        let grpc_access_token = grpc_access_token.clone();
        let watcher = coordinator.watcher();
        let coordinator = coordinator.clone();
        let shutdown_token = shutdown_token.clone();
        let _ = lifecycle_manager.handle().spawn_spec(
            ServiceSpec::new("gRPC HTTP server")
                .shutdown(ShutdownSpec::phase(ShutdownPhase::INGRESS)),
            move |_ctx| {
                create_grpc_http_server_future(
                    grpc_listen_address,
                    grpc_access_token.clone(),
                    watcher.clone(),
                    coordinator.clone(),
                    shutdown_token.clone(),
                )
            },
        );
    }

    if let Some(grpc_local_socket) = grpc_local_socket {
        let grpc_access_token = grpc_access_token.clone();
        let watcher = coordinator.watcher();
        let coordinator = coordinator.clone();
        let shutdown_token = shutdown_token.clone();
        let _ = lifecycle_manager.handle().spawn_spec(
            ServiceSpec::new("gRPC local socket server")
                .shutdown(ShutdownSpec::phase(ShutdownPhase::INGRESS)),
            move |_ctx| {
                create_grpc_local_socket_server_future(
                    grpc_local_socket.clone(),
                    grpc_access_token.clone(),
                    watcher.clone(),
                    coordinator.clone(),
                    shutdown_token.clone(),
                )
            },
        );
    }

    if metrics_config.enable {
        let metrics = Metrics::new()?;
        let shutdown_token = shutdown_token.clone();
        let mut metrics = Some(metrics);
        let listen_address = metrics_config.listen_address;
        let _ = lifecycle_manager.handle().spawn_spec(
            ServiceSpec::new("Metrics server").shutdown(ShutdownSpec::phase(ShutdownPhase::SINK)),
            move |_ctx| {
                let metrics = metrics.take().expect("metrics server factory called once");
                create_metrics_server_future(listen_address, metrics, shutdown_token.clone())
            },
        );
    }

    let shutdown_token_for_watcher = shutdown_token.clone();
    let mut watcher_worker = Some(clipboard_watcher_worker);
    let _ = lifecycle_manager.handle().spawn_spec(
        ServiceSpec::new("Clipboard Watcher worker")
            .shutdown(ShutdownSpec::phase(ShutdownPhase::WORKER)),
        move |_ctx| {
            let worker =
                watcher_worker.take().expect("clipboard watcher worker factory called once");
            create_clipboard_watcher_worker_future(worker, shutdown_token_for_watcher.clone())
        },
    );

    let coordinator_for_worker = coordinator.clone();
    let handle_for_worker = handle.clone();
    let mut snippet_event_receiver = Some(snippet_event_receiver);
    let _ = lifecycle_manager.handle().spawn_spec(
        ServiceSpec::new("Clipboard worker").shutdown(ShutdownSpec::phase(ShutdownPhase::WORKER)),
        move |_ctx| {
            let snippet_event_receiver =
                snippet_event_receiver.take().expect("clipboard worker factory called once");
            create_clipboard_worker_future(
                coordinator_for_worker.clone(),
                synchronize_selection_with_clipboard,
                snippet_event_receiver,
                handle_for_worker.clone(),
            )
        },
    );

    notification.on_started();

    if let Err(err) = lifecycle_manager.serve().await {
        tracing::error!("{err}");
        Err(match err {
            lifeline::Error::FatalTask { error, .. } | lifeline::Error::Task { error, .. } => error,
            lifeline::Error::UnixSignal { signal, source } => Error::UnixSignal { signal, source },
            lifeline::Error::JoinTask { name, source } => Error::JoinTask { name, source },
        })
    } else {
        drop(snippets_watcher);
        Ok(())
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
        if let Some(local_socket_parent) = local_socket.parent()
            && let Err(err) = tokio::fs::create_dir_all(&local_socket_parent)
                .await
                .context(error::CreateUnixListenerSnafu { socket_path: local_socket.clone() })
        {
            return ExitStatus::FatalError(err);
        }

        let uds_stream = match UnixListener::bind(&local_socket)
            .context(error::CreateUnixListenerSnafu { socket_path: local_socket.clone() })
        {
            Ok(uds) => UnixListenerStream::new(uds),
            Err(err) => return ExitStatus::FatalError(err),
        };

        let interceptor = grpc::Interceptor::new(grpc_access_token);
        let shutdown_signal = {
            let shutdown_token = shutdown_token.clone();
            async move {
                shutdown_token.cancelled().await;
            }
        };
        let result = tonic::transport::Server::builder()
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
            .serve_with_incoming_shutdown(uds_stream, shutdown_signal)
            .await
            .context(error::StartTonicServerSnafu);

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

        let interceptor = grpc::Interceptor::new(grpc_access_token);
        let shutdown_signal = {
            let shutdown_token = shutdown_token.clone();
            async move {
                shutdown_token.cancelled().await;
            }
        };
        let result = tonic::transport::Server::builder()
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
            .serve_with_shutdown(listen_address, shutdown_signal)
            .await
            .context(error::StartTonicServerSnafu);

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
    synchronize_selection_with_clipboard: bool,
    snippet_event_receiver: SnippetWatcherEventReceiver,
    handle: Handle<Error>,
) -> Pin<Box<dyn Future<Output = ExitStatus<Error>> + Send>> {
    async move {
        match coordinator
            .run(synchronize_selection_with_clipboard, snippet_event_receiver, handle)
            .await
        {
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
