mod error;
mod exit_status;
#[cfg(unix)]
mod signal;

#[cfg(test)]
mod tests;

use std::pin::Pin;

use tokio::{sync::mpsc, task::JoinSet};
use tokio_util::sync::CancellationToken;

#[cfg(unix)]
pub use self::signal::UnixSignal;
pub use self::{error::Error, exit_status::ExitStatus};

type BoxFuture<E> = Pin<Box<dyn Future<Output = ExitStatus<E>> + Send + 'static>>;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ShutdownReason {
    #[cfg(unix)]
    OsSignal(&'static str),
    Manual,
    FatalTask,
}

enum Event<E> {
    Spawn { name: String, fut: BoxFuture<E> },
    ShutdownRequested { reason: ShutdownReason },
    TaskCompleted { name: String, status: ExitStatus<E> },
    TaskJoinFailed { name: String, source: tokio::task::JoinError },
}

/// A cloneable handle for spawning tasks and requesting shutdown.
#[derive(Debug)]
pub struct Handle<E> {
    tx: mpsc::UnboundedSender<Event<E>>,
    shutdown_token: CancellationToken,
}

impl<E> Clone for Handle<E> {
    fn clone(&self) -> Self {
        Self { tx: self.tx.clone(), shutdown_token: self.shutdown_token.clone() }
    }
}

impl<E> Handle<E>
where
    E: Send + 'static,
{
    /// Spawns a named task on the lifecycle.
    ///
    /// The task receives no implicit shutdown argument. Use
    /// [`Self::shutdown_token`] to observe cancellation.
    pub fn spawn<F>(&self, name: impl Into<String>, fut: F) -> &Self
    where
        F: Future<Output = ExitStatus<E>> + Send + 'static,
    {
        drop(self.tx.send(Event::Spawn { name: name.into(), fut: Box::pin(fut) }));
        self
    }

    /// Returns the root shutdown token.
    ///
    /// The token is cancelled when the lifecycle begins shutting down.
    #[must_use]
    pub fn shutdown_token(&self) -> CancellationToken { self.shutdown_token.clone() }

    /// Requests a global graceful shutdown.
    pub fn shutdown(&self) {
        drop(self.tx.send(Event::ShutdownRequested { reason: ShutdownReason::Manual }));
    }
}

/// Builder for [`LifecycleManager`].
#[derive(Debug, Clone)]
pub struct Builder {
    #[cfg(unix)]
    signals: Vec<UnixSignal>,
}

impl Default for Builder {
    fn default() -> Self {
        Self {
            #[cfg(unix)]
            signals: vec![UnixSignal::interrupt(), UnixSignal::terminate()],
        }
    }
}

impl Builder {
    /// Creates a builder with default signals (`SIGINT`, `SIGTERM` on Unix).
    #[must_use]
    pub fn new() -> Self { Self::default() }

    /// Replaces the configured Unix signals.
    #[cfg(unix)]
    #[must_use]
    pub fn signals(mut self, signals: impl IntoIterator<Item = UnixSignal>) -> Self {
        self.signals = signals.into_iter().collect();
        self
    }

    /// Adds a Unix signal.
    #[cfg(unix)]
    #[must_use]
    pub fn signal(mut self, signal: UnixSignal) -> Self {
        self.signals.push(signal);
        self
    }

    /// Disables Unix signal handling.
    #[must_use]
    pub fn without_signals(mut self) -> Self {
        #[cfg(unix)]
        {
            self.signals.clear();
        }
        self
    }

    /// Builds a [`LifecycleManager`].
    #[must_use]
    pub fn build<E>(self) -> LifecycleManager<E>
    where
        E: Send + 'static,
    {
        let (tx, rx) = mpsc::unbounded_channel();
        let shutdown_token = CancellationToken::new();
        let handle = Handle { tx, shutdown_token };
        LifecycleManager {
            handle,
            rx,
            #[cfg(unix)]
            signals: self.signals,
        }
    }
}

/// Manages task lifecycles and graceful shutdown.
#[derive(Debug)]
pub struct LifecycleManager<E = std::convert::Infallible> {
    handle: Handle<E>,
    rx: mpsc::UnboundedReceiver<Event<E>>,
    #[cfg(unix)]
    signals: Vec<UnixSignal>,
}

impl<E> Default for LifecycleManager<E>
where
    E: Send + 'static,
{
    fn default() -> Self { Self::new() }
}

