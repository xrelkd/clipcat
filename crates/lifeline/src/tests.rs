
use std::{
    convert::Infallible,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use tokio::time::timeout;

#[cfg(unix)]
use super::UnixSignal;
use super::{Error, ExitStatus, LifecycleManager};

#[tokio::test]
async fn serves_and_exits_after_manual_shutdown() {
    let manager = LifecycleManager::<Infallible>::builder().without_signals().build::<Infallible>();
    let handle = manager.handle();
    let observed = Arc::new(AtomicBool::new(false));

    let token = handle.shutdown_token();
    let observed_clone = Arc::clone(&observed);
    let _unused = handle.spawn("worker", async move {
        token.cancelled().await;
        observed_clone.store(true, Ordering::Relaxed);
        ExitStatus::Success
    });

    let trigger = manager.handle();
    let trigger_for_task = trigger.clone();
    let _unused = trigger.spawn("trigger", async move {
        trigger_for_task.shutdown();
        ExitStatus::<Infallible>::Success
    });

    timeout(Duration::from_secs(2), manager.serve())
        .await
        .expect("serve should complete")
        .expect("serve should succeed");

    assert!(observed.load(Ordering::Relaxed));
}

#[tokio::test]
async fn fatal_error_triggers_shutdown() {
    let manager =
        LifecycleManager::<&'static str>::builder().without_signals().build::<&'static str>();
    let handle = manager.handle();
    let stopped = Arc::new(AtomicBool::new(false));

    let token = handle.shutdown_token();
    let stopped_clone = Arc::clone(&stopped);
    let _unused = handle.spawn("worker", async move {
        token.cancelled().await;
        stopped_clone.store(true, Ordering::Relaxed);
        ExitStatus::Success
    });

    let _unused = handle.spawn("boom", async move { ExitStatus::FatalError("boom") });

    let err = timeout(Duration::from_secs(2), manager.serve())
        .await
        .expect("serve should complete")
        .expect_err("serve should fail");

    match err {
        Error::FatalTask { name, error } => {
            assert_eq!(name, "boom");
            assert_eq!(error, "boom");
        }
        other => panic!("unexpected error: {other:?}"),
    }
    assert!(stopped.load(Ordering::Relaxed));
}

#[tokio::test]
async fn non_fatal_error_is_reported_after_tasks_complete() {
    let manager =
        LifecycleManager::<&'static str>::builder().without_signals().build::<&'static str>();
    let handle = manager.handle();

    let _unused = handle.spawn("ok", async move { ExitStatus::Success });
    let _unused = handle.spawn("warn", async move { ExitStatus::Error("warn") });
    drop(handle);

    let err = timeout(Duration::from_secs(2), manager.serve())
        .await
        .expect("serve should complete")
        .expect_err("serve should report task error");

    match err {
        Error::Task { name, error } => {
            assert_eq!(name, "warn");
            assert_eq!(error, "warn");
        }
        other => panic!("unexpected error: {other:?}"),
    }
}

#[tokio::test]
async fn task_can_spawn_more_tasks() {
    let manager = LifecycleManager::<Infallible>::builder().without_signals().build::<Infallible>();
    let handle = manager.handle();
    let seen = Arc::new(AtomicBool::new(false));

    let nested_seen = Arc::clone(&seen);
    let nested_handle = handle.clone();
    let _unused = handle.spawn("parent", async move {
        let token = nested_handle.shutdown_token();
        let _unused = nested_handle.spawn("child", async move {
            token.cancelled().await;
            nested_seen.store(true, Ordering::Relaxed);
            ExitStatus::Success
        });
        nested_handle.shutdown();
        ExitStatus::Success
    });

    timeout(Duration::from_secs(2), manager.serve())
        .await
        .expect("serve should complete")
        .expect("serve should succeed");

    assert!(seen.load(Ordering::Relaxed));
}

#[tokio::test]
async fn natural_completion_when_all_tasks_finish() {
    let manager = LifecycleManager::<Infallible>::builder().without_signals().build::<Infallible>();
    let _unused = manager.spawn("one", async { ExitStatus::Success });
    let _unused = manager.spawn("two", async { ExitStatus::Success });

    timeout(Duration::from_secs(2), manager.serve())
        .await
        .expect("serve should complete")
        .expect("serve should succeed");
}

#[cfg(unix)]
#[test]
fn builder_supports_custom_unix_signals() {
    let manager = LifecycleManager::<Infallible>::builder()
        .signals([UnixSignal::interrupt(), UnixSignal::terminate(), UnixSignal::hangup()])
        .build::<Infallible>();
    assert_eq!(manager.signals.len(), 3);

    let manager = LifecycleManager::<Infallible>::builder().without_signals().build::<Infallible>();
    assert_eq!(manager.signals.len(), 0);
}
