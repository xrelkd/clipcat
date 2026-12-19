pub mod backend;
pub mod config;
mod coordinator;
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
mod error;
mod grpc;
mod history;
mod manager;
mod metrics;
mod notification;
mod snippets;
mod watcher;

use std::{future::Future, net::SocketAddr, path::PathBuf, pin::Pin, sync::Arc};

use clipcat_proto::{HistoryServer, ManagerServer, SystemServer, WatcherServer};
use futures::FutureExt;
use notification::Notification;
use sigfinn::{ExitStatus, Handle, LifecycleManager, Shutdown};
use snafu::ResultExt;
use tokio::net::UnixListener;
use tokio_stream::wrappers::UnixListenerStream;

pub use self::{
    config::Config,
    error::{Error, Result},
    watcher::ClipboardWatcherOptions,
};
use self::{
    coordinator::Coordinator,
    history::HistoryManager,
    manager::ClipboardManager,
    metrics::Metrics,
    watcher::{ClipboardWatcher, ClipboardWatcherToggle, ClipboardWatcherWorker},
};
use crate::snippets::SnippetWatcherEventReceiver;

/// # Errors
///
/// This function will return an error if the server fails to start.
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
        max_history,
        clear_history_on_start,
        history_file_path,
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

    let (desktop_notification, desktop_notification_worker) =
        notification::DesktopNotification::new(
            desktop_notification_config.icon,
            desktop_notification_config.timeout,
            desktop_notification_config.long_plaintext_length,
        );

    let clipboard_backend = backend::new_shared(
        watcher_opts.clipboard_kinds(),
        &clip_filter,
        &[Arc::new(desktop_notification.clone())],
    )
    .context(error::CreateClipboardBackendSnafu)?;

    let (clipboard_coordinator, snippets_watcher, snippet_event_receiver) = {
        let ((snippets_watcher, snippet_event_receiver), snippets) =
            snippets::load_and_create_watcher(&snippets).await?;
        tracing::info!("History file path: `{path}`", path = history_file_path.display());
        let history_manager = HistoryManager::new(&history_file_path)
            .await
            .context(error::CreateHistoryManagerSnafu)?;

        let history_clips = if clear_history_on_start {
            tracing::info!(
                "Clearing history at `{path}`",
                path = history_manager.path().await.display()
            );
            if let Err(err) = history_manager.clear().await {
                tracing::error!("Failed to clear clipboard history, error: {err}");
            }
            Vec::new()
        } else {
            tracing::info!(
                "Load history from `{path}`",
                path = history_manager.path().await.display()
            );
            history_manager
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
        let snippet_count = snippets.len();
        if snippet_count > 0 {
            tracing::info!("{snippet_count} snippet(s) loaded");
        }

        tracing::info!("Initialize ClipboardManager with capacity {max_history}");
        let clipboard_manager = ClipboardManager::with_capacity(
            clipboard_backend.clone(),
            max_history,
            primary_threshold,
            desktop_notification.clone(),
        );
        let clipboard_coordinator = Coordinator::new(clipboard_manager, history_manager);

        tracing::info!("Import {clip_count} clip(s) into ClipboardManager");
        clipboard_coordinator.import(&history_clips).await;

        tracing::info!("Import {snippet_count} snippet(s) into ClipboardManager");
        clipboard_coordinator.insert_snippets(&snippets).await;

        (clipboard_coordinator, snippets_watcher, snippet_event_receiver)
    };

    let (clipboard_watcher, clipboard_watcher_worker) = ClipboardWatcher::new(
        clipboard_backend,
        watcher_opts.clone(),
        clip_filter,
        desktop_notification.clone(),
    );

    let lifecycle_manager = LifecycleManager::<Error>::new();

    if desktop_notification_config.enable {
        let _handle = lifecycle_manager.spawn(
            "Desktop notification worker",
            create_desktop_notification_worker_future(desktop_notification_worker),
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
        let _handle = lifecycle_manager.spawn(
            "D-Bus",
            create_dbus_service_future(
                clipboard_watcher.get_toggle(),
                clipboard_coordinator.clone(),
                dbus.identifier,
            ),
        );
    }

    #[cfg(target_os = "macos")]
    drop(dbus);

    if let Some(grpc_listen_address) = grpc_listen_address {
        let _handle = lifecycle_manager.spawn(
            "gRPC HTTP server",
            create_grpc_http_server_future(
                grpc_listen_address,
                grpc_access_token.clone(),
                clipboard_watcher.get_toggle(),
                clipboard_coordinator.clone(),
            ),
        );
    }

    if let Some(grpc_local_socket) = grpc_local_socket {
        let _handle = lifecycle_manager.spawn(
            "gRPC local socket server",
            create_grpc_local_socket_server_future(
                grpc_local_socket,
                grpc_access_token,
                clipboard_watcher.get_toggle(),
                clipboard_coordinator.clone(),
            ),
        );
    }

    if metrics_config.enable {
        let metrics = Metrics::new()?;

        let _handle = lifecycle_manager.spawn(
            "Metrics server",
            create_metrics_server_future(metrics_config.listen_address, metrics),
        );
    }

    let handle = lifecycle_manager.spawn(
        "Clipboard Watcher worker",
        create_clipboard_watcher_worker_future(clipboard_watcher_worker),
    );

    let _handle = lifecycle_manager.spawn(
        "Clipboard worker",
        create_clipboard_worker_future(
            clipboard_watcher,
            clipboard_coordinator,
            synchronize_selection_with_clipboard,
            snippet_event_receiver,
            handle,
        ),
    );

    desktop_notification.on_started();

    if let Ok(Err(err)) = lifecycle_manager.serve().await {
        tracing::error!("{err}");
        Err(err)
    } else {
        drop(snippets_watcher);
        Ok(())
    }
}

fn create_grpc_local_socket_server_future(
    local_socket: PathBuf,
    grpc_access_token: Option<String>,
    clipboard_watcher_toggle: ClipboardWatcherToggle<notification::DesktopNotification>,
    coordinator: Coordinator<notification::DesktopNotification>,
) -> impl FnOnce(Shutdown) -> Pin<Box<dyn Future<Output = ExitStatus<Error>> + Send>> {
    move |signal| {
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
            let result = tonic::transport::Server::builder()
                .add_service(SystemServer::with_interceptor(
                    grpc::SystemService::new(),
                    interceptor.clone(),
                ))
                .add_service(WatcherServer::with_interceptor(
                    grpc::WatcherService::new(clipboard_watcher_toggle),
                    interceptor.clone(),
                ))
                .add_service(ManagerServer::with_interceptor(
                    grpc::ManagerService::new(coordinator.clone()),
                    interceptor.clone(),
                ))
                .add_service(HistoryServer::with_interceptor(
                    grpc::HistoryService::new(coordinator),
                    interceptor,
                ))
                .serve_with_incoming_shutdown(uds_stream, signal)
                .await
                .context(error::StartTonicServerSnafu);

            match result {
                Ok(()) => {
                    tracing::info!(
                        "Remove Unix domain socket `{path}`",
                        path = local_socket.display()
                    );
                    drop(tokio::fs::remove_file(local_socket).await);
                    tracing::info!("gRPC local socket server is shut down gracefully");
                    ExitStatus::Success
                }
                Err(err) => ExitStatus::FatalError(err),
            }
        }
        .boxed()
    }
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
    clipboard_watcher_toggle: ClipboardWatcherToggle<notification::DesktopNotification>,
    coordinator: Coordinator<notification::DesktopNotification>,
    identifier: Option<String>,
) -> impl FnOnce(Shutdown) -> Pin<Box<dyn Future<Output = ExitStatus<Error>> + Send>> {
    move |signal| {
        async move {
            match serve_dbus(clipboard_watcher_toggle, coordinator, identifier, signal).await {
                Ok(()) => {
                    tracing::info!("D-Bus service is shut down gracefully");
                    ExitStatus::Success
                }
                Err(err) => ExitStatus::FatalError(err),
            }
        }
        .boxed()
    }
}

