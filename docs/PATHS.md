# Clipcat Paths

This document describes where Clipcat stores config, runtime, cache, data, and state files.

The goal is to keep path logic centralized and predictable:

- **One source of truth** in code: `crates/base/src/paths.rs` (`clipcat_base::paths`).
- **Config stays flat** for simplicity: `~/.config/clipcat/<program>.toml`.
- **Other XDG/runtime paths are program-scoped**: `.../clipcat/<program>/...`.
- **User-configured paths win**: if a path is configured explicitly (for example `clipcatd.toml` `history_file_path`, `pid_file`, `snippet_directory`, `grpc.local_socket`), Clipcat uses the configured path.

## Layout Rules

Given XDG base directories:

- Config: `$XDG_CONFIG_HOME/clipcat/`
- Cache: `$XDG_CACHE_HOME/clipcat/<program>/`
- Data: `$XDG_DATA_HOME/clipcat/<program>/`
- State: `$XDG_STATE_HOME/clipcat/<program>/`
- Runtime: `$XDG_RUNTIME_DIR/clipcat/<program>/` (fallback: system temp dir, e.g. `/tmp/clipcat/<program>/`)

Notes:

- `clipcat` is the project name.
- `<program>` is the Clipcat program/component name (for example `clipcatd`, `clipcat-gui`).
- Runtime paths are for sockets/pid/lock files and other process-local runtime artifacts.

## Example (user: `doge`, uid: `2049`)

Assume default XDG directories:

- `XDG_CONFIG_HOME=/home/doge/.config`
- `XDG_CACHE_HOME=/home/doge/.cache`
- `XDG_DATA_HOME=/home/doge/.local/share`
- `XDG_STATE_HOME=/home/doge/.local/state`
- `XDG_RUNTIME_DIR=/run/user/2049`

### Config (flat)

| Path                                           | Purpose               |
| ---------------------------------------------- | --------------------- |
| `/home/doge/.config/clipcat/clipcatd.toml`     | `clipcatd` config     |
| `/home/doge/.config/clipcat/clipcatctl.toml`   | `clipcatctl` config   |
| `/home/doge/.config/clipcat/clipcat-menu.toml` | `clipcat-menu` config |
| `/home/doge/.config/clipcat/clipcat-gui.toml`  | `clipcat-gui` config  |

### Data / State / Cache / Runtime (program-scoped)

| Path                                                                 | Owner         | Purpose                                    |
| -------------------------------------------------------------------- | ------------- | ------------------------------------------ |
| `/home/doge/.local/share/clipcat/clipcatd/snippets/`                 | `clipcatd`    | Default managed snippets directory         |
| `/home/doge/.local/state/clipcat/clipcatd/history`                   | `clipcatd`    | Default clipboard history file             |
| `/home/doge/.cache/clipcat/clipcatd/snippet-image-cache-<hash>.json` | `clipcatd`    | Snippet image metadata cache (rebuildable) |
| `/home/doge/.cache/clipcat/clipcatd/notification-icon.png`           | `clipcatd`    | Notification icon cache file               |
| `/run/user/2049/clipcat/clipcatd/grpc.sock`                          | `clipcatd`    | Default local gRPC socket                  |
| `/run/user/2049/clipcat/clipcatd/pid`                                | `clipcatd`    | Default PID file                           |
| `/home/doge/.local/state/clipcat/clipcat-gui/manager-state.toml`     | `clipcat-gui` | GUI manager UI state                       |
| `/run/user/2049/clipcat/clipcat-gui/manager.sock`                    | `clipcat-gui` | GUI manager control socket                 |
| `/run/user/2049/clipcat/clipcat-gui/<name>.lock`                     | `clipcat-gui` | Single-instance lock (e.g. `tray.lock`)    |

## Legacy Compatibility (pre program-scoped layout)

Clipcat keeps compatibility fallbacks for older default paths. These fallbacks are only used when the relevant path is the **new default path** (not when a custom path is configured).

| Legacy path (example)                        | New path (example)                                 | Behavior                                                                                                                                                                                   |
| -------------------------------------------- | -------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `/home/doge/.cache/clipcat/clipcatd-history` | `/home/doge/.local/state/clipcat/clipcatd/history` | Read legacy if new path is missing; migrate to new path on startup (best effort). If migration fails, read legacy and warn.                                                                |
| `/run/user/2049/clipcatd.pid`                | `/run/user/2049/clipcat/clipcatd/pid`              | `clipcatd --replace` also checks legacy PID file so it can stop an old running daemon.                                                                                                     |
| `/run/user/2049/clipcat/grpc.sock`           | `/run/user/2049/clipcat/clipcatd/grpc.sock`        | Clients try legacy socket if connecting to the new default socket fails. Server removes stale legacy socket when safe; if legacy socket is still live, it is left in place with a warning. |

### Why keep fallbacks

Users may skip versions, and these paths do not carry a schema/version marker. Removing fallbacks based only on a version number is risky. Fallbacks are cheap and scoped to default paths.

## External (Not Owned by Clipcat)

| Path (example)                                                      | Source                                                                                                                                                                                                           |
| ------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `/run/user/2049/<wayland-socket>` (e.g. `/run/user/2049/wayland-0`) | Computed by `crates/clipboard/src/listener/wayland/mod.rs` from `XDG_RUNTIME_DIR` + the Wayland socket name (`WAYLAND_DISPLAY` / discovered socket). If `XDG_RUNTIME_DIR` is not set, Clipcat skips this lookup. |
