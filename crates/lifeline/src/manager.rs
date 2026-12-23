use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, SystemTime},
};

use tokio::{
    sync::{broadcast, mpsc},
    task::JoinSet,
};
use tokio_util::sync::CancellationToken;

#[cfg(unix)]
use crate::signal::UnixSignal;
use crate::{
    clock::{Clock, TokioClock},
    error::Error,
    event::LifecycleEvent,
    exit_status::ExitStatus,
    handle::Handle,
    health::{self, HealthReporter, HealthSnapshot, TaskSnapshot, TaskState},
    service::{
        ArcClock, BoxFuture, Criticality, RestartPolicy, ServiceContext, ServiceSpec, ShutdownPhase,
    },
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ShutdownReason {
    #[cfg(unix)]
    OsSignal(&'static str),
    Manual,
    FatalTask,
}

impl ShutdownReason {
    const fn as_str(self) -> &'static str {
        match self {
            #[cfg(unix)]
            Self::OsSignal(name) => name,
            Self::Manual => "manual",
            Self::FatalTask => "fatal_task",
        }
    }
}

pub struct SpawnRequest<E> {
    pub spec: ServiceSpec,
    pub factory: ServiceFactory<E>,
}

pub type ServiceFactory<E> = Box<dyn FnMut(ServiceContext) -> BoxFuture<E> + Send + 'static>;

pub enum RuntimeMessage<E> {
    Spawn { request: SpawnRequest<E> },
    ShutdownRequested { reason: ShutdownReason },
    TaskCompleted { id: u64, status: ExitStatus<E> },
}

/// Builder for [`LifecycleManager`].
///
/// The `STAGED` const parameter is determined by [`Builder::staged_shutdown`]
/// and carried into [`LifecycleManager`] and [`Handle`] so that
/// [`Handle::spawn`] is not available for staged lifecycles.
pub struct Builder<const STAGED: bool = false> {
    #[cfg(unix)]
    pub(crate) signals: Vec<UnixSignal>,
    clock: ArcClock,
    shutdown_timeout: Option<Duration>,
}

impl Default for Builder<false> {
    fn default() -> Self {
        Self {
            #[cfg(unix)]
            signals: vec![UnixSignal::interrupt(), UnixSignal::terminate()],
            clock: Arc::new(TokioClock),
            shutdown_timeout: None,
        }
    }
}

impl<const STAGED: bool> std::fmt::Debug for Builder<STAGED> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Builder")
            .field("shutdown_timeout", &self.shutdown_timeout)
            .field("staged_shutdown", &STAGED)
            .finish_non_exhaustive()
    }
}

impl Builder<false> {
    /// Creates a builder with default signals (`SIGINT`, `SIGTERM` on Unix).
    #[must_use]
    pub fn new() -> Self { Self::default() }

    /// Enables staged shutdown by [`ShutdownPhase`].
    ///
    /// This changes the builder's type to `Builder<true>`, which builds a
    /// `LifecycleManager<E, true>` whose `Handle` only exposes `spawn_spec`.
    /// Every long-running service must observe
    /// [`ServiceContext::service_shutdown_token`]; observing the root
    /// [`Handle::shutdown_token`] instead will deadlock staged shutdown.
    ///
    /// Because `spawn` is only implemented for `Handle<E, false>`, attempting
    /// to use it on a staged handle is a compile error:
    ///
    /// ```compile_fail
    /// use std::convert::Infallible;
    /// use lifeline::{ExitStatus, LifecycleManager};
    ///
    /// let manager = LifecycleManager::<Infallible>::builder()
    ///     .staged_shutdown()
    ///     .build();
    /// let handle = manager.handle();
    /// let _ = handle.spawn("worker", async { ExitStatus::Success });
    /// ```
    #[must_use]
    pub fn staged_shutdown(self) -> Builder<true> {
        Builder {
            #[cfg(unix)]
            signals: self.signals,
            clock: self.clock,
            shutdown_timeout: self.shutdown_timeout,
        }
    }
}

impl<const STAGED: bool> Builder<STAGED> {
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

