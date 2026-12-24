use std::{
    convert::Infallible,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};

use tokio::time::timeout;

#[cfg(unix)]
use crate::UnixSignal;
use crate::{
    BackoffPolicy, Error, ExitStatus, HealthSnapshot, LifecycleManager, RestartPolicy, ServiceSpec,
    ShutdownPhase, ShutdownSpec, TaskState,
};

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

#[tokio::test]
async fn health_snapshot_tracks_task_states() {
    let manager = LifecycleManager::<Infallible>::builder().without_signals().build::<Infallible>();
    let handle = manager.handle();
    let token = handle.shutdown_token();
    let _unused = handle.spawn_spec(ServiceSpec::new("worker"), move |_ctx| {
        let token = token.clone();
        Box::pin(async move {
            token.cancelled().await;
            ExitStatus::Success
        })
    });

    let serve_handle = handle.clone();
    let serve = tokio::spawn(async move { manager.serve().await });

    tokio::time::sleep(Duration::from_millis(30)).await;
    let snap: HealthSnapshot = serve_handle.health_snapshot();
    let task = snap.get_by_name("worker").expect("worker snapshot");
    assert_eq!(task.state, TaskState::Running);

    serve_handle.shutdown();
    let result =
        timeout(Duration::from_secs(2), serve).await.expect("serve completes").expect("join");
    result.expect("serve ok");
}

#[tokio::test]
async fn restart_policy_restarts_failed_task() {
    let manager =
        LifecycleManager::<&'static str>::builder().without_signals().build::<&'static str>();
    let handle = manager.handle();
    let attempts = Arc::new(AtomicUsize::new(0));
    let attempts2 = Arc::clone(&attempts);

    let spec = ServiceSpec::new("flaky").restart(RestartPolicy::on_failure(
        Some(2),
        BackoffPolicy::constant(Duration::from_millis(20)),
    ));
    let _unused = handle.spawn_spec(spec, move |_ctx| {
        let attempts = Arc::clone(&attempts2);
        Box::pin(async move {
            let n = attempts.fetch_add(1, Ordering::Relaxed) + 1;
            if n < 3 { ExitStatus::Error("boom") } else { ExitStatus::Success }
        })
    });

    let result = timeout(Duration::from_secs(2), manager.serve()).await.expect("join timeout");
    assert!(result.is_ok());
    assert_eq!(attempts.load(Ordering::Relaxed), 3);
}

#[tokio::test]
async fn staged_shutdown_cancels_ingress_before_worker() {
    let manager = LifecycleManager::<Infallible>::builder()
        .without_signals()
        .staged_shutdown()
        .build::<Infallible>();
    let handle = manager.handle();
    let order: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));

    let ingress_order = Arc::clone(&order);
    let ingress_spec =
        ServiceSpec::new("grpc").shutdown(ShutdownSpec::phase(ShutdownPhase::INGRESS));
    let _unused = handle.spawn_spec(ingress_spec, move |ctx| {
        let order = Arc::clone(&ingress_order);
        Box::pin(async move {
            ctx.service_shutdown_token().cancelled().await;
            order.lock().unwrap().push("grpc".to_owned());
            ExitStatus::Success
        })
    });

    let worker_order = Arc::clone(&order);
    let worker_spec =
        ServiceSpec::new("worker").shutdown(ShutdownSpec::phase(ShutdownPhase::WORKER));
    let _unused = handle.spawn_spec(worker_spec, move |ctx| {
        let order = Arc::clone(&worker_order);
        Box::pin(async move {
            ctx.service_shutdown_token().cancelled().await;
            // wait a bit to let ingress record first
            tokio::time::sleep(Duration::from_millis(30)).await;
            order.lock().unwrap().push("worker".to_owned());
            ExitStatus::Success
        })
    });

    let h = manager.handle();
    drop(tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(20)).await;
        h.shutdown();
    }));

    timeout(Duration::from_secs(2), manager.serve()).await.expect("serve completes").expect("ok");
    let order = order.lock().unwrap().clone();
    assert_eq!(order.first().map(String::as_str), Some("grpc"));
}

