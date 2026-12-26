# X11/Wayland Selection Differences

Clipcat watches clipboard selections, but X11 and Wayland expose different capabilities.

## Selection types

| Selection   | Meaning                                                                | Notes                            |
| ----------- | ---------------------------------------------------------------------- | -------------------------------- |
| `Clipboard` | Standard clipboard (`Ctrl+C` / `Ctrl+V`)                               | Supported on X11 and Wayland     |
| `Primary`   | Primary selection (usually mouse-highlighted text; middle-click paste) | Supported on X11 and Wayland     |
| `Secondary` | Historical X11 selection                                               | X11 only; unsupported on Wayland |

## Wayland limitations

- Wayland watcher support depends on compositor data-control protocol support.
- On GNOME Wayland, the watcher may fail to start because Mutter does not expose the required data-control protocols. See [GNOME Wayland notes](GNOME_WAYLAND.md).
- `secondary` selection is not supported by Clipcat's Wayland backend and is skipped.

## Selection synchronization

Selection synchronization is configurable in `clipcatd`:

```toml
[selection_sync]
clipboard = ["primary", "secondary"]
primary   = ["clipboard", "secondary"]
secondary = ["clipboard", "primary"]
```

- When set, `[selection_sync]` takes precedence over legacy `synchronize_selection_with_clipboard`.
- If synchronization targets include both `clipboard` and `primary`, copying into one selection can update the other by design.
- Remove targets you do not want mirrored. For example, to keep selections independent, set empty lists or disable the legacy toggle.

## X11 app exit behavior

On X11, some applications lose clipboard ownership when they exit, which can make the last copied content unavailable. To mitigate this, enable:

```toml
[watcher]
preserve_last_content_on_unavailable = true
```

This is disabled by default (`false`) and is most relevant to X11 ownership-loss cases.
