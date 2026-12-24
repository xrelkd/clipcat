# lifeline

A lifecycle and graceful-shutdown manager for Tokio services.

`lifeline` supervises long-running async applications that need to:

- spawn named background tasks with a reusable factory
- propagate shutdown through `tokio_util::sync::CancellationToken`
- stop endpoints before workers and sinks (`staged_shutdown`)
- trigger global shutdown from a Unix signal, a handle, or a fatal task error
- distinguish fatal, non-fatal critical, and non-critical task failures
- restart failed tasks with exponential or constant backoff
- inspect task health and subscribe to lifecycle events

The control loop is event-driven: spawn and shutdown requests arrive over
`mpsc`, while task completions and panics are collected from a `JoinSet`.
`LifecycleManager::serve` owns all runtime state, so spawn, completion, restart,
and shutdown are serialized without shared locks. The crate has no dependency
on other workspace crates.

## Shutdown tokens: `shutdown_token` vs `service_shutdown_token`

Both are `CancellationToken`s, but they differ in hierarchy and **who cancels
them**:

```text
root shutdown_token  (Handle::shutdown_token() / ctx.shutdown_token())
├── service token A  (ctx.service_shutdown_token())  ← INGRESS(0)
├── service token B  (ctx.service_shutdown_token())  ← WORKER(10)
└── service token C  (ctx.service_shutdown_token())  ← SINK(30)
```

|                       | `shutdown_token`                                                                                 | `service_shutdown_token`                                      |
| --------------------- | ------------------------------------------------------------------------------------------------ | ------------------------------------------------------------- |
| Source                | `Handle::shutdown_token()` or `ctx.shutdown_token()`                                             | `ctx.service_shutdown_token()`                                |
| Hierarchy             | Root (parent)                                                                                    | Fresh `child_token()` per spawn/restart                       |
| Cancelled by          | Classic mode: immediately on shutdown. Staged mode: only after all phases finish (or on timeout) | Staged mode: when its phase becomes the earliest active phase |
| Cancelling it affects | All child tokens                                                                                 | Only this service                                             |

Cancelling the root propagates to every child; cancelling a child does not
affect the root or sibling services.

**Rule of thumb:** in staged mode, every long-running service must observe
`ctx.service_shutdown_token()`. If a task waits on the root token instead, it
will never be woken during phased shutdown, so `serve()` will hang.

## Staged shutdown

`Builder::staged_shutdown()` enables phased shutdown and changes the builder's
type from `Builder<false>` to `Builder<true>`. That type parameter propagates
to `LifecycleManager<E, true>` and `Handle<E, true>`, where `spawn` **does not
exist** — only `spawn_spec`, whose factory receives a `ServiceContext` with a
per-service token. This makes the classic deadlock a compile error instead of a
production incident:

```rust,compile_fail
use std::convert::Infallible;
use lifeline::{ExitStatus, LifecycleManager};

let manager = LifecycleManager::<Infallible>::builder()
    .staged_shutdown()
    .build::<Infallible>();
let handle = manager.handle();
let _ = handle.spawn("worker", async { ExitStatus::Success }); // no `spawn` on staged Handle
```

Services are assigned a `ShutdownPhase` (lower values stop first):

```text
INGRESS(0)  →  WORKER(10)  →  BACKGROUND(20)  →  SINK(30)
```

The manager cancels the `service_shutdown_token` of every task in the lowest
active phase, waits for those tasks to finish, then advances to the next phase.
After all phases are done it cancels the root token and `serve()` returns.
Stopping ingress first prevents new work from arriving while workers are
draining and sinks are still available.

A `Builder::shutdown_timeout(duration)` acts as a safety net: when the deadline
is exceeded, remaining task watchers are aborted and the root token is
cancelled. Without it, a task that ignores cancellation blocks `serve()`
indefinitely.

For a tighter per-service bound, use
`ShutdownSpec::phase(...).with_timeout(duration)`. Its timer starts when that
service's `service_shutdown_token` is cancelled (in staged mode, when its phase
is reached); on expiry that task alone is aborted, so later phases can still
drain. Aborted tasks are recorded as `TaskState::Cancelled` and reported by
`serve()` as `Error::JoinTask { name, source }`. The same `Error::JoinTask` is
returned if a task panics (in which case shutdown is triggered and health state
is `TaskState::Failed`).

## Example: staged shutdown (recommended)

```rust,no_run
use std::{convert::Infallible, time::Duration};

use lifeline::{
    ExitStatus, LifecycleManager, ServiceSpec, ShutdownPhase, ShutdownSpec,
};

#[tokio::main]
async fn main() -> Result<(), lifeline::Error<Infallible>> {
    let manager = LifecycleManager::<Infallible>::builder()
        .staged_shutdown()
        .shutdown_timeout(Duration::from_secs(10))
        .build();
    let handle = manager.handle();

    let _ = handle.spawn_spec(
        ServiceSpec::new("gRPC HTTP server").shutdown(
            ShutdownSpec::phase(ShutdownPhase::INGRESS)
                .with_timeout(Duration::from_secs(5)),
        ),
        |ctx| {
            let token = ctx.service_shutdown_token(); // required in staged mode
            Box::pin(async move {
                // my::serve_grpc(token).await;
                token.cancelled().await;
                ExitStatus::Success
            })
        },
    );

    let _ = handle.spawn_spec(
        ServiceSpec::new("Clipboard worker")
            .shutdown(ShutdownSpec::phase(ShutdownPhase::WORKER)),
        |ctx| {
            let token = ctx.service_shutdown_token();
            let health = ctx.health().clone();
            Box::pin(async move {
                health.set_ready();
                token.cancelled().await;
                ExitStatus::Success
            })
        },
    );

    manager.serve().await
}
```