    /// Sets a global shutdown timeout. `None` waits forever.
    ///
    /// When the deadline is exceeded, remaining task watchers are aborted and
    /// the root token is cancelled. This is a safety net, not a substitute for
    /// services responding to their shutdown token.
    #[must_use]
    pub const fn shutdown_timeout(mut self, timeout: Duration) -> Self {
        self.shutdown_timeout = Some(timeout);
        self
    }

    /// Sets a custom clock (useful for tests).
    #[must_use]
    pub fn clock(mut self, clock: Arc<dyn Clock>) -> Self {
        self.clock = clock;
        self
    }

    /// Builds a [`LifecycleManager`].
    #[must_use]
    pub fn build<E>(self) -> LifecycleManager<E, STAGED>
    where
        E: Send + 'static,
    {
        let (tx, rx) = mpsc::unbounded_channel();
        let (events, _rx) = broadcast::channel(128);
        let shutdown_token = CancellationToken::new();
        let health = Arc::new(health::HealthRegistry::default());
        let handle = Handle {
            tx,
            shutdown_token,
            health: Arc::clone(&health),
            events,
            clock: self.clock,
            next_id: Arc::new(AtomicU64::new(0)),
        };
        LifecycleManager {
            handle,
            rx,
            health,
            #[cfg(unix)]
            signals: self.signals,
            shutdown_timeout: self.shutdown_timeout,
        }
    }
}

/// Manages task lifecycles and graceful shutdown.
///
/// `STAGED` is `true` when built from [`Builder::staged_shutdown`].
pub struct LifecycleManager<E = std::convert::Infallible, const STAGED: bool = false> {
    handle: Handle<E, STAGED>,
    rx: mpsc::UnboundedReceiver<RuntimeMessage<E>>,
    health: Arc<health::HealthRegistry>,
    #[cfg(unix)]
    pub(crate) signals: Vec<UnixSignal>,
    shutdown_timeout: Option<Duration>,
}

impl<E, const STAGED: bool> std::fmt::Debug for LifecycleManager<E, STAGED> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LifecycleManager").finish_non_exhaustive()
    }
}

impl<E> Default for LifecycleManager<E>
where
    E: Send + 'static,
{
    fn default() -> Self { Self::new() }
}

struct RunningTask<E> {
    spec: ServiceSpec,
    global_token: CancellationToken,
    service_token: CancellationToken,
    restart_count: u32,
    factory: ServiceFactory<E>,
}

impl<E> LifecycleManager<E, false>
where
    E: Send + 'static,
{
    /// Creates a manager with default Unix signals (`SIGINT`, `SIGTERM`).
    #[must_use]
    pub fn new() -> Self { Builder::new().build() }

    /// Returns a builder.
    #[must_use]
    pub fn builder() -> Builder { Builder::new() }

    /// Spawns a named one-shot task on a non-staged lifecycle.
    pub fn spawn<F>(&self, name: impl Into<String>, fut: F) -> &Self
    where
        F: Future<Output = ExitStatus<E>> + Send + 'static,
    {
        let _unused = self.handle.spawn(name, fut);
        self
    }
}

