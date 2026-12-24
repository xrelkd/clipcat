use std::{borrow::Cow, fmt, pin::Pin, time::Duration};

use tokio_util::sync::CancellationToken;

use crate::{ExitStatus, clock::Clock, health::HealthReporter};

/// Kind of managed task.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ServiceKind {
    /// A long-running worker.
    #[default]
    Worker,
    /// An ingress endpoint (for example HTTP/gRPC server).
    Ingress,
    /// Background maintenance task.
    Background,
    /// A supervisor/meta task.
    Supervisor,
}

/// Whether a task's non-fatal error is surfaced by [`LifecycleManager::serve`].
///
/// Criticality does not control global shutdown: only
/// [`ExitStatus::FatalError`] triggers graceful shutdown, regardless of this
/// value.
///
/// [`LifecycleManager::serve`]: crate::LifecycleManager::serve
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Criticality {
    /// An [`ExitStatus::Error`] (when not restarted) is returned from
    /// `serve()` as [`crate::Error::Task`] after the runtime finishes shutting
    /// down.
    #[default]
    Critical,
    /// An [`ExitStatus::Error`] is logged and recorded in health, but is not
    /// returned as a `serve()` error.
    NonCritical,
}

/// Restart policy for a managed service.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum RestartPolicy {
    /// Never restart.
    #[default]
    Never,
    /// Restart when the task exits with a restartable failure.
    OnFailure {
        /// Maximum restart attempts. `None` means unlimited.
        max_restarts: Option<u32>,
        /// Backoff between restarts.
        backoff: BackoffPolicy,
    },
}

impl RestartPolicy {
    /// Creates a restart policy with exponential backoff.
    #[must_use]
    pub const fn on_failure(max_restarts: Option<u32>, backoff: BackoffPolicy) -> Self {
        Self::OnFailure { max_restarts, backoff }
    }
}

/// Backoff policy for restarts.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BackoffPolicy {
    /// Initial delay.
    pub initial: Duration,
    /// Maximum delay.
    pub max: Duration,
    /// Multiplicative factor, represented as numerator/denominator.
    factor_num: u32,
    factor_den: u32,
}

impl Default for BackoffPolicy {
    fn default() -> Self {
        Self {
            initial: Duration::from_millis(200),
            max: Duration::from_secs(5),
            factor_num: 2,
            factor_den: 1,
        }
    }
}

impl BackoffPolicy {
    /// Creates a constant backoff policy.
    #[must_use]
    pub const fn constant(delay: Duration) -> Self {
        Self { initial: delay, max: delay, factor_num: 1, factor_den: 1 }
    }

    /// Creates an exponential backoff policy.
    #[must_use]
    pub const fn exponential(initial: Duration, max: Duration) -> Self {
        Self { initial, max, factor_num: 2, factor_den: 1 }
    }

    /// Returns delay for the given restart attempt (0-based).
    #[must_use]
    pub fn delay_for(&self, attempt: u32) -> Duration {
        let mut delay = self.initial;
        for _ in 0..attempt {
            delay = delay
                .saturating_mul(self.factor_num)
                .checked_div(self.factor_den)
                .unwrap_or(self.max);
            if delay > self.max {
                return self.max;
            }
        }
        delay.min(self.max)
    }
}

/// Shutdown phase/group. Lower phases stop first.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Hash)]
pub struct ShutdownPhase(pub u8);

impl ShutdownPhase {
    /// Background maintenance/flush tasks.
    pub const BACKGROUND: Self = Self(20);
    /// Ingress endpoints (HTTP/gRPC/DBus-facing entry points).
    pub const INGRESS: Self = Self(0);
    /// Final sinks/metrics/log-adjacent tasks.
    pub const SINK: Self = Self(30);
    /// Normal workers/watchers.
    pub const WORKER: Self = Self(10);
}

impl Default for ShutdownPhase {
    fn default() -> Self { Self::WORKER }
}

/// Shutdown behavior for a service.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ShutdownSpec {
    /// Phase/group used for staged shutdown. Lower phases are cancelled first.
    pub phase: ShutdownPhase,
    /// Maximum time to wait for the service to exit after its shutdown token is
    /// cancelled. On expiry the task is aborted and reported as
    /// [`Error::JoinTask`](crate::Error::JoinTask) with
    /// [`TaskState::Cancelled`](crate::TaskState::Cancelled).
    pub timeout: Option<Duration>,
}

impl Default for ShutdownSpec {
    fn default() -> Self { Self { phase: ShutdownPhase::WORKER, timeout: None } }
}

