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
pub struct Handle<E> {
    pub(super) tx: mpsc::UnboundedSender<RuntimeMessage<E>>,
    pub(super) shutdown_token: CancellationToken,
    pub(super) health: Arc<health::HealthRegistry>,
    pub(super) events: broadcast::Sender<LifecycleEvent>,
    pub(super) clock: ArcClock,
    pub(super) next_id: Arc<AtomicU64>,
}

impl<E> Clone for Handle<E> {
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

impl<E> std::fmt::Debug for Handle<E> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Handle").finish_non_exhaustive()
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
    ///
    /// # Panics
    ///
    /// Panics if the internal one-shot future was already consumed (should not
    /// happen).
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

    /// Spawns a service described by [`ServiceSpec`] using a reusable factory.
    ///
    /// The factory is called for the initial run and for each restart attempt.
    /// For restartable services, the factory must be reusable.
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
    /// The token is cancelled when the lifecycle begins shutting down.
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