impl<E, const STAGED: bool> LifecycleManager<E, STAGED>
where
    E: Send + 'static,
{
    /// Returns a cloneable handle.
    #[must_use]
    pub fn handle(&self) -> Handle<E, STAGED> { self.handle.clone() }

    /// Spawns a service described by [`ServiceSpec`] using a reusable factory.
    pub fn spawn_spec<F>(&self, spec: ServiceSpec, factory: F) -> &Self
    where
        F: FnMut(ServiceContext) -> BoxFuture<E> + Send + 'static,
    {
        let _unused = self.handle.spawn_spec(spec, factory);
        self
    }

    /// Returns a health snapshot.
    #[must_use]
    pub fn health_snapshot(&self) -> HealthSnapshot { self.health.snapshot() }

    /// Runs until shutdown is triggered and all managed tasks have exited.
    ///
    /// Without `shutdown_timeout`, a task that ignores cancellation will keep
    /// `serve()` from returning forever.
    ///
    /// # Errors
    ///
    /// Returns an error if signal installation fails or a task reports an
    /// error (fatal tasks, or critical `ExitStatus::Error` when not restarted).
    #[expect(
        clippy::too_many_lines,
        reason = "Lifecycle event loop coordinates spawn/shutdown/restart in one place for clarity"
    )]
    pub async fn serve(self) -> Result<(), Error<E>> {
        let shutdown_token = self.handle.shutdown_token.clone();
        let tx = self.handle.tx.clone();
        let events = self.handle.events.clone();
        let clock = Arc::clone(&self.handle.clock);
        let mut rx = self.rx;
        #[cfg(unix)]
        let signals = self.signals;
        let health = Arc::clone(&self.health);
        let shutdown_timeout = self.shutdown_timeout;
        let staged_shutdown = STAGED;
        let next_id = Arc::clone(&self.handle.next_id);
        drop(self.handle);

        #[cfg(unix)]
        spawn_signal_forwarders::<E>(&signals, &tx, &shutdown_token)?;

        let mut shutdown_reason: Option<ShutdownReason> = None;
        let mut task_error: Option<Error<E>> = None;
        let mut active_tasks: usize = 0;
        let mut spawned_count: usize = 0;
        let mut watchers = JoinSet::new();
        let mut tasks: BTreeMap<u64, RunningTask<E>> = BTreeMap::new();
        let mut pending_shutdown_phases: Option<Vec<ShutdownPhase>> = None;
        let mut shutdown_deadline: Option<tokio::time::Instant> = None;

        loop {
            if shutdown_reason.is_some() && active_tasks == 0 {
                break;
            }
            if shutdown_reason.is_none() && spawned_count > 0 && active_tasks == 0 && rx.is_empty()
            {
                break;
            }

            let event = if let Some(deadline) = shutdown_deadline {
                match tokio::time::timeout_at(deadline, rx.recv()).await {
                    Ok(event) => event,
                    Err(_elapsed) => {
                        tracing::error!("Shutdown deadline exceeded, aborting remaining tasks");
                        watchers.abort_all();
                        shutdown_token.cancel();
                        break;
                    }
                }
            } else {
                rx.recv().await
            };

            let Some(event) = event else {
                if active_tasks == 0 {
                    break;
                }
                while let Some(_joined) = watchers.join_next().await {}
                break;
            };

            match event {
                RuntimeMessage::Spawn { request } => {
                    if shutdown_reason.is_some() {
                        tracing::debug!(
                            "Ignoring task `{}` spawned during shutdown",
                            request.spec.name
                        );
                        continue;
                    }
                    spawned_count += 1;
                    SpawnTask {
                        request,
                        next_id: &next_id,
                        tx: &tx,
                        health: &health,
                        events: &events,
                        clock: &clock,
                        shutdown_token: &shutdown_token,
                        tasks: &mut tasks,
                        watchers: &mut watchers,
                        active_tasks: &mut active_tasks,
                    }
                    .spawn();
                }
                RuntimeMessage::ShutdownRequested { reason } => {
                    if shutdown_reason.is_none() {
                        let reason_str = reason.as_str();
                        tracing::info!("Starting graceful shutdown: {reason_str}");
                        drop(
                            events.send(LifecycleEvent::ShutdownRequested {
                                reason: reason_str.into(),
                            }),
                        );
                        shutdown_reason = Some(reason);
                        if let Some(timeout) = shutdown_timeout {
                            shutdown_deadline = Some(tokio::time::Instant::now() + timeout);
                        }
                        if staged_shutdown {
                            pending_shutdown_phases = Some(ordered_phases(&tasks));
                            advance_shutdown_phases(
                                &mut pending_shutdown_phases,
                                &tasks,
                                &shutdown_token,
                            );
                        } else {
                            shutdown_token.cancel();
                        }
                    }
                }
                RuntimeMessage::TaskCompleted { id, status } => {
                    active_tasks = active_tasks.saturating_sub(1);
                    TaskCompletion {
                        id,
                        status,
                        tasks: &mut tasks,
                        task_error: &mut task_error,
                        shutdown_reason: &mut shutdown_reason,
                        shutdown_token: &shutdown_token,
                        tx: &tx,
                        health: &health,
                        events: &events,
                        clock: &clock,
                        watchers: &mut watchers,
                        active_tasks: &mut active_tasks,
                        pending_shutdown_phases: &mut pending_shutdown_phases,
                        shutdown_timeout,
                        shutdown_deadline: &mut shutdown_deadline,
                        staged_shutdown,
                    }
                    .apply();
                    if shutdown_reason.is_some() {
                        advance_shutdown_phases(
                            &mut pending_shutdown_phases,
                            &tasks,
                            &shutdown_token,
                        );
                    }
                }
            }
        }

        while watchers.join_next().await.is_some() {}

        if let Some(err) = task_error {
            return Err(err);
        }
        Ok(())
    }
}

