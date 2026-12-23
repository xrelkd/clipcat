use std::sync::{Arc, atomic::AtomicU64};

use tokio::sync::{broadcast, mpsc};
use tokio_util::sync::CancellationToken;

use crate::{
    event::LifecycleEvent,
    exit_status::ExitStatus,
    health::{self, HealthSnapshot},
    manager::{RuntimeMessage, ShutdownReason, SpawnRequest},
    service::{ArcClock, BoxFuture, ServiceContext, ServiceSpec},
};

/// A cloneable handle for spawning tasks and requesting shutdown.
///
/// The `STAGED` const parameter is a compile-time marker for the manager's
/// shutdown mode:
///
/// - `Handle<E, false>` (the default) offers both [`Self::spawn`] and
///   [`Self::spawn_spec`], and observes the root [`Self::shutdown_token`].
/// - `Handle<E, true>` only offers [`Self::spawn_spec`], so every long-running
///   service is guaranteed to receive its own
///   [`ServiceContext::service_shutdown_token`].
pub struct Handle<E, const STAGED: bool = false> {
    pub(super) tx: mpsc::UnboundedSender<RuntimeMessage<E>>,
    pub(super) shutdown_token: CancellationToken,
    pub(super) health: Arc<health::HealthRegistry>,
    pub(super) events: broadcast::Sender<LifecycleEvent>,
    pub(super) clock: ArcClock,
    pub(super) next_id: Arc<AtomicU64>,
}

impl<E, const STAGED: bool> Clone for Handle<E, STAGED> {
    fn clone(&self) -> Self {
        Self {
            tx: self.tx.clone(),
            shutdown_token: self.shutdown_token.clone(),
            health: Arc::clone(&self.health),
            events: self.events.clone(),
            clock: Arc::clone(&self.clock),
            next_id: Arc::clone(&self.next_id),
        }
    }
}

impl<E, const STAGED: bool> std::fmt::Debug for Handle<E, STAGED> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Handle").finish_non_exhaustive()
    }
}

impl<E> Handle<E, false>
where
    E: Send + 'static,
{
    /// Spawns a named one-shot future on a non-staged lifecycle.
    ///
    /// The task receives no implicit shutdown argument; observe
    /// [`Self::shutdown_token`] to react to shutdown. The task is registered
    /// with default [`ServiceSpec`] values (worker kind, critical, no restart,
    /// `WORKER` phase).
    ///
    /// Staged lifecycles deliberately do not expose this method: a future
    /// spawned this way cannot access its `service_shutdown_token`, which would
    /// deadlock staged shutdown. Use [`Self::spawn_spec`] instead.
    ///
    /// # Panics
    ///
    /// Panics if the one-shot future is consumed more than once, which cannot
    /// happen because `spawn` registers the task with `RestartPolicy::Never`.
    pub fn spawn<F>(&self, name: impl Into<String>, fut: F) -> &Self
    where
        F: Future<Output = ExitStatus<E>> + Send + 'static,
    {
        let spec = ServiceSpec::new(name.into());
        let mut fut = Some(fut);
        self.spawn_spec(spec, move |_ctx| {
            let fut = fut.take().expect("one-shot spawn future consumed once");
            Box::pin(fut)
        })
    }
}

impl<E, const STAGED: bool> Handle<E, STAGED>
where
    E: Send + 'static,
{
    /// Spawns a service described by [`ServiceSpec`] using a reusable factory.
    ///
    /// The factory is called for the initial run and for each restart attempt,
    /// so restartable services must use a reusable factory. With staged
    /// shutdown, long-running services must observe
    /// [`ServiceContext::service_shutdown_token`] rather than the root
    /// [`Self::shutdown_token`].
    pub fn spawn_spec<F>(&self, spec: ServiceSpec, mut factory: F) -> &Self
    where
        F: FnMut(ServiceContext) -> BoxFuture<E> + Send + 'static,
    {
        drop(self.tx.send(RuntimeMessage::Spawn {
            request: SpawnRequest { spec, factory: Box::new(move |ctx| factory(ctx)) },
        }));
        self
    }

    /// Returns the root shutdown token.
    ///
    /// In classic mode this token is cancelled as soon as shutdown is
    /// requested. In staged mode it is only cancelled after every shutdown
    /// phase has finished (or the global timeout expires); tasks should use
    /// [`ServiceContext::service_shutdown_token`] instead.
    #[must_use]
    pub fn shutdown_token(&self) -> CancellationToken { self.shutdown_token.clone() }

    /// Requests a global graceful shutdown.
    pub fn shutdown(&self) {
        drop(self.tx.send(RuntimeMessage::ShutdownRequested { reason: ShutdownReason::Manual }));
    }

    /// Returns a snapshot of task health/state.
    #[must_use]
    pub fn health_snapshot(&self) -> HealthSnapshot { self.health.snapshot() }

    /// Subscribes to lifecycle events.
    #[must_use]
    pub fn subscribe(&self) -> broadcast::Receiver<LifecycleEvent> { self.events.subscribe() }
}
