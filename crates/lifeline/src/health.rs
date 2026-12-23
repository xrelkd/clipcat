use std::{
    borrow::Cow,
    collections::BTreeMap,
    fmt,
    sync::{Arc, Mutex},
    time::SystemTime,
};

use crate::service::{Criticality, RestartPolicy, ServiceKind, ShutdownPhase};

/// Lifecycle state of a managed task.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TaskState {
    /// Registered but not started yet.
    Pending,
    /// Currently running.
    Running,
    /// Restart is scheduled.
    Restarting,
    /// Exited successfully.
    Succeeded,
    /// Exited with a non-fatal error.
    Failed,
    /// Exited with a fatal error.
    Fatal,
    /// Reserved for cancellation reporting. Currently tasks cancelled by
    /// shutdown report [`Self::Succeeded`] when they return
    /// [`crate::ExitStatus::Success`].
    Cancelled,
}

impl TaskState {
    /// Returns whether the task is alive/running or scheduled to run.
    #[must_use]
    pub const fn is_active(self) -> bool {
        matches!(self, Self::Pending | Self::Running | Self::Restarting)
    }

    /// Returns whether the state is considered ready.
    #[must_use]
    pub const fn is_ready(self) -> bool { matches!(self, Self::Running) }
}

impl fmt::Display for TaskState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self {
            Self::Pending => "pending",
            Self::Running => "running",
            Self::Restarting => "restarting",
            Self::Succeeded => "succeeded",
            Self::Failed => "failed",
            Self::Fatal => "fatal",
            Self::Cancelled => "cancelled",
        };
        f.write_str(s)
    }
}

/// Snapshot of one managed task.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TaskSnapshot {
    /// Stable runtime task id.
    pub id: u64,
    /// Task name.
    pub name: Cow<'static, str>,
    /// Service kind.
    pub kind: ServiceKind,
    /// Criticality.
    pub criticality: Criticality,
    /// Restart policy.
    pub restart_policy: RestartPolicy,
    /// Shutdown phase.
    pub shutdown_phase: ShutdownPhase,
    /// Current state.
    pub state: TaskState,
    /// Number of completed runs that ended in failure/restart.
    pub restart_count: u32,
    /// Last error message, if any.
    pub last_error: Option<String>,
    /// Last state transition time.
    pub updated_at: SystemTime,
}

impl TaskSnapshot {
    /// Returns readiness for this task.
    #[must_use]
    pub const fn is_ready(&self) -> bool { self.state.is_ready() }
}

/// Readiness summary for the whole runtime.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct HealthSnapshot {
    /// Per-task snapshots keyed by task id.
    pub tasks: BTreeMap<u64, TaskSnapshot>,
}

impl HealthSnapshot {
    /// Returns `true` when all registered tasks are ready.
    #[must_use]
    pub fn is_ready(&self) -> bool {
        !self.tasks.is_empty() && self.tasks.values().all(TaskSnapshot::is_ready)
    }

    /// Returns `true` when all critical tasks are ready.
    #[must_use]
    pub fn critical_ready(&self) -> bool {
        self.tasks
            .values()
            .filter(|t| t.criticality == Criticality::Critical)
            .all(TaskSnapshot::is_ready)
    }

    /// Returns a task by name (first match).
    #[must_use]
    pub fn get_by_name(&self, name: &str) -> Option<&TaskSnapshot> {
        self.tasks.values().find(|t| t.name == name)
    }
}

#[derive(Debug, Default)]
pub struct HealthRegistry {
    inner: Mutex<HealthSnapshot>,
}

impl HealthRegistry {
    pub(crate) fn insert(&self, snapshot: TaskSnapshot) {
        let mut guard = self.inner.lock().expect("health registry poisoned");
        drop(guard.tasks.insert(snapshot.id, snapshot));
    }

    pub(crate) fn update<F>(&self, id: u64, f: F)
    where
        F: FnOnce(&mut TaskSnapshot),
    {
        let mut guard = self.inner.lock().expect("health registry poisoned");
        if let Some(task) = guard.tasks.get_mut(&id) {
            f(task);
        }
    }

    pub(crate) fn snapshot(&self) -> HealthSnapshot {
        self.inner.lock().expect("health registry poisoned").clone()
    }
}

/// Handle used by services to report health/readiness.
#[derive(Clone, Debug)]
pub struct HealthReporter {
    id: u64,
    registry: Arc<HealthRegistry>,
}

impl HealthReporter {
    pub(crate) const fn new(id: u64, registry: Arc<HealthRegistry>) -> Self {
        Self { id, registry }
    }

    /// Marks the current task as running/ready.
    pub fn set_ready(&self) { self.set_state(TaskState::Running); }

    /// Reports an arbitrary state.
    pub fn set_state(&self, state: TaskState) {
        self.registry.update(self.id, |task| {
            task.state = state;
            task.updated_at = SystemTime::now();
        });
    }

    /// Reports last error message without changing state.
    pub fn report_error(&self, error: impl Into<String>) {
        let error = error.into();
        self.registry.update(self.id, |task| {
            task.last_error = Some(error);
            task.updated_at = SystemTime::now();
        });
    }
}