impl ShutdownSpec {
    /// Creates a shutdown spec with a phase.
    #[must_use]
    pub const fn phase(phase: ShutdownPhase) -> Self { Self { phase, timeout: None } }

    /// Sets the per-service shutdown timeout.
    ///
    /// The timer starts when this service's shutdown token is cancelled (in
    /// staged mode, when its phase is reached). It is independent of the global
    /// `Builder::shutdown_timeout`.
    #[must_use]
    pub const fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = Some(timeout);
        self
    }
}

/// Static specification for a managed service.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ServiceSpec {
    /// Stable human-readable name.
    pub name: Cow<'static, str>,
    /// Service kind.
    pub kind: ServiceKind,
    /// Failure criticality.
    pub criticality: Criticality,
    /// Restart policy.
    pub restart: RestartPolicy,
    /// Shutdown behavior.
    pub shutdown: ShutdownSpec,
}

impl ServiceSpec {
    /// Creates a service spec with defaults.
    #[must_use]
    pub fn new(name: impl Into<Cow<'static, str>>) -> Self {
        Self {
            name: name.into(),
            kind: ServiceKind::Worker,
            criticality: Criticality::Critical,
            restart: RestartPolicy::Never,
            shutdown: ShutdownSpec::default(),
        }
    }

    /// Sets service kind.
    #[must_use]
    pub const fn kind(mut self, kind: ServiceKind) -> Self {
        self.kind = kind;
        self
    }

    /// Sets criticality.
    #[must_use]
    pub const fn criticality(mut self, criticality: Criticality) -> Self {
        self.criticality = criticality;
        self
    }

    /// Sets restart policy.
    #[must_use]
    pub const fn restart(mut self, restart: RestartPolicy) -> Self {
        self.restart = restart;
        self
    }

    /// Sets shutdown spec.
    #[must_use]
    pub const fn shutdown(mut self, shutdown: ShutdownSpec) -> Self {
        self.shutdown = shutdown;
        self
    }
}

impl fmt::Display for ServiceSpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { f.write_str(&self.name) }
}

/// Runtime context passed to a service.
#[derive(Clone)]
pub struct ServiceContext {
    shutdown_token: CancellationToken,
    service_shutdown_token: CancellationToken,
    health: HealthReporter,
    clock: ArcClock,
}

impl fmt::Debug for ServiceContext {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ServiceContext").finish_non_exhaustive()
    }
}

impl ServiceContext {
    pub(crate) fn new(
        shutdown_token: CancellationToken,
        service_shutdown_token: CancellationToken,
        health: HealthReporter,
        clock: ArcClock,
    ) -> Self {
        Self { shutdown_token, service_shutdown_token, health, clock }
    }

    /// Returns the global (root) shutdown token.
    ///
    /// In staged mode this token is only cancelled after all phases complete,
    /// so long-running services should observe
    /// [`Self::service_shutdown_token`] instead.
    #[must_use]
    pub fn shutdown_token(&self) -> CancellationToken { self.shutdown_token.clone() }

    /// Returns this service's shutdown token (phase-aware staged shutdown).
    ///
    /// In classic mode this is a child of the root token and is cancelled at
    /// the same time. In staged mode it is cancelled when this service's
    /// [`ShutdownPhase`] becomes the earliest active phase; a fresh child token
    /// is created on every spawn/restart.
    #[must_use]
    pub fn service_shutdown_token(&self) -> CancellationToken {
        self.service_shutdown_token.clone()
    }

    /// Reports readiness/health state for the current service.
    #[must_use]
    pub const fn health(&self) -> &HealthReporter { &self.health }

    /// Returns the runtime clock.
    #[must_use]
    pub fn clock(&self) -> &ArcClock { &self.clock }
}

/// Shared clock handle.
pub type ArcClock = std::sync::Arc<dyn Clock>;

/// A managed service.
pub trait Service<E>: Send + 'static {
    /// Returns the service spec.
    fn spec(&self) -> ServiceSpec;

    /// Runs the service.
    fn run(self: Box<Self>, ctx: ServiceContext) -> BoxFuture<E>;
}

/// Boxed future returned by managed tasks/services.
pub type BoxFuture<E> = Pin<Box<dyn Future<Output = ExitStatus<E>> + Send + 'static>>;

impl<E, F> Service<E> for (ServiceSpec, F)
where
    F: FnOnce(ServiceContext) -> BoxFuture<E> + Send + 'static,
{
    fn spec(&self) -> ServiceSpec { self.0.clone() }

    fn run(self: Box<Self>, ctx: ServiceContext) -> BoxFuture<E> { (self.1)(ctx) }
}