fn create_desktop_notification_worker_future(
    worker: notification::DesktopNotificationWorker,
) -> impl FnOnce(Shutdown) -> Pin<Box<dyn Future<Output = ExitStatus<Error>> + Send>> {
    move |signal| {
        async move {
            tracing::info!("Desktop notification worker is started");
            let _result = worker.serve(signal).await;
            tracing::info!("Desktop notification worker is shut down gracefully");
            ExitStatus::Success
        }
        .boxed()
    }
}

fn create_clipboard_watcher_worker_future(
    worker: ClipboardWatcherWorker,
) -> impl FnOnce(Shutdown) -> Pin<Box<dyn Future<Output = ExitStatus<Error>> + Send>> {
    move |signal| {
        async move {
            tracing::info!("Clipboard Watcher worker is started");
            let result =
                worker.serve(signal).await.context(error::ServeClipboardWatcherWorkerSnafu);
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
}

fn create_grpc_http_server_future(
    listen_address: SocketAddr,
    grpc_access_token: Option<String>,
    clipboard_watcher_toggle: ClipboardWatcherToggle<notification::DesktopNotification>,
    coordinator: Coordinator<notification::DesktopNotification>,
) -> impl FnOnce(Shutdown) -> Pin<Box<dyn Future<Output = ExitStatus<Error>> + Send>> {
    move |signal| {
        async move {
            tracing::info!("Listen Clipcat gRPC endpoint on {listen_address}");

            let interceptor = grpc::Interceptor::new(grpc_access_token);
            let result = tonic::transport::Server::builder()
                .add_service(SystemServer::with_interceptor(
                    grpc::SystemService::new(),
                    interceptor.clone(),
                ))
                .add_service(WatcherServer::with_interceptor(
                    grpc::WatcherService::new(clipboard_watcher_toggle),
                    interceptor.clone(),
                ))
                .add_service(ManagerServer::with_interceptor(
                    grpc::ManagerService::new(coordinator),
                    interceptor,
                ))
                .serve_with_shutdown(listen_address, signal)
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
}

fn create_clipboard_worker_future(
    clipboard_watcher: ClipboardWatcher<notification::DesktopNotification>,
    coordinator: Coordinator<notification::DesktopNotification>,
    synchronize_selection_with_clipboard: bool,
    snippet_event_receiver: SnippetWatcherEventReceiver,
    handle: Handle<Error>,
) -> impl FnOnce(Shutdown) -> Pin<Box<dyn Future<Output = ExitStatus<Error>> + Send>> {
    move |shutdown_signal| {
        async move {
            match serve_worker(
                clipboard_watcher,
                coordinator,
                synchronize_selection_with_clipboard,
                snippet_event_receiver,
                handle,
                shutdown_signal,
            )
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
}

fn create_metrics_server_future<Metrics>(
    listen_address: SocketAddr,
    metrics: Metrics,
) -> impl FnOnce(Shutdown) -> Pin<Box<dyn Future<Output = ExitStatus<Error>> + Send>>
where
    Metrics: clipcat_metrics::Metrics + 'static,
{
    move |signal| {
        async move {
            tracing::info!("Listen metrics endpoint on {listen_address}");
            let result =
                clipcat_metrics::start_metrics_server(listen_address, metrics, signal).await;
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
}

async fn serve_worker(
    clipboard_watcher: ClipboardWatcher<notification::DesktopNotification>,
    clipboard_coordinator: Coordinator<notification::DesktopNotification>,
    synchronize_selection_with_clipboard: bool,
    snippet_event_receiver: SnippetWatcherEventReceiver,
    handle: Handle<Error>,
    shutdown_signal: Shutdown,
) -> Result<()> {
    clipboard_coordinator
        .run(
            clipboard_watcher,
            synchronize_selection_with_clipboard,
            snippet_event_receiver,
            handle,
            shutdown_signal,
        )
        .await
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
    clipboard_watcher_toggle: ClipboardWatcherToggle<notification::DesktopNotification>,
    coordinator: Coordinator<notification::DesktopNotification>,
    identifier: Option<String>,
    signal: Shutdown,
) -> Result<()> {
    let dbus_service_name = identifier.map_or_else(
        || clipcat_base::DBUS_SERVICE_NAME.to_string(),
        |identifier| format!("{}.{identifier}", clipcat_base::DBUS_SERVICE_NAME),
    );

    tracing::info!("Provide Clipcat D-Bus service at {dbus_service_name}");

    let system = dbus::SystemService::new();
    let watcher = dbus::WatcherService::new(clipboard_watcher_toggle);
    let manager = dbus::ManagerService::new(coordinator.clone());
    let history = dbus::HistoryService::new(coordinator);
    let _conn = zbus::connection::Builder::session()
        .name(dbus_service_name)
        .serve_at(clipcat_base::DBUS_SYSTEM_OBJECT_PATH, system)
        .serve_at(clipcat_base::DBUS_WATCHER_OBJECT_PATH, watcher)
        .serve_at(clipcat_base::DBUS_MANAGER_OBJECT_PATH, manager)
        .serve_at(clipcat_base::DBUS_HISTORY_OBJECT_PATH, history)
        .build()
        .await?;

    tracing::info!("D-Bus service is created");
    signal.await;

    Ok(())
}
