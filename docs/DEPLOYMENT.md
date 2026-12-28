# Deployment

This document describes how to run `clipcatd` as a long-running service.

## systemd user service

Put the following snippet in `$XDG_CONFIG_HOME/systemd/user/clipcat.service`:

```ini
[Unit]
Description=Clipcat Daemon
After=graphical-session.target
PartOf=graphical-session.target

[Service]
# NOTE: We assume that your `clipcatd` is located at `/usr/bin/clipcatd`.
ExecStart=/usr/bin/clipcatd --no-daemon --replace
Restart=on-failure
Type=simple

[Install]
WantedBy=graphical-session.target
```

> [!NOTE]
> Starting from `v0.31.0`, `clipcatd` automatically removes a stale local gRPC socket left by an unclean shutdown. Manual `rm -f` cleanup in `ExecStartPre` is no longer needed.

Enable and start `clipcat` with the following commands:

```bash
systemctl --user daemon-reload
systemctl --user enable clipcat.service
systemctl --user start clipcat.service
systemctl --user status clipcat.service
```

## Notes

- `clipcat-gui` can auto-start a local `clipcatd` when `daemon.autostart = "if_needed"` (default). When started by `clipcat-gui`, the daemon is managed by the GUI process and stops when the tray exits.
- If you want `clipcatd` to keep running independently of `clipcat-gui` (recommended for a daemon-style setup), use the systemd user service above.