struct SpawnTask<'a, E> {
    request: SpawnRequest<E>,
    next_id: &'a AtomicU64,
    tx: &'a mpsc::UnboundedSender<RuntimeMessage<E>>,
    health: &'a Arc<health::HealthRegistry>,
    events: &'a broadcast::Sender<LifecycleEvent>,
    clock: &'a ArcClock,
    shutdown_token: &'a CancellationToken,
    tasks: &'a mut BTreeMap<u64, RunningTask<E>>,
    watchers: &'a mut JoinSet<()>,
    active_tasks: &'a mut usize,
}

impl<E> SpawnTask<'_, E>
where
    E: Send + 'static,
{
    fn spawn(mut self) {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed) + 1;
        let service_token = self.shutdown_token.child_token();
        let spec = self.request.spec.clone();
        let snapshot = TaskSnapshot {
            id,
            name: spec.name.clone(),
            kind: spec.kind,
            criticality: spec.criticality,
            restart_policy: spec.restart,
            shutdown_phase: spec.shutdown.phase,
            state: TaskState::Pending,
            restart_count: 0,
            last_error: None,
            updated_at: SystemTime::now(),
        };
        self.health.insert(snapshot);
        drop(self.events.send(LifecycleEvent::Spawned { id, name: spec.name.clone() }));

        let ctx = ServiceContext::new(
            self.shutdown_token.clone(),
            service_token.clone(),
            HealthReporter::new(id, Arc::clone(self.health)),
            Arc::clone(self.clock),
        );
        let fut = (self.request.factory)(ctx);
        let name = spec.name.to_string();
        drop(self.tasks.insert(
            id,
            RunningTask {
                spec,
                global_token: self.shutdown_token.clone(),
                service_token,
                restart_count: 0,
                factory: self.request.factory,
            },
        ));
        *self.active_tasks += 1;
        spawn_watcher(id, name, fut, self.tx.clone(), self.health, self.events, self.watchers);
    }
}

fn spawn_watcher<E>(
    id: u64,
    name: String,
    fut: BoxFuture<E>,
    tx: mpsc::UnboundedSender<RuntimeMessage<E>>,
    health: &health::HealthRegistry,
    events: &broadcast::Sender<LifecycleEvent>,
    watchers: &mut JoinSet<()>,
) where
    E: Send + 'static,
{
    health.update(id, |task| {
        task.state = TaskState::Running;
        task.updated_at = SystemTime::now();
    });
    drop(events.send(LifecycleEvent::StateChanged {
        id,
        name: name.clone().into(),
        state: TaskState::Running,
    }));
    drop(watchers.spawn(async move {
        tracing::debug!("Task `{name}` started");
        let status = fut.await;
        drop(tx.send(RuntimeMessage::TaskCompleted { id, status }));
    }));
}

struct TaskCompletion<'a, E> {
    id: u64,
    status: ExitStatus<E>,
    tasks: &'a mut BTreeMap<u64, RunningTask<E>>,
    task_error: &'a mut Option<Error<E>>,
    shutdown_reason: &'a mut Option<ShutdownReason>,
    shutdown_token: &'a CancellationToken,
    tx: &'a mpsc::UnboundedSender<RuntimeMessage<E>>,
    health: &'a Arc<health::HealthRegistry>,
    events: &'a broadcast::Sender<LifecycleEvent>,
    clock: &'a ArcClock,
    watchers: &'a mut JoinSet<()>,
    active_tasks: &'a mut usize,
    pending_shutdown_phases: &'a mut Option<Vec<ShutdownPhase>>,
    shutdown_timeout: Option<Duration>,
    shutdown_deadline: &'a mut Option<tokio::time::Instant>,
    staged_shutdown: bool,
}

