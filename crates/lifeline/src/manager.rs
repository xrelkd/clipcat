use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, SystemTime},
};

use tokio::{
    sync::{broadcast, mpsc},
    task::{JoinError, JoinSet},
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
    ///     .build::<Infallible>();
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
    /// When the deadline is exceeded, remaining tasks are aborted and the root
    /// token is cancelled. Aborted tasks are reported as [`Error::JoinTask`]
    /// with [`TaskState::Cancelled`]. Individual services can set a tighter
    /// deadline via [`crate::ShutdownSpec::with_timeout`].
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
    /// `serve()` from returning forever unless its own
    /// [`crate::ShutdownSpec::with_timeout`] is set.
    ///
    /// # Errors
    ///
    /// Returns an error if signal installation fails, a task panics or is
    /// aborted (`Error::JoinTask`), or a task reports an error (fatal tasks, or
    /// critical `ExitStatus::Error` when not restarted).
    pub async fn serve(self) -> Result<(), Error<E>> {
        let Self {
            handle,
            rx,
            health,
            #[cfg(unix)]
            signals,
            shutdown_timeout,
        } = self;
        let runtime = Runtime {
            tx: handle.tx.clone(),
            rx,
            events: handle.events.clone(),
            health: Arc::clone(&health),
            clock: Arc::clone(&handle.clock),
            shutdown_token: handle.shutdown_token.clone(),
            next_id: Arc::clone(&handle.next_id),
            #[cfg(unix)]
            signals,
            shutdown_timeout,
            staged_shutdown: STAGED,
            tasks: BTreeMap::new(),
            watchers: JoinSet::new(),
            join_ids: BTreeMap::new(),
            abort_handles: BTreeMap::new(),
            shutdown_cancelled: BTreeSet::new(),
            shutdown_deadlines: BTreeMap::new(),
            active_tasks: 0,
            spawned_count: 0,
            shutdown_reason: None,
            task_error: None,
            pending_shutdown_phases: None,
            shutdown_deadline: None,
        };
        drop(handle);
        runtime.run().await
    }
}

struct Runtime<E> {
    tx: mpsc::UnboundedSender<RuntimeMessage<E>>,
    rx: mpsc::UnboundedReceiver<RuntimeMessage<E>>,
    events: broadcast::Sender<LifecycleEvent>,
    health: Arc<health::HealthRegistry>,
    clock: ArcClock,
    shutdown_token: CancellationToken,
    next_id: Arc<AtomicU64>,
    #[cfg(unix)]
    signals: Vec<UnixSignal>,
    shutdown_timeout: Option<Duration>,
    staged_shutdown: bool,

    tasks: BTreeMap<u64, RunningTask<E>>,
    watchers: JoinSet<(u64, ExitStatus<E>)>,
    join_ids: BTreeMap<tokio::task::Id, u64>,
    abort_handles: BTreeMap<u64, tokio::task::AbortHandle>,
    shutdown_cancelled: BTreeSet<u64>,
    shutdown_deadlines: BTreeMap<u64, tokio::time::Instant>,
    active_tasks: usize,
    spawned_count: usize,
    shutdown_reason: Option<ShutdownReason>,
    task_error: Option<Error<E>>,
    pending_shutdown_phases: Option<Vec<ShutdownPhase>>,
    shutdown_deadline: Option<tokio::time::Instant>,
}