#[tokio::test]
async fn shutdown_spec_timeout_aborts_stuck_task() {
    let manager = LifecycleManager::<Infallible>::builder()
        .without_signals()
        .staged_shutdown()
        .build::<Infallible>();
    let handle = manager.handle();
    let health_handle = handle.clone();
    let shutdown_handle = handle.clone();

    let _unused = handle.spawn_spec(
        ServiceSpec::new("stuck-ingress").shutdown(
            ShutdownSpec::phase(ShutdownPhase::INGRESS).with_timeout(Duration::from_millis(50)),
        ),
        |_ctx| {
            Box::pin(async {
                std::future::pending::<()>().await;
                ExitStatus::Success
            })
        },
    );
    let _unused = handle.spawn_spec(
        ServiceSpec::new("worker").shutdown(ShutdownSpec::phase(ShutdownPhase::WORKER)),
        |ctx| {
            Box::pin(async move {
                ctx.service_shutdown_token().cancelled().await;
                ExitStatus::Success
            })
        },
    );
    drop(tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(20)).await;
        shutdown_handle.shutdown();
    }));

    let err = timeout(Duration::from_secs(2), manager.serve())
        .await
        .expect("serve completes")
        .expect_err("aborted task should report a join error");
    match err {
        Error::JoinTask { name, source } => {
            assert_eq!(name, "stuck-ingress");
            assert!(source.is_cancelled());
        }
        other => panic!("unexpected error: {other:?}"),
    }

    let snapshot = health_handle.health_snapshot();
    assert_eq!(
        snapshot.get_by_name("stuck-ingress").expect("snapshot").state,
        TaskState::Cancelled
    );
    assert_eq!(snapshot.get_by_name("worker").expect("snapshot").state, TaskState::Cancelled);
}

#[tokio::test]
async fn global_shutdown_timeout_aborts_remaining_tasks() {
    let manager = LifecycleManager::<Infallible>::builder()
        .without_signals()
        .shutdown_timeout(Duration::from_millis(50))
        .build::<Infallible>();
    let handle = manager.handle();
    let health_handle = handle.clone();
    let shutdown_handle = handle.clone();

    let _unused = handle.spawn("stuck", async {
        std::future::pending::<()>().await;
        ExitStatus::Success
    });
    drop(tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(20)).await;
        shutdown_handle.shutdown();
    }));

    let err = timeout(Duration::from_secs(2), manager.serve())
        .await
        .expect("serve completes")
        .expect_err("timed-out task should report a join error");
    match err {
        Error::JoinTask { name, source } => {
            assert_eq!(name, "stuck");
            assert!(source.is_cancelled());
        }
        other => panic!("unexpected error: {other:?}"),
    }
    assert_eq!(
        health_handle.health_snapshot().get_by_name("stuck").expect("snapshot").state,
        TaskState::Cancelled
    );
}

#[tokio::test]
async fn cancelled_task_reports_cancelled_state() {
    let manager = LifecycleManager::<Infallible>::builder().without_signals().build::<Infallible>();
    let handle = manager.handle();
    let health_handle = handle.clone();
    let shutdown_handle = handle.clone();
    let token = handle.shutdown_token();

    let _unused = handle.spawn("graceful", async move {
        token.cancelled().await;
        ExitStatus::Success
    });
    drop(tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(20)).await;
        shutdown_handle.shutdown();
    }));

    timeout(Duration::from_secs(2), manager.serve())
        .await
        .expect("serve completes")
        .expect("serve succeeds");
    assert_eq!(
        health_handle.health_snapshot().get_by_name("graceful").expect("snapshot").state,
        TaskState::Cancelled
    );
}

#[tokio::test]
async fn panicking_task_reports_join_task_and_triggers_shutdown() {
    let manager = LifecycleManager::<Infallible>::builder().without_signals().build::<Infallible>();
    let handle = manager.handle();
    let health_handle = handle.clone();
    let stopped = Arc::new(AtomicBool::new(false));
    let stopped_clone = Arc::clone(&stopped);
    let token = handle.shutdown_token();

    let _unused = handle.spawn("observer", async move {
        token.cancelled().await;
        stopped_clone.store(true, Ordering::Relaxed);
        ExitStatus::Success
    });
    let _unused = handle.spawn("panicker", async { panic!("boom") });

    let err = timeout(Duration::from_secs(2), manager.serve())
        .await
        .expect("serve completes")
        .expect_err("panicking task should report a join error");
    match err {
        Error::JoinTask { name, source } => {
            assert_eq!(name, "panicker");
            assert!(!source.is_cancelled());
        }
        other => panic!("unexpected error: {other:?}"),
    }
    assert!(stopped.load(Ordering::Relaxed));
    assert_eq!(
        health_handle.health_snapshot().get_by_name("panicker").expect("snapshot").state,
        TaskState::Failed
    );
}