impl<E> TaskCompletion<'_, E>
where
    E: Send + 'static,
{
    fn apply(self) {
        let Some(task) = self.tasks.get_mut(&self.id) else {
            return;
        };
        let name = task.spec.name.to_string();

        match self.status {
            ExitStatus::Success => {
                tracing::debug!("Task `{name}` completed");
                self.health.update(self.id, |t| {
                    t.state = TaskState::Succeeded;
                    t.updated_at = SystemTime::now();
                });
                drop(self.events.send(LifecycleEvent::StateChanged {
                    id: self.id,
                    name: name.into(),
                    state: TaskState::Succeeded,
                }));
                drop(self.tasks.remove(&self.id));
            }
            ExitStatus::Error(error) => {
                tracing::warn!("Task `{name}` completed with error");
                let should_restart = should_restart(task, self.shutdown_reason.is_some());
                self.health.update(self.id, |t| {
                    t.last_error = Some("task error".to_owned());
                    t.updated_at = SystemTime::now();
                });
                if should_restart {
                    RestartTask {
                        id: self.id,
                        task,
                        tx: self.tx,
                        health: self.health,
                        events: self.events,
                        clock: self.clock,
                        watchers: self.watchers,
                        active_tasks: self.active_tasks,
                    }
                    .schedule();
                    return;
                }

                self.health.update(self.id, |t| {
                    t.state = TaskState::Failed;
                    t.updated_at = SystemTime::now();
                });
                drop(self.events.send(LifecycleEvent::StateChanged {
                    id: self.id,
                    name: name.clone().into(),
                    state: TaskState::Failed,
                }));

                if self.task_error.is_none() && task.spec.criticality == Criticality::Critical {
                    *self.task_error = Some(Error::Task { name, error });
                }

                // Preserve legacy behavior: Error does not trigger global
                // shutdown. FatalError is the explicit shutdown signal.
                drop(self.tasks.remove(&self.id));
            }
            ExitStatus::FatalError(error) => {
                tracing::error!("Task `{name}` failed fatally, starting graceful shutdown");
                self.health.update(self.id, |t| {
                    t.state = TaskState::Fatal;
                    t.last_error = Some("fatal task error".to_owned());
                    t.updated_at = SystemTime::now();
                });
                drop(self.events.send(LifecycleEvent::StateChanged {
                    id: self.id,
                    name: name.clone().into(),
                    state: TaskState::Fatal,
                }));
                if self.task_error.is_none() {
                    *self.task_error = Some(Error::FatalTask { name, error });
                }
                if self.shutdown_reason.is_none() {
                    let reason = ShutdownReason::FatalTask;
                    let reason_str = reason.as_str();
                    tracing::info!("Starting graceful shutdown: {reason_str}");
                    drop(
                        self.events
                            .send(LifecycleEvent::ShutdownRequested { reason: reason_str.into() }),
                    );
                    *self.shutdown_reason = Some(reason);
                    if let Some(timeout) = self.shutdown_timeout {
                        *self.shutdown_deadline = Some(tokio::time::Instant::now() + timeout);
                    }
                    if self.staged_shutdown {
                        *self.pending_shutdown_phases = Some(ordered_phases(self.tasks));
                    } else {
                        self.shutdown_token.cancel();
                    }
                }
                drop(self.tasks.remove(&self.id));
            }
        }
    }
}

fn should_restart<E>(task: &RunningTask<E>, shutting_down: bool) -> bool {
    if shutting_down {
        return false;
    }
    match task.spec.restart {
        RestartPolicy::Never => false,
        RestartPolicy::OnFailure { max_restarts, .. } => {
            max_restarts.is_none_or(|max| task.restart_count < max)
        }
    }
}

struct RestartTask<'a, E> {
    id: u64,
    task: &'a mut RunningTask<E>,
    tx: &'a mpsc::UnboundedSender<RuntimeMessage<E>>,
    health: &'a Arc<health::HealthRegistry>,
    events: &'a broadcast::Sender<LifecycleEvent>,
    clock: &'a ArcClock,
    watchers: &'a mut JoinSet<()>,
    active_tasks: &'a mut usize,
}

