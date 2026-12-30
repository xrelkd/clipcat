# Architecture and Linux Clipboard Behavior

This document explains why Clipcat uses a daemon + client architecture, how that maps to Linux clipboard behavior (X11/Wayland), and how to choose the right client for your workflow.

## The problem: Linux clipboard is not a durable history store

On Linux, "the clipboard" is usually a protocol-level selection, not a system-owned buffer that always keeps data after the source app exits.

- **X11 (ownership model):** the application that owns a selection provides its contents on request. If that application exits, the selection may be lost unless another process claims/serves the content.
- **Primary/Clipboard/Secondary are different selections:** `clipboard` is the usual Ctrl+C/Ctrl+V selection, `primary` is typically mouse selection, and `secondary` is a historical X11 selection (not supported by Clipcat on Wayland). See [X11/Wayland Selection Differences](X11_WAYLAND_SELECTIONS.md).
- **Wayland:** the model differs from X11, but behavior still depends on compositor and data-control protocol support. On some environments (for example GNOME Wayland), watcher setup may require a workaround. See [GNOME Wayland notes](GNOME_WAYLAND.md).

For a clipboard manager, this means "remember what I copied earlier" cannot be reliably implemented as a UI-only list. Something must observe changes and retain/serve clipboard data.

## Why `clipcatd` exists

`clipcatd` is the background daemon that owns the clipboard-management state:

- **Watches selections:** monitors configured selections (clipboard/primary; secondary is X11-only) and captures changes.
- **Stores history:** keeps clipboard history (text and images) with configurable limits and persistence.
- **Handles ownership-loss cases:** can preserve the last clipboard content when a selection becomes unavailable (mainly useful on X11) via `[watcher].preserve_last_content_on_unavailable`.
- **Applies capture policy:** sensitive-MIME filtering, text/image filters, capture-time plaintext transforms, and incremental deduplication before storing clips.
- **Synchronizes selections (optional):** can mirror captured content between selections using `[selection_sync]` rules.
- **Serves clients:** exposes a gRPC API over HTTP/Unix domain socket (and D-Bus integration) so multiple clients can share one history/state.

This design adds a background process, but it makes clipboard history, policy enforcement, and multi-client access consistent.

## Client roles (one daemon, multiple frontends)

Clipcat clients are thin frontends over the same daemon:

| Client         | Best for                              | Typical use                                                                            |
| -------------- | ------------------------------------- | -------------------------------------------------------------------------------------- |
| `clipcat-gui`  | Desktop/tray users, visual management | Tray quick-pick, search/preview (text/images), edit, save, convert to snippet, cleanup |
| `clipcat-menu` | Keyboard/launcher workflows           | Fast insert/remove/edit via rofi/dmenu/fuzzel/skim/builtin finder                      |
| `clipcatctl`   | Scripts and debugging                 | List/get/promote/remove/clear, watcher control, `tail -f` automation                   |
| `clipcat-clip` | Shell/editor/SSH bridge               | `copy`/`paste` in local, daemon, or SSH reverse-tunnel workflows                       |

The clients are not competing implementations of clipboard capture. They are different interfaces for the same captured history and daemon state.

## Typical workflows

- **GUI-first:** start `clipcat-gui` (autostart can launch `clipcatd` when needed), use the tray for quick actions and the manager window for search/preview/organization.
- **Keyboard-first:** run `clipcatd`, bind `clipcat-menu insert/remove` to hotkeys in your WM/desktop, and stay in the keyboard flow.
- **Mixed (common):** use `clipcat-menu` for fast pick/insert during work, then open `clipcat-gui manager` occasionally to preview images, convert clips to snippets, or clean up history.
- **Automation/remote:** use `clipcatctl` in scripts/hooks and `clipcat-clip` for Neovim/tmux/SSH clipboard bridging.

## Who this is for (and not for)

Clipcat is a good fit for:

- Linux power users who want reliable clipboard history and control over capture behavior.
- Keyboard-driven users (i3/sway/Hyprland/rofi/dmenu/fuzzel workflows).
- Users who want scriptable clipboard automation or SSH/editor clipboard bridging.
- Users who care about Linux-specific clipboard semantics (selection ownership, primary vs clipboard, sensitive content filtering).

Clipcat may be more than you need if:

- You only need a minimal, temporary clipboard picker and do not care about persistent history/policies.
- You expect a fully "it just works like Windows/macOS" clipboard model without any Linux desktop/session/compositor differences.

`clipcat-gui` + autostart lowers the entry barrier for basic use, but Clipcat's core value is still the daemon-backed, composable design.

## Trade-offs

- **Cost:** a background daemon, service/session setup, and Linux environment differences (X11/Wayland/compositor).
- **Benefit:** durable history, shared state across clients, scriptability, and explicit policy controls.

## Related docs

- [X11/Wayland Selection Differences](X11_WAYLAND_SELECTIONS.md)
- [Sensitive Clipboard Content](SENSITIVE_CONTENT.md)
- [GNOME Wayland notes](GNOME_WAYLAND.md)
- [Deployment](DEPLOYMENT.md)
- [GUI](GUI.md)
- [clipcat-clip](CLIPCAT_CLIP.md)
