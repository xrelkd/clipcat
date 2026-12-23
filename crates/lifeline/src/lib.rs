mod clock;
mod error;
mod event;
mod exit_status;
mod handle;
mod health;
mod manager;
mod service;
#[cfg(unix)]
mod signal;
#[cfg(test)]
mod tests;

#[cfg(unix)]
pub use self::signal::UnixSignal;
pub use self::{
    clock::{Clock, TokioClock},
    error::Error,
    event::LifecycleEvent,
    exit_status::ExitStatus,
    handle::Handle,
    health::{HealthReporter, HealthSnapshot, TaskSnapshot, TaskState},
    manager::{Builder, LifecycleManager},
    service::{
        ArcClock, BackoffPolicy, BoxFuture, Criticality, RestartPolicy, Service, ServiceContext,
        ServiceKind, ServiceSpec, ShutdownPhase, ShutdownSpec,
    },
};
