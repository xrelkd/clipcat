# GUI (`clipcat-gui`)

`clipcat-gui` is the Linux GUI client for Clipcat. It provides:

- a **system tray** for quick access to recent clipboard history
- a **manager window** for browsing, searching, previewing, editing, and exporting clips

`clipcat-gui` is a client of `clipcatd` (the daemon). It does not replace `clipcatctl` or `clipcat-menu`.

## Quick start

If Clipcat is installed (including `clipcatd` and `clipcat-gui`):

```bash
clipcat-gui
```

This starts tray mode by default. If the local `clipcatd` gRPC endpoint is not reachable and `daemon.autostart = "if_needed"` (default), `clipcat-gui` starts a local `clipcatd` automatically and waits for it to become ready.

You can also launch **Clipcat** from your desktop application launcher (a `.desktop` entry is installed by packaged releases).

Open the manager window directly:

```bash
clipcat-gui manager
clipcat-gui manager --page clips
clipcat-gui manager --page status
clipcat-gui manager --page about
```

## Tray mode

Run tray mode explicitly:

```bash
clipcat-gui tray
clipcat-gui tray --autostart-daemon if-needed
clipcat-gui tray --autostart-daemon never
```

What tray mode does:

- Connects to the configured `clipcatd` gRPC endpoint.
- Optionally auto-starts a local `clipcatd` (`--autostart-daemon` overrides config).
- Shows recent clips in the tray menu (count: `tray.menu_length`).
- Click a clip to promote it to the current clipboard.
- Subscribes to daemon clipboard events for live updates (with reconnect/backoff).
- Can open the manager window.
- Handles `Ctrl+C` / `SIGTERM` for clean shutdown.

### Daemon lifecycle note

When `clipcat-gui` auto-starts `clipcatd`, that daemon is managed by the GUI process and is stopped when the tray exits.

If you want `clipcatd` to keep running independently (recommended for a daemon-style setup), run it with systemd or start it manually. See [Deployment](DEPLOYMENT.md).

## Manager window

The manager window has three pages:

- **Clips**: browse and manage clipboard history
- **Status**: inspect daemon connection/status details
- **About**: version and application information

### Clips page features

- Search/filter clips by text.
- Filter by type: `All`, `Text`, `Image`, `Snippets`.
- Sort by `Timestamp`, `Type`, or `Content` (ascending/descending).
- Preview selected clip (text or image preview).
- Promote selected clip to the current clipboard.
- Delete selected clip(s) (supports multi-selection).
- Save selected clip to a file ("Save As").
- Make a selected clip into a managed snippet on the daemon (**Make Snippet**).
- Edit text clips in place (including writable text snippets; image snippet editing is not supported).
- Combine selected text clips into one clip (with optional reverse order).
- Snippet clips are marked in the list/preview metadata (name, source, path, writable/read-only).
- Live refresh from daemon subscription events.
- Persistent UI state (window size, page, filter/sort preferences).

### Keyboard shortcuts

| Shortcut                                    | Action                                  |
| ------------------------------------------- | --------------------------------------- |
| `Enter`                                     | Promote selected clip                   |
| `Ctrl+scroll` / `Alt+scroll`                | Zoom image preview                      |
| `Ctrl+E` / `i`                              | Edit text clip / save & exit edit mode  |
| `Esc`                                       | Cancel edit/selection, or close manager |
| `Ctrl+W` / `q`                              | Close manager                           |
| `Ctrl+S`                                    | Save selected clip as file              |
| `Del` / `Ctrl+D` / `x`                      | Delete selected clip(s)                 |
| `Ctrl+R` / `F5`                             | Refresh clips                           |
| `Ctrl+F` / `/`                              | Focus search                            |
| `j` / `k` / `↑` / `↓` / `Ctrl+N` / `Ctrl+P` | Move selection                          |
| `Shift+J/K` / `Shift+↑/↓`                   | Extend multi-selection                  |
| `Space` / `Ctrl+Click`                      | Toggle clip selection                   |
| `Shift+Click`                               | Select range                            |
| `Ctrl+A`                                    | Select all visible clips                |
| `Ctrl+K`                                    | Combine selected text clips             |
| `PageDown` / `PageUp` / `Ctrl+U`            | Move selection by page                  |
| `g` / `G` / `Home` / `End`                  | Jump to first / last                    |
| `F1` / `?`                                  | Toggle help                             |

Notes:

- Some vim-style shortcuts are disabled while typing in text inputs.
- In edit mode, navigation/delete/promote/save shortcuts are limited to avoid conflicting with text editing.

## Configuration

`clipcat-gui` works without a config file (built-in defaults). For advanced customization, use the config commands:

```bash
clipcat-gui config path     # show resolved config path
clipcat-gui config show     # print current effective configuration
clipcat-gui config cat      # print raw configuration file
clipcat-gui config default  # print built-in default config template
clipcat-gui config check    # validate config file
clipcat-gui config init     # write default config file (use --force to overwrite)
```

Default config path:

- `$XDG_CONFIG_HOME/clipcat/clipcat-gui.toml`

### Common settings

```toml
[daemon]
# gRPC endpoint of clipcatd (Unix socket or HTTP).
#endpoint = "unix:///run/user/<uid>/clipcat/clipcatd/grpc.sock"

# Auto-start local clipcatd when not reachable.
# Supported values: "if_needed" (alias: "if-needed"), "never"
autostart = "if_needed"

# Program used to start clipcatd when autostart is enabled.
#program = "clipcatd"

# Max gRPC message size (bytes) accepted from daemon.
#grpc_max_message_size = 16777216

# Characters shown in previews.
preview_length = 80

[tray]
# Number of recent clips shown in tray menu.
menu_length = 20

[manager]
# Save dialog backend fallback order.
# Supported values: "rfd", "zenity", "kdialog", "yad"
save_dialog_backends = ["rfd", "zenity", "kdialog", "yad"]

[manager.font]
# Preferred font family names for fallback/proportional rendering.
families = []

# Extra font files to load (absolute or `~`/env-expanded paths).
paths = []

[log]
emit_journald = true
emit_stdout = false
emit_stderr = false
level = "INFO"
#file_path = "/path/to/clipcat-gui.log"
```

### When to customize

- **`daemon.autostart` / `daemon.program`**: control whether and how `clipcat-gui` starts local `clipcatd`.
- **`daemon.endpoint`**: connect to a custom socket/HTTP endpoint.
- **`manager.save_dialog_backends`**: tune "Save As" behavior for your desktop environment.
- **`manager.font`**: improve CJK/emoji/Nerd Font rendering if your system font fallback is incomplete.

## Desktop integration

- A desktop entry is installed as `clipcat-gui.desktop` (application name: **Clipcat**).
- The desktop entry launches `clipcat-gui` (tray mode).
- For Hyprland/i3 keybindings that open the manager or use `clipcat-menu`, see [README Integration section](../README.md#integration).

## Troubleshooting

- If `clipcat-gui` cannot connect to `clipcatd`, check `clipcat-gui manager --page status` and verify `daemon.endpoint`.
- If you use GNOME Wayland and clipboard watching fails, see [GNOME Wayland notes](GNOME_WAYLAND.md).
- For running `clipcatd` as a persistent user service, see [Deployment](DEPLOYMENT.md).