impl<E> RestartTask<'_, E>
where
    E: Send + 'static,
{
    fn schedule(self) {
        let attempt = self.task.restart_count + 1;
        self.task.restart_count = attempt;
        let name = self.task.spec.name.to_string();
        let delay = match self.task.spec.restart {
            RestartPolicy::Never => Duration::ZERO,
            RestartPolicy::OnFailure { backoff, .. } => {
                backoff.delay_for(attempt.saturating_sub(1))
            }
        };

        self.health.update(self.id, |t| {
            t.state = TaskState::Restarting;
            t.restart_count = attempt;
            t.updated_at = SystemTime::now();
        });
        drop(self.events.send(LifecycleEvent::RestartScheduled {
            id: self.id,
            name: name.clone().into(),
            attempt,
        }));
        drop(self.events.send(LifecycleEvent::StateChanged {
            id: self.id,
            name: name.clone().into(),
            state: TaskState::Restarting,
        }));

        let service_token = self.task.global_token.child_token();
        self.task.service_token = service_token.clone();
        let global_token = self.task.global_token.clone();
        let ctx = ServiceContext::new(
            global_token,
            service_token.clone(),
            HealthReporter::new(self.id, Arc::clone(self.health)),
            Arc::clone(self.clock),
        );
        let fut = (self.task.factory)(ctx);
        let tx = self.tx.clone();
        let health = Arc::clone(self.health);
        let events = self.events.clone();
        let clock = Arc::clone(self.clock);
        let id = self.id;

        *self.active_tasks += 1;
        drop(self.watchers.spawn(async move {
            if service_token.is_cancelled() {
                drop(tx.send(RuntimeMessage::TaskCompleted { id, status: ExitStatus::Success }));
                return;
            }

            clock.sleep(delay).await;

            if service_token.is_cancelled() {
                drop(tx.send(RuntimeMessage::TaskCompleted { id, status: ExitStatus::Success }));
                return;
            }

            health.update(id, |t| {
                t.state = TaskState::Running;
                t.updated_at = SystemTime::now();
            });
            drop(events.send(LifecycleEvent::StateChanged {
                id,
                name: name.clone().into(),
                state: TaskState::Running,
            }));
            tracing::debug!("Task `{name}` restarted (attempt {attempt})");
            let status = fut.await;
            drop(tx.send(RuntimeMessage::TaskCompleted { id, status }));
        }));
    }
}

fn ordered_phases<E>(tasks: &BTreeMap<u64, RunningTask<E>>) -> Vec<ShutdownPhase> {
    let mut phases: Vec<ShutdownPhase> = tasks.values().map(|t| t.spec.shutdown.phase).collect();
    phases.sort();
    phases.dedup();
    phases
}

fn advance_shutdown_phases<E>(
    pending: &mut Option<Vec<ShutdownPhase>>,
    tasks: &BTreeMap<u64, RunningTask<E>>,
    global_shutdown_token: &CancellationToken,
) {
    let Some(phases) = pending else {
        return;
    };

    while let Some(phase) = phases.first().copied() {
        let has_active_in_phase = tasks.values().any(|t| t.spec.shutdown.phase == phase);
        if has_active_in_phase {
            for task in tasks.values().filter(|t| t.spec.shutdown.phase == phase) {
                task.service_token.cancel();
            }
            return;
        }
        let _ = phases.remove(0);
    }

    // No remaining phased tasks; cancel global token for legacy tasks/fallback.
    global_shutdown_token.cancel();
    *pending = None;
}

#[cfg(unix)]
fn spawn_signal_forwarders<E>(
    specs: &[UnixSignal],
    tx: &mpsc::UnboundedSender<RuntimeMessage<E>>,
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
            loop {
                if shutdown_token.is_cancelled() {
                    break;
                }
                if tokio::time::timeout(Duration::from_millis(200), signal.recv()).await
                    == Ok(Some(()))
                {
                    drop(tx.send(RuntimeMessage::ShutdownRequested {
                        reason: ShutdownReason::OsSignal(name),
                    }));
                    break;
                }
            }
        }));
    }

    Ok(())
}