## Example: classic (non-staged) shutdown

When staged shutdown is not needed, `spawn` is available and the root token is
cancelled as soon as shutdown is requested:

```rust
use std::convert::Infallible;

use lifeline::{ExitStatus, LifecycleManager};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let manager = LifecycleManager::<Infallible>::new();
    let handle = manager.handle();

    let token = handle.shutdown_token();
    let _ = handle.spawn("worker", async move {
        tokio::select! {
            _ = token.cancelled() => {}
            _ = async {
                // do work
                std::future::pending::<()>().await;
            } => {}
        }
        ExitStatus::Success
    });

    // Request shutdown from another task.
    let h = manager.handle();
    let controller = h.clone();
    let _ = h.spawn("controller", async move {
        controller.shutdown();
        ExitStatus::<Infallible>::Success
    });

    manager.serve().await?;
    Ok(())
}
```

## Exit status, criticality, and restarts

Tasks return `ExitStatus<E>`:

| Status          | Effect                                                                                                                                                                                                                                                                            |
| --------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `Success`       | Task removed from the runtime; `serve()` returns once no active tasks remain                                                                                                                                                                                                      |
| `Error(e)`      | If `RestartPolicy::OnFailure` allows, the factory is called again after backoff. Otherwise the task is marked `Failed`; `Criticality::Critical` surfaces the error as `Error::Task` from `serve()`, while `NonCritical` only logs/records it. **Never** triggers global shutdown. |
| `FatalError(e)` | Immediately triggers global graceful shutdown, regardless of criticality, and is returned as `Error::FatalTask` from `serve()`.                                                                                                                                                   |

`Criticality` therefore controls **error reporting**, not shutdown. Use
`FatalError` for unrecoverable failures that must tear down the runtime, and
`Error` for recoverable ones.

Restart policies:

```rust
use std::time::Duration;
use lifeline::{BackoffPolicy, RestartPolicy, ServiceSpec};

let spec = ServiceSpec::new("flaky").restart(RestartPolicy::on_failure(
    Some(3),
    BackoffPolicy::exponential(Duration::from_millis(200), Duration::from_secs(5)),
));
// Or a fixed delay: BackoffPolicy::constant(Duration::from_millis(200))
```

For restartable services the factory must be reusable (it is called again for
each attempt), and a fresh `service_shutdown_token` is created each time.
Restarts are not scheduled once shutdown has begun.

## Observability

- `handle.health_snapshot()` / `manager.health_snapshot()` returns a
  `HealthSnapshot` containing `TaskSnapshot`s keyed by task id, with state
  (`Pending`, `Running`, `Restarting`, `Succeeded`, `Failed`, `Fatal`,
  `Cancelled`), restart count, last error, and `updated_at`.
  `HealthReporter` (via `ctx.health()`) lets services call `set_ready()`,
  `set_state()`, and `report_error()`.
  `HealthSnapshot::is_ready()` and `critical_ready()` summarize readiness.
- `handle.subscribe()` returns a `broadcast::Receiver<LifecycleEvent>` for
  `Spawned`, `StateChanged`, `RestartScheduled`, and `ShutdownRequested`.
- `LifecycleManager::serve` returns the first error (signal installation,
  `Error::FatalTask`, `Error::Task`, or `Error::JoinTask`) after all tasks exit.
  Tasks that finish after their shutdown token was cancelled — or that are
  aborted on a shutdown timeout — are reported as `TaskState::Cancelled` rather
  than `Succeeded`.

## Builder options and custom Unix signals

- `signals(...)`, `signal(...)`, `without_signals()`: configure Unix signals;
  default is `SIGINT + SIGTERM`. Listeners are installed by `serve()`.
- `shutdown_timeout(Duration)`: global shutdown deadline; aborts all remaining
  watchers on expiry.
- `staged_shutdown()`: switch to `Builder<true>` / staged mode.
- `clock(Arc<dyn Clock>)`: inject a custom clock for deterministic tests.

```rust
use std::convert::Infallible;
use lifeline::{LifecycleManager, UnixSignal};

let _manager = LifecycleManager::<Infallible>::builder()
    .signals([UnixSignal::interrupt(), UnixSignal::terminate(), UnixSignal::hangup()])
    .build::<Infallible>();
```

The `Service<E>` trait (`spec()` + `run(ctx)`) is also exported for callers
that want to describe services as types; `spawn_spec` takes a factory directly.

## Notes / common pitfalls

1. `staged_shutdown()` ⇒ always use `ctx.service_shutdown_token()`; never capture
   `handle.shutdown_token()` or `ctx.shutdown_token()` for long-running work.
2. Use `spawn_spec` for staged services; `spawn` is intentionally unavailable on
   `Handle<E, true>`.
3. Factories for restartable services must be reusable, not one-shot
   `Option::take().expect(...)` closures.
4. `spawn` / `spawn_spec` requests received after shutdown starts are ignored.
5. `serve()` returns only after every managed task exits (unless a global or
   per-service shutdown deadline aborts them). Configure
   `Builder::shutdown_timeout` and/or `ShutdownSpec::with_timeout` to avoid a
   stuck process.
6. If all managed tasks complete naturally without shutdown being requested,
   `serve()` returns `Ok(())`.
