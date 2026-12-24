# GNOME Wayland Support and Extension Plan

## Summary

On GNOME Wayland sessions, `clipcatd` can fail to watch clipboard changes even though the binary starts correctly. This is caused by a Wayland compositor protocol limitation, not by missing runtime libraries or a packaging issue.

This document explains the current clipboard backend mechanism in `clipcatd`, the available workaround, and a possible plan for native GNOME Shell support.

## Symptoms

On Ubuntu GNOME Wayland (for example `XDG_CURRENT_DESKTOP=ubuntu:GNOME`, `XDG_SESSION_TYPE=wayland`), `clipcatd` may log:

```text
Wayland watcher init failed (clipboard kind: ...): A required Wayland protocol (ext-data-control, or wlr-data-control version 1) is not supported by the compositor ...
```

The daemon process is running, but clipboard change monitoring does not work.

## Root Cause

`clipcatd`'s Wayland clipboard watcher is implemented with `wl-clipboard-rs`. This watcher depends on Wayland data-control protocols:

- `ext-data-control`
- `wlr-data-control`

These protocols allow a background client to observe clipboard/selection changes. GNOME's Mutter compositor does not expose these protocols in the way this backend requires, so the watcher cannot initialize on GNOME Wayland.

This is different from regular GUI applications:

- Regular GTK/Qt applications can read/write clipboard through standard Wayland clipboard APIs when they have focus or user interaction.
- A background clipboard manager needs a way to monitor clipboard changes globally. On GNOME Wayland, that requires a GNOME-specific integration path.

## Current Mechanism in `clipcatd`

### Linux backend selection

`clipcatd` selects the Linux clipboard backend in `crates/clipboard/src/default.rs`:

1. If `CLIPCAT_CLIPBOARD_BACKEND=x11`, force the X11 backend.
2. If `CLIPCAT_CLIPBOARD_BACKEND=wayland`, force the Wayland backend.
3. Otherwise, auto-detect:
   - If `WAYLAND_DISPLAY` is set, use the Wayland backend.
   - Otherwise, use the X11 backend.

### Wayland backend

- Uses `wl-clipboard-rs` watcher (`crates/clipboard/src/listener/wayland/mod.rs`).
- Requires compositor support for `ext-data-control` or `wlr-data-control`.
- Works on compositors that expose these protocols (common on wlroots-based compositors; support varies by desktop compositor).

### X11 backend

- Uses the X11/XFixes-based listener (`crates/clipboard/src/listener/x11/`).
- Works in X11 sessions.
- Can also work in GNOME Wayland sessions when XWayland is available and `DISPLAY` is set.

## Workaround (Recommended for GNOME Wayland Today)

Force the X11 backend:

```bash
export CLIPCAT_CLIPBOARD_BACKEND=x11
clipcatd
```

This is the most practical workaround on Ubuntu GNOME Wayland when XWayland is present.

### systemd user service override

If `clipcatd` is managed by `systemd --user`, add an override:

```bash
systemctl --user edit clipcat.service
```

```ini
[Service]
Environment=CLIPCAT_CLIPBOARD_BACKEND=x11
```

Then reload and restart:

```bash
systemctl --user daemon-reload
systemctl --user restart clipcat.service
```

See also: [Deployment](DEPLOYMENT.md).

### Other workarounds

- Log in to an Xorg session (for example, "Ubuntu on Xorg").
- Use a Wayland compositor/session that supports `ext-data-control` or `wlr-data-control`.

## Proposed Plan: Native GNOME Shell Support

Native GNOME support should be implemented as a bridge between a GNOME Shell extension and `clipcatd`. A standalone daemon cannot directly call GNOME Shell internal clipboard APIs.

### Why an extension is needed

- GNOME Shell clipboard/selection APIs are available inside the Shell process (GJS).
- `clipcatd` runs as a separate process and cannot safely/reliably access those internal APIs directly.
- Wayland does not provide a generic background global clipboard-monitoring API for this use case.

### High-level architecture

1. **GNOME Shell extension (watcher/bridge)**
   - Runs inside GNOME Shell.
   - Listens for clipboard (and optionally primary selection) changes using GNOME Shell APIs.
   - Sends clipboard update events to `clipcatd` through a local IPC channel.

2. **`clipcatd` GNOME bridge backend**
   - Adds a Linux backend mode for GNOME Shell integration (for example `CLIPCAT_CLIPBOARD_BACKEND=gnome` or a config option).
   - Receives clipboard events from the extension instead of watching Wayland data-control protocols.
   - Reuses existing clipcat logic for filtering, deduplication, history storage, and gRPC API.

3. **Local IPC protocol**
   - Transport options: Unix domain socket, D-Bus (session bus), or localhost gRPC.
   - Payload should include at least:
     - clipboard kind (`clipboard` / `primary`)
     - MIME type
     - clipboard data (or a safe reference)
     - timestamp/source metadata (optional)
   - The channel must be local-user only and reject unauthorized access.

### Implementation steps

1. **Define backend contract**
   - Add a new backend value (e.g. `gnome`) to `CLIPCAT_CLIPBOARD_BACKEND` parsing.
   - Document configuration and fallback behavior.

2. **Implement `clipcatd` receiver**
   - Add a new clipboard listener/backend module under `crates/clipboard` (or a dedicated bridge module) that subscribes to extension events.
   - Keep existing X11/Wayland backends unchanged.

3. **Build GNOME Shell extension**
   - Monitor clipboard changes in GNOME Shell.
   - Serialize and forward events to the local IPC endpoint.
   - Handle reconnect/retry when `clipcatd` is not running.

4. **Package and document**
   - Provide installation instructions for the extension.
   - Document supported GNOME Shell versions.
   - Document security expectations (local session only).

5. **Test matrix**
   - GNOME Wayland (Ubuntu default session)
   - GNOME Xorg session
   - X11 backend fallback (`CLIPCAT_CLIPBOARD_BACKEND=x11`)
   - Non-GNOME Wayland compositors (existing data-control path)

### Trade-offs

- **Pros**
  - Native GNOME Wayland support without requiring unsupported compositor protocols.
  - Keeps `clipcatd` as the central history/daemon component.

- **Cons**
  - Requires maintaining a GNOME Shell extension across GNOME versions.
  - More moving parts (extension + daemon + IPC protocol).
  - Higher implementation and support cost than the X11/XWayland workaround.

## Recommendation

- **Short term:** Use `CLIPCAT_CLIPBOARD_BACKEND=x11` on GNOME Wayland sessions with XWayland.
- **Long term:** Implement a GNOME Shell extension bridge backend if native GNOME Wayland support is a priority.
