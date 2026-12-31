# `clipcat-clip`

`clipcat-clip` is a small clipboard command that gives Clipcat one copy/paste interface for:

- local desktop sessions (X11 / Wayland)
- remote SSH sessions (via `clipcatd` gRPC endpoint, usually an SSH reverse tunnel)
- editor/shell integrations that expect an external clipboard command

It is designed to feel familiar to `xclip` / `wl-copy` / `wl-paste`, while reusing Clipcat's daemon and clipboard backends.

## Why

Without `clipcat-clip`, users often need to choose manually between:

- `xclip` / `wl-copy` / `wl-paste` for OS clipboard access
- `clipcatctl load` / `clipcatctl save` for Clipcat daemon access
- different endpoints when working over SSH (local laptop `clipcatd` vs remote machine `clipcatd`)

`clipcat-clip` auto-selects a backend and fails fast when an explicit daemon endpoint is unavailable.

## Commands

```bash
# Copy stdin to clipboard
printf 'hello\n' | clipcat-clip copy

# Copy literal text / file
clipcat-clip copy --text 'hello'
clipcat-clip copy --file ./notes.txt
clipcat-clip copy --file ./image.png --mime image/png

# Paste to stdout / file
clipcat-clip paste
clipcat-clip paste --file ./clipboard.txt
clipcat-clip paste --show-mime
clipcat-clip paste --base64

# Diagnostics
clipcat-clip doctor

# Config
clipcat-clip config path
clipcat-clip config default
clipcat-clip config show
clipcat-clip config check
clipcat-clip config init
```

Global options (common):

```text
--mode <auto|daemon|direct>
--endpoint <http://...|unix-socket-path>
--ssh-endpoint <http://...|unix-socket-path>
--selection <clipboard|primary|secondary|c|p|s>
--timeout-ms <N>
--on-unavailable <fail|fallback-direct>
--config <PATH>
```

Environment variables (CLI flags override env, env overrides config file):

```text
CLIPCAT_CLIP_CONFIG
CLIPCAT_CLIP_MODE
CLIPCAT_CLIP_ENDPOINT
CLIPCAT_CLIP_SSH_ENDPOINT
CLIPCAT_CLIP_SELECTION
CLIPCAT_CLIP_TIMEOUT_MS
CLIPCAT_CLIP_ON_UNAVAILABLE
CLIPCAT_CLIP_LOG_LEVEL
```

xclip-style compatibility arguments are also accepted:

```bash
printf 'hello\n' | clipcat-clip -i -selection clipboard
clipcat-clip -o -selection clipboard
```

## Backend Modes

`clipcat-clip` supports three modes:

- `auto` (default): choose daemon or direct based on environment and configuration.
- `daemon`: use Clipcat gRPC (`clipcatd`) only.
- `direct`: use OS clipboard directly (X11/Wayland via Clipcat clipboard backend).

### Auto selection (summary)

1. Explicit `--endpoint` / `CLIPCAT_CLIP_ENDPOINT` / config `endpoint`
   - uses daemon endpoint
   - if unavailable: `fail` by default (or `fallback-direct` when configured)
2. SSH session detected (`SSH_CONNECTION` / `SSH_TTY` / `SSH_CLIENT`)
   - prefers daemon endpoint (`ssh_endpoint`, then `endpoint`, then `http://127.0.0.1:45050`)
   - fails fast if unavailable (to avoid writing to the wrong remote clipboard silently)
3. Local desktop session (`WAYLAND_DISPLAY` / `DISPLAY`)
   - tries local `clipcatd` first
   - falls back to direct OS clipboard if local daemon is unavailable
4. No SSH / no desktop display
   - tries local `clipcatd`, otherwise fails

Use `clipcat-clip doctor` to see what was detected and which backend was resolved.

## Comparison: xclip / wl-clipboard / clipcat-clip

| Capability                                           | `xclip` (X11)                                    | `wl-copy` / `wl-paste` (Wayland)    | `clipcat-clip`                                   |
| ---------------------------------------------------- | ------------------------------------------------ | ----------------------------------- | ------------------------------------------------ |
| OS clipboard (local X11)                             | Yes                                              | No                                  | Yes (`direct`, X11)                              |
| OS clipboard (local Wayland)                         | No                                               | Yes                                 | Yes (`direct`, Wayland)                          |
| Works as one command across X11/Wayland              | No (X11 only)                                    | No (Wayland only)                   | Yes (`auto`/`direct`)                            |
| Uses Clipcat daemon/history (`clipcatd`)             | No                                               | No                                  | Yes (`daemon`)                                   |
| Remote SSH copy/paste to local `clipcatd` via tunnel | No (needs manual setup around X11/Wayland tools) | No                                  | Yes (`daemon`, recommended pattern)              |
| Auto mode (local/SSH/daemon/direct decision)         | No                                               | No                                  | Yes                                              |
| Fails fast on unavailable explicit daemon endpoint   | N/A                                              | N/A                                 | Yes (configurable)                               |
| Clipboard selection (`clipboard`/`primary`)          | Yes                                              | Primary is separate tool/flag model | Yes (`--selection`)                              |
| Familiar CLI style                                   | `-i/-o/-selection`                               | different flags                     | Supports subcommands and xclip-style compat args |

### When to use which

- Use `xclip` / `wl-clipboard` when you only need native OS clipboard access on one display server.
- Use `clipcat-clip` when you want one command that also works with Clipcat daemon history and SSH tunnel workflows.
- Use `clipcatctl` when you need Clipcat management commands (`list`, `promote`, `edit`, `clear`, watcher control, etc.).

## SSH Workflow (Recommended)