impl<E> LifecycleManager<E>
where
    E: Send + 'static,
{
    /// Creates a manager with default Unix signals (`SIGINT`, `SIGTERM`).
    #[must_use]
    pub fn new() -> Self { Builder::new().build() }

    /// Returns a builder.
    #[must_use]
    pub fn builder() -> Builder { Builder::new() }

    /// Returns a cloneable handle.
    #[must_use]
    pub fn handle(&self) -> Handle<E> { self.handle.clone() }

    /// Spawns a named task.
    pub fn spawn<F>(&self, name: impl Into<String>, fut: F) -> &Self
    where
        F: Future<Output = ExitStatus<E>> + Send + 'static,
    {
        let _unused = self.handle.spawn(name, fut);
        self
    }

    /// Runs until shutdown is triggered and all managed tasks have exited.
    ///
    /// # Errors
    ///
    /// Returns an error if signal installation fails, a task join fails,
    /// or a task reports an error.
    pub async fn serve(self) -> Result<(), Error<E>> {
        let shutdown_token = self.handle.shutdown_token.clone();
        let tx = self.handle.tx.clone();
        let mut rx = self.rx;
        #[cfg(unix)]
        let signals = self.signals;
        drop(self.handle);

        #[cfg(unix)]
        spawn_signal_forwarders::<E>(&signals, &tx, &shutdown_token)?;

        let mut shutdown_reason: Option<ShutdownReason> = None;
        let mut task_error: Option<Error<E>> = None;
        let mut active_tasks: usize = 0;
        let mut spawned_count: usize = 0;
        let mut watchers = JoinSet::new();

        while let Some(event) = rx.recv().await {
            match event {
                Event::Spawn { name, fut } => {
                    if shutdown_reason.is_some() {
                        tracing::debug!("Ignoring task `{name}` spawned during shutdown");
                        continue;
                    }
                    tracing::debug!("Spawning task `{name}`");
                    active_tasks += 1;
                    spawned_count += 1;
                    watchers.spawn_watched(name, fut, tx.clone());
                }
                Event::ShutdownRequested { reason } => {
                    if shutdown_reason.is_none() {
                        tracing::info!("Starting graceful shutdown: {reason:?}");
                        shutdown_reason = Some(reason);
                        shutdown_token.cancel();
                    }
                }
                Event::TaskCompleted { name, status } => {
                    active_tasks = active_tasks.saturating_sub(1);
                    handle_status(
                        name,
                        status,
                        &mut shutdown_reason,
                        &mut task_error,
                        &shutdown_token,
                    );
                }
                Event::TaskJoinFailed { name, source } => {
                    active_tasks = active_tasks.saturating_sub(1);
                    tracing::error!("Task `{name}` join failed: {source}");
                    if task_error.is_none() {
                        task_error = Some(Error::JoinTask { name, source });
                    }
                    if shutdown_reason.is_none() {
                        shutdown_reason = Some(ShutdownReason::FatalTask);
                        shutdown_token.cancel();
                    }
                }
            }

            while let Some(res) = watchers.try_join_next() {
                if let Err(err) = res {
                    tracing::warn!("Lifecycle watcher task failed: {err}");
                }
            }

            if shutdown_reason.is_some() && active_tasks == 0 {
                break;
            }
            if shutdown_reason.is_none() && spawned_count > 0 && active_tasks == 0 && rx.is_empty()
            {
                break;
            }
        }

        shutdown_token.cancel();
        while let Some(res) = watchers.join_next().await {
            if let Err(err) = res {
                tracing::warn!("Lifecycle watcher task failed: {err}");
            }
        }

        if let Some(err) = task_error {
            return Err(err);
        }

        Ok(())
    }
}

trait JoinSetExt<E> {
    fn spawn_watched(
        &mut self,
        name: String,
        fut: BoxFuture<E>,
        tx: mpsc::UnboundedSender<Event<E>>,
    );
}

impl<E> JoinSetExt<E> for JoinSet<()>
where
    E: Send + 'static,
{
    fn spawn_watched(
        &mut self,
        name: String,
        fut: BoxFuture<E>,
        tx: mpsc::UnboundedSender<Event<E>>,
    ) {
        let task_name = name.clone();
        let join = tokio::spawn(async move {
            let status = fut.await;
            Completed { name: task_name, status }
        });

        drop(self.spawn(async move {
            match join.await {
                Ok(Completed { name, status }) => {
                    drop(tx.send(Event::TaskCompleted { name, status }));
                }
                Err(source) => {
                    drop(tx.send(Event::TaskJoinFailed { name, source }));
                }
            }
        }));
    }
}

struct Completed<E> {
    name: String,
    status: ExitStatus<E>,
}

fn handle_status<E>(
    name: String,
    status: ExitStatus<E>,
    shutdown_reason: &mut Option<ShutdownReason>,
    task_error: &mut Option<Error<E>>,
    shutdown_token: &CancellationToken,
) {
    match status {
        ExitStatus::Success => {
            tracing::debug!("Task `{name}` completed");
        }
        ExitStatus::Error(error) => {
            tracing::warn!("Task `{name}` completed with error");
            if task_error.is_none() {
                *task_error = Some(Error::Task { name, error });
            }
        }
        ExitStatus::FatalError(error) => {
            tracing::error!("Task `{name}` failed fatally, starting graceful shutdown");
            if task_error.is_none() {
                *task_error = Some(Error::FatalTask { name, error });
            }
            if shutdown_reason.is_none() {
                *shutdown_reason = Some(ShutdownReason::FatalTask);
                shutdown_token.cancel();
            }
        }
    }
}

#[cfg(unix)]
fn spawn_signal_forwarders<E>(
    specs: &[UnixSignal],
    tx: &mpsc::UnboundedSender<Event<E>>,
    shutdown_token: &CancellationToken,
) -> Result<(), Error<E>>
where
    E: Send + 'static,
{
    for spec in specs {
        let mut signal = tokio::signal::unix::signal(spec.kind())
            .map_err(|source| Error::UnixSignal { signal: spec.name(), source })?;
        let tx = tx.clone();
        let shutdown_token = shutdown_token.clone();
        let name = spec.name();
        drop(tokio::spawn(async move {
            tokio::select! {
                () = shutdown_token.cancelled() => {}
                _ = signal.recv() => {
                    drop(tx.send(Event::ShutdownRequested {
                        reason: ShutdownReason::OsSignal(name),
                    }));
                }
            }
        }));
    }

    Ok(())
}