impl<E> Runtime<E>
where
    E: Send + 'static,
{
    async fn run(mut self) -> Result<(), Error<E>> {
        #[cfg(unix)]
        spawn_signal_forwarders::<E>(&self.signals, &self.tx, &self.shutdown_token)?;

        loop {
            if self.shutdown_reason.is_some() && self.active_tasks == 0 {
                break;
            }
            if self.shutdown_reason.is_none()
                && self.spawned_count > 0
                && self.active_tasks == 0
                && self.rx.is_empty()
            {
                break;
            }

            let next_deadline = self.next_deadline();
            tokio::select! {
                Some(msg) = self.rx.recv() => self.handle_message(msg),
                Some(joined) = self.watchers.join_next(), if !self.watchers.is_empty() => {
                    self.handle_join(joined);
                }
                () = async {
                    match next_deadline {
                        Some(deadline) => tokio::time::sleep_until(deadline).await,
                        None => std::future::pending().await,
                    }
                } => self.handle_deadline(),
            }
        }

        while self.watchers.join_next().await.is_some() {}

        self.task_error.map_or_else(|| Ok(()), Err)
    }

    fn next_deadline(&self) -> Option<tokio::time::Instant> {
        self.shutdown_deadline.into_iter().chain(self.shutdown_deadlines.values().copied()).min()
    }

    fn handle_deadline(&mut self) {
        let now = tokio::time::Instant::now();
        if self.shutdown_deadline.is_some_and(|deadline| deadline <= now) {
            tracing::error!("Global shutdown deadline exceeded, aborting remaining tasks");
            self.shutdown_deadline = None;
            self.pending_shutdown_phases = None;
            self.shutdown_deadlines.clear();
            self.shutdown_token.cancel();
            self.watchers.abort_all();
            return;
        }

        let expired: Vec<u64> = self
            .shutdown_deadlines
            .iter()
            .filter(|(_, deadline)| **deadline <= now)
            .map(|(&id, _)| id)
            .collect();
        for id in expired {
            let _unused = self.shutdown_deadlines.remove(&id);
            if let Some(handle) = self.abort_handles.remove(&id) {
                let name = self.tasks.get(&id).map_or("unknown", |t| t.spec.name.as_ref());
                tracing::warn!("Task `{name}` exceeded its shutdown timeout, aborting");
                handle.abort();
            }
        }
    }

    fn handle_message(&mut self, msg: RuntimeMessage<E>) {
        match msg {
            RuntimeMessage::Spawn { mut request } => {
                if self.shutdown_reason.is_some() {
                    tracing::debug!(
                        "Ignoring task `{}` spawned during shutdown",
                        request.spec.name
                    );
                    return;
                }
                self.spawned_count += 1;
                let id = self.next_id.fetch_add(1, Ordering::Relaxed) + 1;
                let service_token = self.shutdown_token.child_token();
                let spec = request.spec;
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
                    HealthReporter::new(id, Arc::clone(&self.health)),
                    Arc::clone(&self.clock),
                );
                let fut = (request.factory)(ctx);
                drop(self.tasks.insert(
                    id,
                    RunningTask {
                        spec,
                        global_token: self.shutdown_token.clone(),
                        service_token,
                        restart_count: 0,
                        factory: request.factory,
                    },
                ));
                self.register_task(id, fut);
            }
            RuntimeMessage::ShutdownRequested { reason } => self.begin_shutdown(reason),
        }
    }

    fn register_task(&mut self, id: u64, fut: BoxFuture<E>) {
        let Some(task) = self.tasks.get(&id) else {
            return;
        };
        let name = task.spec.name.to_string();
        self.health.update(id, |t| {
            t.state = TaskState::Running;
            t.updated_at = SystemTime::now();
        });
        drop(self.events.send(LifecycleEvent::StateChanged {
            id,
            name: name.clone().into(),
            state: TaskState::Running,
        }));

        let handle = self.watchers.spawn(async move { (id, fut.await) });
        let join_id = handle.id();
        let _unused = self.abort_handles.insert(id, handle);
        let _unused = self.join_ids.insert(join_id, id);
        self.active_tasks += 1;
        tracing::debug!("Task `{name}` started");
    }

    fn handle_join(&mut self, joined: Result<(u64, ExitStatus<E>), JoinError>) {
        match joined {
            Ok((id, status)) => {
                self.join_ids.retain(|_, task_id| *task_id != id);
                let _unused = self.abort_handles.remove(&id);
                self.active_tasks = self.active_tasks.saturating_sub(1);
                self.apply_completion(id, status);
            }
            Err(err) => {
                let Some(id) = self.join_ids.remove(&err.id()) else {
                    tracing::error!("Joined an untracked lifecycle task");
                    return;
                };
                let _unused = self.abort_handles.remove(&id);
                self.active_tasks = self.active_tasks.saturating_sub(1);
                self.apply_join_error(id, err);
            }
        }
        if self.shutdown_reason.is_some() {
            self.advance_shutdown_phases();
        }
    }

    fn apply_completion(&mut self, id: u64, status: ExitStatus<E>) {
        let Some(task) = self.tasks.get(&id) else {
            return;
        };
        let name = task.spec.name.to_string();
        let criticality = task.spec.criticality;
        let cancelled = self.shutdown_reason.is_some() && task.service_token.is_cancelled();
        let should_restart = should_restart(task, self.shutdown_reason.is_some());

        match status {
            ExitStatus::Success => {
                let state = if cancelled { TaskState::Cancelled } else { TaskState::Succeeded };
                tracing::debug!("Task `{name}` {}", state);
                self.health.update(id, |t| {
                    t.state = state;
                    t.updated_at = SystemTime::now();
                });
                drop(self.events.send(LifecycleEvent::StateChanged {
                    id,
                    name: name.into(),
                    state,
                }));
                let _unused = self.tasks.remove(&id);
                let _unused = self.shutdown_deadlines.remove(&id);
            }
            ExitStatus::Error(error) => {
                tracing::warn!("Task `{name}` completed with error");
                if should_restart {
                    self.schedule_restart(id);
                    return;
                }

                self.health.update(id, |t| {
                    t.last_error = Some("task error".to_owned());
                    t.state = TaskState::Failed;
                    t.updated_at = SystemTime::now();
                });
                drop(self.events.send(LifecycleEvent::StateChanged {
                    id,
                    name: name.clone().into(),
                    state: TaskState::Failed,
                }));

                // Preserve legacy behavior: Error does not trigger global
                // shutdown. FatalError is the explicit shutdown signal.
                if self.task_error.is_none() && criticality == Criticality::Critical {
                    self.task_error = Some(Error::Task { name, error });
                }
                let _unused = self.tasks.remove(&id);
                let _unused = self.shutdown_deadlines.remove(&id);
            }
            ExitStatus::FatalError(error) => {
                tracing::error!("Task `{name}` failed fatally, starting graceful shutdown");
                self.health.update(id, |t| {
                    t.state = TaskState::Fatal;
                    t.last_error = Some("fatal task error".to_owned());
                    t.updated_at = SystemTime::now();
                });
                drop(self.events.send(LifecycleEvent::StateChanged {
                    id,
                    name: name.clone().into(),
                    state: TaskState::Fatal,
                }));
                if self.task_error.is_none() {
                    self.task_error = Some(Error::FatalTask { name, error });
                }
                self.begin_shutdown(ShutdownReason::FatalTask);
                let _unused = self.tasks.remove(&id);
                let _unused = self.shutdown_deadlines.remove(&id);
            }
        }
    }

    fn apply_join_error(&mut self, id: u64, source: JoinError) {
        let Some(task) = self.tasks.get(&id) else {
            return;
        };
        let name = task.spec.name.to_string();
        let aborted = source.is_cancelled();
        let state = if aborted { TaskState::Cancelled } else { TaskState::Failed };

        if aborted {
            tracing::warn!("Task `{name}` was cancelled during shutdown");
        } else {
            tracing::error!("Task `{name}` panicked: {source}");
        }
        self.health.update(id, |t| {
            t.state = state;
            t.last_error = Some(if aborted {
                "shutdown timeout".to_owned()
            } else {
                "task panicked".to_owned()
            });
            t.updated_at = SystemTime::now();
        });
        drop(self.events.send(LifecycleEvent::StateChanged {
            id,
            name: name.clone().into(),
            state,
        }));
        if self.task_error.is_none() {
            self.task_error = Some(Error::JoinTask { name, source });
        }
        if !aborted {
            self.begin_shutdown(ShutdownReason::FatalTask);
        }
        let _unused = self.tasks.remove(&id);
        let _unused = self.shutdown_deadlines.remove(&id);
    }

    fn schedule_restart(&mut self, id: u64) {
        let attempt = {
            let Some(task) = self.tasks.get_mut(&id) else {
                return;
            };
            task.restart_count += 1;
            task.restart_count
        };
        let (name, delay, service_token, fut) = {
            let Some(task) = self.tasks.get_mut(&id) else {
                return;
            };
            let delay = match task.spec.restart {
                RestartPolicy::Never => Duration::ZERO,
                RestartPolicy::OnFailure { backoff, .. } => {
                    backoff.delay_for(attempt.saturating_sub(1))
                }
            };
            let service_token = task.global_token.child_token();
            task.service_token = service_token.clone();
            let ctx = ServiceContext::new(
                task.global_token.clone(),
                service_token.clone(),
                HealthReporter::new(id, Arc::clone(&self.health)),
                Arc::clone(&self.clock),
            );
            (task.spec.name.to_string(), delay, service_token, (task.factory)(ctx))
        };

        self.health.update(id, |t| {
            t.state = TaskState::Restarting;
            t.restart_count = attempt;
            t.updated_at = SystemTime::now();
        });
        drop(self.events.send(LifecycleEvent::RestartScheduled {
            id,
            name: name.clone().into(),
            attempt,
        }));
        drop(self.events.send(LifecycleEvent::StateChanged {
            id,
            name: name.clone().into(),
            state: TaskState::Restarting,
        }));

        let clock = Arc::clone(&self.clock);
        let health = Arc::clone(&self.health);
        let events = self.events.clone();
        let handle = self.watchers.spawn(async move {
            if service_token.is_cancelled() {
                return (id, ExitStatus::Success);
            }

            clock.sleep(delay).await;

            if service_token.is_cancelled() {
                return (id, ExitStatus::Success);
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
            (id, fut.await)
        });
        let join_id = handle.id();
        let _unused = self.abort_handles.insert(id, handle);
        let _unused = self.join_ids.insert(join_id, id);
        self.active_tasks += 1;
    }

    fn begin_shutdown(&mut self, reason: ShutdownReason) {
        if self.shutdown_reason.is_some() {
            return;
        }
        let reason_str = reason.as_str();
        tracing::info!("Starting graceful shutdown: {reason_str}");
        drop(self.events.send(LifecycleEvent::ShutdownRequested { reason: reason_str.into() }));
        self.shutdown_reason = Some(reason);
        if let Some(timeout) = self.shutdown_timeout {
            self.shutdown_deadline = Some(tokio::time::Instant::now() + timeout);
        }
        if self.staged_shutdown {
            self.pending_shutdown_phases = Some(ordered_phases(&self.tasks));
            self.advance_shutdown_phases();
        } else {
            self.shutdown_token.cancel();
            let now = tokio::time::Instant::now();
            for (&id, task) in &self.tasks {
                let _unused = self.shutdown_cancelled.insert(id);
                if let Some(timeout) = task.spec.shutdown.timeout {
                    let _unused = self.shutdown_deadlines.insert(id, now + timeout);
                }
            }
        }
    }

    fn advance_shutdown_phases(&mut self) {
        if self.pending_shutdown_phases.is_none() {
            return;
        }

        loop {
            let Some(phase) =
                self.pending_shutdown_phases.as_ref().and_then(|phases| phases.first().copied())
            else {
                self.shutdown_token.cancel();
                self.pending_shutdown_phases = None;
                return;
            };
            let in_phase: Vec<u64> = self
                .tasks
                .iter()
                .filter(|(_, task)| task.spec.shutdown.phase == phase)
                .filter(|(id, _)| !self.shutdown_cancelled.contains(id))
                .map(|(&id, _)| id)
                .collect();
            if in_phase.is_empty() {
                if let Some(phases) = self.pending_shutdown_phases.as_mut() {
                    let _unused = phases.remove(0);
                }
                continue;
            }

            let now = tokio::time::Instant::now();
            for id in in_phase {
                let _unused = self.shutdown_cancelled.insert(id);
                let task = &self.tasks[&id];
                task.service_token.cancel();
                if let Some(timeout) = task.spec.shutdown.timeout {
                    let _unused = self.shutdown_deadlines.insert(id, now + timeout);
                }
            }
            return;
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

fn ordered_phases<E>(tasks: &BTreeMap<u64, RunningTask<E>>) -> Vec<ShutdownPhase> {
    let mut phases: Vec<ShutdownPhase> = tasks.values().map(|t| t.spec.shutdown.phase).collect();
    phases.sort();
    phases.dedup();
    phases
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