Use an SSH reverse tunnel so the remote machine can reach your **local** machine's `clipcatd`.

This avoids exposing `clipcatd` to the network and keeps the trust boundary at SSH.

### 1. Forward a dedicated remote port

Do **not** forward remote `127.0.0.1:45045` if the remote machine may also run its own `clipcatd` on `45045`.
Use a dedicated port, for example `45050`:

```sshconfig
Host my-remote
  HostName remote.example.com
  User alice
  RemoteForward 127.0.0.1:45050 127.0.0.1:45045
  ExitOnForwardFailure no
```

If local `clipcatd` listens on a Unix socket only, OpenSSH can forward to a socket path:

```sshconfig
RemoteForward 127.0.0.1:45050 /run/user/1000/clipcat/clipcatd/grpc.sock
```

### 2. Set remote environment (recommended)

On the remote machine (`~/.zshenv` / `~/.profile` / shell startup):

```bash
if [ -n "${SSH_CONNECTION:-}" ] || [ -n "${SSH_TTY:-}" ] || [ -n "${SSH_CLIENT:-}" ]; then
  export CLIPCAT_CLIP_ENDPOINT="http://127.0.0.1:45050"
  # Optional compatibility for existing clipcatctl-based scripts:
  export CLIPCATCTL_SERVER_ENDPOINT="http://127.0.0.1:45050"
fi
```

### 3. Test

On remote:

```bash
printf 'from-remote\n' | clipcat-clip copy
clipcat-clip paste
clipcat-clip doctor
```

On local machine, paste in a GUI app or run `clipcatctl get`/`clipcatctl list`.

## Neovim Integration

Use `clipcat-clip` as Neovim's clipboard provider so normal `y`/`d`/`p` workflows work.

```lua
vim.opt.clipboard = "unnamedplus"

vim.g.clipboard = {
  name = "clipcat-clip",
  copy = {
    ["+"] = { "clipcat-clip", "copy", "--selection", "clipboard" },
    ["*"] = { "clipcat-clip", "copy", "--selection", "primary" },
  },
  paste = {
    ["+"] = { "clipcat-clip", "paste", "--selection", "clipboard" },
    ["*"] = { "clipcat-clip", "paste", "--selection", "primary" },
  },
  cache_enabled = 0,
}
```

Notes:

- `cache_enabled = 0` avoids stale reads.
- `clipcat-clip` is designed to fail fast when a daemon endpoint is unavailable, so editor operations do not hang.

## tmux / Shell Tips

- If you use tmux, environment variables are captured when the tmux session is created. After changing SSH/env config, update tmux env or restart the pane/session.
- In scripts, prefer explicit flags for clarity:

```bash
printf '%s' "$TOKEN" | clipcat-clip --mode daemon --endpoint http://127.0.0.1:45050 copy
```

## Troubleshooting

### "It copied/pasted on the remote machine, not my local laptop"

This can happen when `clipcat-clip` resolves to a remote local backend instead of your SSH tunnel.

Common causes:

- You are in a remote desktop session (no `SSH_CONNECTION`), not an SSH session.
- `CLIPCAT_CLIP_ENDPOINT` / tunnel env vars are missing inside tmux/shell.
- Auto mode found a local `clipcatd` or local desktop clipboard on the remote machine.

What to do:

```bash
clipcat-clip doctor
```

Check:

- `ssh_session`: is it actually `true`?
- `resolved_backend` / `resolved_endpoint`: where did it go?
- `endpoint` / `ssh_endpoint`: did your config/env load?

If you need to target your laptop's `clipcatd` from a remote SSH shell, use an explicit tunnel endpoint:

```bash
clipcat-clip --mode daemon --endpoint http://127.0.0.1:45050 doctor
printf 'hello-local\n' | clipcat-clip --mode daemon --endpoint http://127.0.0.1:45050 copy
```

### "Remote desktop + tmux + nvim: I want to copy to my local laptop clipboard"

This is possible only if there is a reachable path from that remote session to your laptop's `clipcatd` (typically an SSH reverse tunnel).
A plain remote desktop session is not the same as an SSH session.

Checklist:

1. Create an SSH connection with reverse forward (`127.0.0.1:45050 -> local clipcatd:45045`).
2. Inside the remote tmux session, export `CLIPCAT_CLIP_ENDPOINT=http://127.0.0.1:45050` (or restart tmux after updating shell env).
3. Verify with `clipcat-clip doctor` and a manual `copy`/`paste` test.
4. In Neovim, ensure `clipboard` provider uses `clipcat-clip` (and restart Neovim if needed).

If you are not connected via SSH and no tunnel exists, `clipcat-clip` cannot magically reach your laptop's local `clipcatd`.
In that case, use the remote machine's own clipboard/daemon (local workflow) or create an SSH tunnel.

### "It hangs in Neovim"

- Run `clipcat-clip doctor`.
- Check `timeout_ms` (default is small).
- Confirm the endpoint is reachable (`nc -z 127.0.0.1 45050` or a manual `clipcat-clip --mode daemon ... paste`).
- Avoid pointing SSH sessions at a non-forwarded default remote port.

### "SSH tunnel exists but doesn't work"

- If using `ControlMaster`, old master connections may not have the new forward.
  Reconnect, or run `ssh -O exit <host>` then reconnect.
- Confirm the forward is on loopback only and the port is not already used on remote.
- Verify local `clipcatd` is listening on the forwarded target.

## Security Notes

- Prefer SSH reverse tunnels over exposing gRPC to LAN/WAN.
- Bind forwards to `127.0.0.1`.
- `clipcatd` gRPC supports auth tokens but not TLS; SSH is the recommended transport boundary.
