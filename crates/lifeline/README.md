# lifeline

A small lifecycle and graceful-shutdown manager for Tokio services.

`lifeline` is designed for long-running async applications that need to:

- spawn named background tasks
- propagate a unified shutdown signal
- trigger global shutdown from inside a task
- distinguish fatal vs non-fatal task failures
- handle Unix signals with configurable signal sets

The main control loop is event-driven (`mpsc`), and shutdown propagation is built on `tokio_util::sync::CancellationToken`.

## Features

- **No closure-injected shutdown future**: tasks receive no special shutdown argument.
- **CancellationToken-first**: tasks observe `handle.shutdown_token()`.
- **Unified shutdown flow**: OS signal, manual shutdown, and fatal task errors follow the same path.
- **Configurable Unix signals**: default is `SIGINT + SIGTERM`; custom signal sets are supported.
- **Standalone crate**: no dependency on other workspace crates.

## Example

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
            _ = token.cancelled() => {
                // graceful shutdown
            }
            _ = async {
                // do work
            } => {}
        }
        ExitStatus::Success
    });

    // Request shutdown from another task.
    let h = manager.handle();
    let _ = h.spawn("controller", async move {
        h.shutdown();
        ExitStatus::Success
    });

    manager.serve().await?;
    Ok(())
}
```

## Custom Unix signals

```rust
use std::convert::Infallible;

use lifeline::{LifecycleManager, UnixSignal};

let _manager = LifecycleManager::<Infallible>::builder()
    .signals([UnixSignal::interrupt(), UnixSignal::terminate(), UnixSignal::hangup()])
    .build::<Infallible>();
```

## Exit status

Tasks return `ExitStatus<E>`:

- `ExitStatus::Success`: task completed normally
- `ExitStatus::Error(e)`: task failed, but other tasks may continue
- `ExitStatus::FatalError(e)`: task failed and triggers global graceful shutdown

## Notes

- `serve()` waits for shutdown and for all managed tasks to exit.
- If all managed tasks complete naturally and no shutdown was requested, `serve()` returns.
- On Unix, signal listeners are installed by `serve()`.
