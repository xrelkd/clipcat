<p align="center">
  <img src="assets/logo/clipcat.png" alt="Clipcat logo" width="160" />
</p>

<h1 align="center">Clipcat</h1>

<p align="center">
    A clipboard manager written in
    <a href="https://www.rust-lang.org/" target="_blank">Rust Programming Language</a>.
</p>

<p align="center">
    <a href="https://github.com/xrelkd/clipcat/releases"><img src="https://img.shields.io/github/v/release/xrelkd/clipcat.svg"></a>
    <a href="https://deps.rs/repo/github/xrelkd/clipcat"><img src="https://deps.rs/repo/github/xrelkd/clipcat/status.svg"></a>
    <a href="https://github.com/xrelkd/clipcat/actions?query=workflow%3ARust"><img src="https://github.com/xrelkd/clipcat/workflows/Rust/badge.svg"></a>
    <a href="https://github.com/xrelkd/clipcat/actions?query=workflow%3ARelease"><img src="https://github.com/xrelkd/clipcat/workflows/Release/badge.svg"></a>
    <a href="https://github.com/xrelkd/clipcat/blob/main/LICENSE"><img alt="GitHub License" src="https://img.shields.io/github/license/xrelkd/clipcat"></a>
</p>

**[Features](#features) | [Quick Start](#quick-start) | [Installation](#installation) | [Why a background daemon?](#why-a-background-daemon) | [Usage](#usage) | [Configuration](#configuration) | [Advanced Highlights](#advanced-highlights) | [Contributing](#contributing)**

<details>
<summary>Table of contents</summary>

- [Screenshots and Demonstration](#screenshots-and-demonstration)
- [Features](#features)
- [Quick Start](#quick-start)
- [Installation](#installation)
- [Why a background daemon?](#why-a-background-daemon)
- [GUI (clipcat-gui)](#gui-clipcat-gui)
- [Clipboard bridge (clipcat-clip)](#clipboard-bridge-clipcat-clip)
- [Usage](#usage)
- [Integration](#integration)
- [Command Line Interface](#command-line-interface)
- [Configuration](#configuration)
- [Advanced Highlights](#advanced-highlights)
- [Architecture](#architecture)
- [Troubleshooting](#troubleshooting)
- [Contributing](#contributing)
- [License](#license)

</details>

## Screenshots and Demonstration

- Use [clipcat-gui manager](#gui-clipcat-gui) to select a clip

  ![Screenshot of clipcat-gui manager window](docs/_static/screenshot-clipcat-gui.png)

- Use [clipcat-gui tray](#gui-clipcat-gui) to select a clip

  ![Screenshot of clipcat-gui tray menu](docs/_static/screenshot-clipcat-gui-tray.png)

- Demonstration with [Rofi](https://github.com/davatorium/rofi)

  <https://github.com/xrelkd/clipcat/assets/46590321/606a6a3a-6d7d-49d1-98c7-988e3d72df30>

- Use [Rofi](https://github.com/davatorium/rofi) to select clip

  ![screenshot finder rofi](docs/_static/screenshot-finder-rofi.png)

- Use [dmenu](https://tools.suckless.org/dmenu/) to select clip

  ![screenshot finder dmenu](docs/_static/screenshot-finder-dmenu.png)

- Use [skim](https://github.com/lotabout/skim) to select clip

  ![screenshot finder skim](docs/_static/screenshot-finder-skim.png)

## Features

- [x] Clipboard history for plaintext and images, with persistent storage
- [x] Multi-client workflow:
  - `clipcatd`: daemon (clipboard watcher + history + gRPC server)
  - `clipcatctl`: CLI client for query/control
  - `clipcat-menu`: launcher/finder integration (rofi/dmenu/skim/...)
  - `clipcat-gui`: Linux tray + clipboard manager window
  - `clipcat-clip`: clipboard bridge command for local/SSH/editor workflows
- [x] Linux clipboard support for X11 and Wayland selections
- [x] gRPC API over HTTP and Unix domain socket, plus D-Bus integration
- [x] Snippets, filtering, and configurable capture-time plaintext transforms
- [x] SSH-friendly clipboard bridge (`clipcat-clip`) for local/remote workflows (auto daemon/direct selection, xclip-style args)
- [ ] Support for `macOS` (not supported since `0.31.0`; Linux is the supported platform)

> **macOS status:** Starting from `0.31.0`, macOS is no longer supported. Clipcat is developed and tested on Linux.
> Existing macOS-related code may remain temporarily, but macOS is not a CI or release gate.

## Quick Start

### For GUI users (recommended)

If you installed Clipcat from a package or release (which includes `clipcatd` and `clipcat-gui`):

1. Launch **Clipcat** from your application launcher (a desktop entry is installed), or run:

   ```bash
   clipcat-gui
   ```

2. `clipcat-gui` starts in tray mode. By default, it auto-starts a local `clipcatd` when the daemon is not reachable (`daemon.autostart = "if_needed"`).

3. Click the tray icon, or open the manager window directly:

   ```bash
   clipcat-gui manager
   ```

No configuration file is required for the default setup.

> [!NOTE]
> When `clipcat-gui` auto-starts `clipcatd`, the daemon is managed by the GUI process and stops when the tray exits.
> If you want `clipcatd` to keep running independently (for example, across GUI restarts or via login session management), run `clipcatd` as a user service. See [Deployment](docs/DEPLOYMENT.md).

Next: see [GUI (clipcat-gui)](#gui-clipcat-gui) for features/shortcuts, or [docs/GUI.md](docs/GUI.md) for the full GUI reference.

### For CLI / `clipcat-menu` users (rofi/dmenu workflow)

Prefer the terminal or a launcher like rofi/dmenu? This workflow is fully supported:

```bash
clipcatd                 # start daemon
clipcatctl list          # inspect history
clipcat-menu insert      # pick a clip via rofi/dmenu/skim/fzf/fuzzel/...
clipcat-menu remove
```

If you already use `clipcat-menu` with rofi/dmenu keybindings, your setup keeps working as before.
`clipcat-gui` is an additional client, not a replacement.

Next: see [Usage](#usage) for the detailed CLI workflow, [Command Line Interface](#command-line-interface) for commands, and [Configuration](#configuration) for advanced settings.

## Installation

`Clipcat` can be installed using various package managers on Linux.

Pre-built binaries can also be downloaded from the [GitHub releases page](https://github.com/xrelkd/clipcat/releases).

Detailed instructions for installing `Clipcat` can be found [here](docs/INSTALL.md).

## Why a background daemon?

- **Linux clipboard ownership is fragile**: on X11, clipboard/selection content is usually provided by the source application. When that app exits, the content can disappear unless another program takes ownership. Wayland behavior differs by compositor/protocol, but clipboard lifetime is still not a durable "system history" by default.
- **`clipcatd` is the watcher and owner**: it watches clipboard/primary selections, records history (text/images), can preserve the last content on owner loss, applies capture policies (filters, sensitive-MIME checks, transforms, deduplication, sync rules), and serves clients over gRPC (HTTP/Unix socket).
- **Clients stay focused**: `clipcatctl` (CLI/scripts), `clipcat-menu` (launcher workflow), `clipcat-gui` (tray/manager), and `clipcat-clip` (local/SSH/editor bridge) use the same daemon instead of each reimplementing clipboard capture.
- **Best fit**: Linux power users, keyboard-driven workflows, and scriptable/remote clipboard setups. `clipcat-gui` + autostart lowers the entry barrier for basic use, while `clipcat-menu` remains the fast keyboard path; both can share the same daemon.

Details and trade-offs: [Architecture & Linux clipboard behavior](docs/ARCHITECTURE.md).

## GUI (clipcat-gui)

`clipcat-gui` is a Linux GUI client (tray + manager window). It is designed to work out of the box with a local `clipcatd`.

**What you can do with it:**

- Launch from desktop app launcher (installed `.desktop` entry) or run `clipcat-gui`.
- Auto-start local `clipcatd` when needed (`daemon.autostart = "if_needed"` by default).
- Use the **tray menu** to quickly promote recent clips.
- Use the **manager window** to search/filter/sort clips, preview text/images, promote, delete, save as file, edit text clips, make clips into managed snippets, and combine selected text clips.
- View **Status/About** pages (daemon version, watcher state, endpoint, config path).
- Customize behavior via `clipcat-gui config ...` (save dialog backends, fonts, preview length, tray menu length, endpoint/autostart, logging).

```bash
clipcat-gui                      # tray mode (default)
clipcat-gui tray --autostart-daemon if-needed
clipcat-gui manager              # open manager window
clipcat-gui manager --page status
clipcat-gui config check
```

For full GUI usage, keyboard shortcuts, and configuration reference, see [docs/GUI.md](docs/GUI.md).

## Clipboard bridge (clipcat-clip)

`clipcat-clip` is a lightweight clipboard command for shell/editor workflows.
It provides one interface for:

- local desktop clipboard access (X11/Wayland, `direct` mode)
- Clipcat daemon access (`daemon` mode, gRPC)
- SSH workflows via reverse tunnel to your local `clipcatd`

```bash
# Copy / paste
printf 'hello\n' | clipcat-clip copy
clipcat-clip paste

# xclip-style compatibility / short selection names (c|p|s)
printf 'hello\n' | clipcat-clip -i -selection c
clipcat-clip -o -selection clipboard

# Binary/file copy (MIME inferred when omitted; can be set explicitly)
clipcat-clip copy --file ./image.png --mime image/png

# Paste helpers
clipcat-clip paste --show-mime
clipcat-clip paste --base64

# Diagnostics / config
clipcat-clip doctor
clipcat-clip config path
```

Environment variables are supported for common settings (for example `CLIPCAT_CLIP_ENDPOINT`, `CLIPCAT_CLIP_MODE`, `CLIPCAT_CLIP_SELECTION`, `CLIPCAT_CLIP_TIMEOUT_MS`).

For SSH setup, Neovim/tmux integration, xclip/wl-clipboard comparison, and troubleshooting (including remote desktop + tmux + nvim cases), see [docs/CLIPCAT_CLIP.md](docs/CLIPCAT_CLIP.md).

## Usage

> [!NOTE]
> Configuration is optional. Clipcat works with built-in defaults. To inspect or customize settings, see [Configuration](#configuration).

1. Start `clipcatd` for watching clipboard events.

```bash
# Show the usage. Please read the usage before doing any other operations.
clipcatd help

# Start and daemonize clipcatd. It will run in the background.
# You can use `pkill clipcatd` to stop it; a `SIGTERM` signal will be sent to clipcatd.
clipcatd

# Alternatively, you can start clipcatd but keep it in the foreground.
# You can press `Ctrl+C` in your terminal to stop it; a `SIGINT` signal will be sent to clipcatd.
clipcatd --no-daemon
```

2. Copy arbitrary text or images from other processes using your mouse or keyboard.

3. You can run the following commands with `clipcatctl` or `clipcat-menu`:

| Command                   | Comment                                                            |
| ------------------------- | ------------------------------------------------------------------ |
| `clipcatctl list`         | List cached clipboard history                                      |
| `clipcatctl tail [-f]`    | Print the most recent entries (default 10); `-f` streams new clips |
| `clipcatctl promote <id>` | Insert cached clip with `<id>` into the X11 clipboard              |
| `clipcatctl remove [ids]` | Remove cached clips with `[ids]` from the server                   |
| `clipcatctl clear`        | Clear cached clipboard history                                     |

| Command               | Comment                                     |
| --------------------- | ------------------------------------------- |
| `clipcat-menu insert` | Insert a cached clip into the X11 clipboard |
| `clipcat-menu remove` | Remove cached clips from the server         |
| `clipcat-menu edit`   | Edit a cached clip with `$EDITOR`           |

The following finders are supported by `clipcat-menu`:

- Built-in finder (integrating with the crate [skim](https://github.com/lotabout/skim))
- [skim](https://github.com/lotabout/skim)
- [fzf](https://github.com/junegunn/fzf)
- [rofi](https://github.com/davatorium/rofi)
- [dmenu](https://tools.suckless.org/dmenu/)
- [fuzzel](https://codeberg.org/dnkl/fuzzel)

4. (Linux-only) Start `clipcat-gui`:

```bash
# Start system tray (default)
clipcat-gui

# Start tray and auto-start clipcatd when it is not reachable (recommended for desktop autostart)
clipcat-gui tray --autostart-daemon if-needed

# Open clipboard manager window
clipcat-gui manager

# Open manager on a specific page
clipcat-gui manager --page status
```

> [!TIP]
> `--autostart-daemon <MODE>` controls whether `clipcat-gui tray` starts `clipcatd` automatically when the configured gRPC endpoint is unreachable.
> Supported values: `if-needed` (auto-start when needed) and `never` (do not auto-start). The default is `if-needed`.

## Integration

**Neovim**: use `clipcat-clip` as Neovim's clipboard provider so normal yank/paste works with Clipcat. See [docs/CLIPCAT_CLIP.md](docs/CLIPCAT_CLIP.md#neovim-integration).

**SSH remote host**: use `clipcat-clip` with an SSH reverse tunnel to copy/paste between a remote host shell/editor and your local `clipcatd`. See [docs/CLIPCAT_CLIP.md](docs/CLIPCAT_CLIP.md#ssh-workflow-recommended).

<details>
    <summary>Integrating with <a href="https://www.zsh.org/" target="_blank">Zsh</a></summary>

For `zsh` users, it is useful to integrate `clipcat` with `zsh`.

Add the following commands to your `zsh` configuration file (`~/.zshrc`):

```bash
if type clipcat-menu >/dev/null 2>&1; then
    alias clipedit=' clipcat-menu --finder=builtin edit'
    alias clipdel=' clipcat-menu --finder=builtin remove'

    bindkey -s '^\' "^Q clipcat-menu --finder=builtin insert ^J"
    bindkey -s '^]' "^Q clipcat-menu --finder=builtin remove ^J"
fi
```

</details>

<details>
    <summary>Integrating with <a href="https://hypr.land/" target="_blank">Hyprland</a></summary>

For `Hyprland` (Lua config, 0.57+) users, add the following keybindings to your `~/.config/hypr/hyprland.lua`:

```lua
local mainMod = "SUPER"

hl.bind(mainMod .. " + O", hl.dsp.exec_cmd("clipcat-gui manager"))
hl.bind(mainMod .. " + P", hl.dsp.exec_cmd("clipcat-menu insert"))
hl.bind(mainMod .. " + I", hl.dsp.exec_cmd("clipcat-menu remove"))
```

See the [Hyprland official documentation (Binds)](https://wiki.hypr.land/configuring/core/binds/) for more details.

> [!Note]
> `clipcat-gui manager` opens the clipboard manager window. You can use `rofi`, `dmenu` or `fuzzel` as the finder for `clipcat-menu`.

</details>

<details>
    <summary>Integrating with <a href="https://i3wm.org/" target="_blank">i3 Window Manager</a></summary>

For `i3` window manager users, add the following options to your `i3` configuration file (`$XDG_CONFIG_HOME/i3/config`):

```text
exec_always --no-startup-id clipcatd

set $clipboard-manager clipcat-gui manager
set $launcher-clipboard-insert  clipcat-menu insert
set $launcher-clipboard-remove  clipcat-menu remove

bindsym $mod+o exec $clipboard-manager
bindsym $mod+p exec $launcher-clipboard-insert
bindsym $mod+i exec $launcher-clipboard-remove
```

See the [i3 User's Guide (Keybindings)](https://i3wm.org/docs/userguide.html#keybindings) for more details.

> [!Note] You can use `rofi`, `dmenu` or `fuzzel` as the default finder.

</details>

<details>
    <summary>Integrating with <a href="http://leftwm.org/" target="_blank">LeftWM</a></summary>

For `LeftWM` users, add the following keybindings to your `LeftWM` configuration file (`$XDG_CONFIG_HOME/leftwm/config.ron`):

```ron
(
    /* other configurations */
    keybind: [
        (command: Execute, value: "clipcat-gui manager", modifier: ["modkey"], key: "o"),
        (command: Execute, value: "clipcat-menu insert",  modifier: ["modkey"], key: "p"),
        (command: Execute, value: "clipcat-menu remove",  modifier: ["modkey"], key: "i"),
        /* other configurations */
    ],
    /* other configurations */
)
```

See the [LeftWM Wiki (Config)](https://github.com/leftwm/leftwm/wiki/Config) for more details.

> [!Note] You can use `rofi`, `dmenu` or `fuzzel` as the default finder.

Add the following commands to your `$XDG_CONFIG_HOME/leftwm/themes/current/up`:

```bash
# other configurations

# Start clipcatd
clipcatd

# other configurations
```

Add the following commands to your `$XDG_CONFIG_HOME/leftwm/themes/current/down`:

```bash
# other configurations

# Terminate clipcatd
pkill clipcatd

# other configurations
```

</details>

<details>
    <summary>Auto-paste after selection with <code>clipcat-menu</code></summary>

`clipcat-menu` can optionally run an external command after a clip is inserted (`[after_insert]` in `clipcat-menu.toml`). Clipcat does not simulate key presses itself; it only executes the configured program.

Common tools:

| Environment | Tool      | Official link                             | Example `program` / `args`                                              |
| ----------- | --------- | ----------------------------------------- | ----------------------------------------------------------------------- |
| X11         | `xdotool` | <https://github.com/jordansissel/xdotool> | `program = "xdotool"`, `args = ["key", "--clearmodifiers", "ctrl+v"]`   |
| Wayland     | `wtype`   | <https://github.com/atx/wtype>            | `program = "wtype"`, `args = ["-M", "ctrl", "-k", "v", "-m", "ctrl"]`   |
| Wayland     | `ydotool` | <https://github.com/ReimuNotMoe/ydotool>  | `program = "ydotool"`, `args = ["key", "29:1", "47:1", "47:0", "29:0"]` |
| Wayland     | `wdotool` | <https://github.com/cushycush/wdotool>    | `program = "wdotool"`, `args = ["key", "--clearmodifiers", "ctrl+v"]`   |

Notes:

- Verify the command manually in your desktop session first (for example, `wdotool key --clearmodifiers ctrl+v`). Wayland tools may require a running compositor/session and backend-specific permissions.
- `ydotool` uses Linux input key codes; `wtype`/`wdotool` accept key names.
- This hook runs only for `clipcat-menu insert` after a successful selection.

</details>

<details>
    <summary>Reacting to new clips with <code>clipcatctl tail</code></summary>

`clipcatctl tail -f` streams each new clip's id and preview as it is
added, in the same format as `clipcatctl list`. This lets you write
small shell hooks that mutate clips out-of-band.

Run **one** hook script for every transform you want, even unrelated
ones. Independent `tail -f` listeners each see the other listeners'
outputs as new events, so two separate hooks can cascade-trigger each
other indefinitely. A single script applies all transforms in one pass
and records the result in a shared state file:

```bash
#!/usr/bin/env bash
# `-n 0` → react only to clips added after the hook starts.
SEEN=~/.cache/clipcat-hooks/produced-ids
mkdir -p "$(dirname "$SEEN")" && touch "$SEEN"

clipcatctl tail -f -n 0 | while IFS= read -r line; do
    id=${line%%:*}
    grep -qxF "$id" "$SEEN" && continue
    raw=$(clipcatctl get "$id") || continue

    # Apply your transforms here (compose as many as you need).
    out=${raw#"${raw%%[![:space:]]*}"} # trim leading whitespace
    out=${out%"${out##*[![:space:]]}"} # trim trailing whitespace
    # out="[$(date -I)] $out"          # uncomment to date-stamp

    [ "$raw" = "$out" ] && continue
    new_id=$(clipcatctl update "$id" "$out") || continue
    printf '%s\n' "$new_id" >>"$SEEN"

    # Cap the state file so it does not grow without bound.
    if [ "$(wc -l <"$SEEN")" -gt 1024 ]; then
        tail -n 512 "$SEEN" >"$SEEN.tmp" && mv "$SEEN.tmp" "$SEEN"
    fi
done
```

`clipcatctl update` prints the new clip's id, which the hook records in
`$SEEN` so it's skipped when `tail -f` re-emits it. `clipcatctl tail -f`
also reconnects automatically on `clipcatd` restarts and resumes
streaming new clips, so the script can run as a long-lived service.

</details>

For running `clipcatd` as a long-running user service (systemd), see [Deployment](docs/DEPLOYMENT.md).

## Command Line Interface

Top-level `--help` output captured from the built binaries in this repository. Use `<program> <subcommand> --help` for subcommand details.

<details>
<summary><code>clipcatd --help</code></summary>

```text
$ clipcatd --help
Clipcat Daemon

Usage: clipcatd [OPTIONS] [COMMAND]

Commands:
  version      Print version information
  completions  Output shell completion code for the specified shell (bash, elvish, fish, powershell, zsh, nushell)
  config       Manage configuration file
  help         Print this message or the help of the given subcommand(s)

Options:
      --no-daemon
          Do not run as daemon
  -r, --replace
          Try to replace existing daemon
  -c, --config <CONFIG_FILE>
          Specify a configuration file [env: CLIPCATD_CONFIG_FILE_PATH=]
      --history-file <HISTORY_FILE_PATH>
          Specify a history file [env: CLIPCATD_HISTORY_FILE_PATH=]
      --grpc-host <GRPC_HOST>
          Specify gRPC host address [env: CLIPCATD_GRPC_HOST=]
      --grpc-port <GRPC_PORT>
          Specify gRPC port number [env: CLIPCATD_GRPC_PORT=]
      --grpc-socket-path <GRPC_SOCKET_PATH>
          Specify gRPC local socket path [env: CLIPCATD_GRPC_SOCKET_PATH=]
  -h, --help
          Print help
  -V, --version
          Print version
```

</details>

<details>
<summary><code>clipcatctl --help</code></summary>

```text
$ clipcatctl --help
Clipcat command line interface

Usage: clipcatctl [OPTIONS] [COMMAND]

Commands:
  version            Print the client and server version information
  completions        Output shell completion code for the specified shell (bash, elvish, fish, powershell, zsh, nushell)
  insert             Insert new clip into clipboard
  load               Loads file into clipboard
  save               Paste content of current clipboard into file
  get                Print clip with <id>
  list               Print history of clipboard
  tail               Print most recent clipboard entries, oldest first; `-f` to follow
  update             Update clip with <id>
  edit               Edit clip with <id>
  remove             Remove clips with [ids]
  promote            Replace content of clipboard with clip with <id>
  clear              Remove all clips in clipboard
  length             Print length of clipboard history
  enable-watcher     Enable clipboard watcher
  disable-watcher    Disable clipboard watcher
  toggle-watcher     Toggle clipboard watcher
  get-watcher-state  Get clipboard watcher state
  help               Print this message or the help of the given subcommand(s)

Options:
  -c, --config <CONFIG_FILE>
          Specify a configuration file [env: CLIPCATCTL_CONFIG_FILE_PATH=]
      --server-endpoint <SERVER_ENDPOINT>
          Specify a server endpoint [env: CLIPCATCTL_SERVER_ENDPOINT=]
      --log-level <LOG_LEVEL>
          Specify a log level [env: CLIPCATCTL_LOG_LEVEL=]
  -h, --help
          Print help
  -V, --version
          Print version
```

</details>

<details>
<summary><code>clipcat-menu --help</code></summary>

```text
$ clipcat-menu --help
Clipcat Menu

Usage: clipcat-menu [OPTIONS] [COMMAND]

Commands:
  version         Print the client and server version information
  completions     Output shell completion code for the specified shell (bash, elvish, fish, powershell, zsh, nushell)
  list-finder     Print available text finders
  insert          Insert selected clip into clipboard
  remove          Remove selected clip
  edit            Edit selected clip
  help            Print this message or the help of the given subcommand(s)

Options:
      --log-level <LOG_LEVEL>
          Specify a log level [env: CLIPCAT_MENU_LOG_LEVEL=]
  -c, --config <CONFIG_FILE>
          Specify a configuration file [env: CLIPCAT_MENU_CONFIG_FILE_PATH=]
  -f, --finder <FINDER>
          Specify a finder [env: CLIPCAT_MENU_FINDER=]
      --rofi-menu-length <rofi-menu-length>
          Specify the menu length for Rofi [env: CLIPCAT_MENU_ROFI_MENU_LENGTH=]
      --rofi-line-length <rofi-line-length>
          Specify the length of a line showing on Rofi [env: CLIPCAT_MENU_ROFI_LINE_LENGTH=]
      --rofi-extra-arguments <rofi-extra-arguments>
          Extra arguments pass to Rofi, use ',' to separate arguments [env: CLIPCAT_MENU_ROFI_EXTRA_ARGUMENTS=]
      --rofi-show-source-prefix <rofi-show-source-prefix>
          Show source prefix (e.g. [P], [S], [C]) in Rofi menu [env: CLIPCAT_MENU_ROFI_SHOW_SOURCE_PREFIX=] [possible values: true, false]
      --dmenu-menu-length <dmenu-menu-length>
          Specify the menu length of dmenu [env: CLIPCAT_MENU_DMENU_MENU_LENGTH=]
      --dmenu-line-length <dmenu-line-length>
          Specify the length of a line showing on dmenu [env: CLIPCAT_MENU_DMENU_LINE_LENGTH=]
      --dmenu-extra-arguments <dmenu-extra-arguments>
          Extra arguments pass to dmenu, use ',' to separate arguments [env: CLIPCAT_MENU_DMENU_EXTRA_ARGUMENTS=]
      --dmenu-show-source-prefix <dmenu-show-source-prefix>
          Show source prefix (e.g. [P], [S], [C]) in dmenu [env: CLIPCAT_MENU_DMENU_SHOW_SOURCE_PREFIX=] [possible values: true, false]
      --fuzzel-menu-length <fuzzel-menu-length>
          Specify the length of a line showing on fuzzel [env: CLIPCAT_MENU_FUZZEL_LINE_LENGTH=]
      --fuzzel-line-length <fuzzel-line-length>
          Specify the length of a line showing on fuzzel [env: CLIPCAT_MENU_FUZZEL_LINE_LENGTH=]
      --fuzzel-extra-arguments <fuzzel-extra-arguments>
          Extra arguments pass to fuzzel, use ',' to separate arguments [env: CLIPCAT_MENU_FUZZEL_EXTRA_ARGUMENTS=]
      --fuzzel-show-source-prefix <fuzzel-show-source-prefix>
          Show source prefix (e.g. [P], [S], [C]) in fuzzel [env: CLIPCAT_MENU_FUZZEL_SHOW_SOURCE_PREFIX=] [possible values: true, false]
      --custom-finder-program-path <custom-finder-program-path>
          The program path of custom finder [env: CLIPCAT_MENU_CUSTOM_FINDER_PROGRAM_PATH=]
      --custom-finder-arguments <custom-finder-arguments>
          Arguments pass to custom finder, use ',' to separate arguments [env: CLIPCAT_MENU_CUSTOM_FINDER_ARGUMENTS=]
  -h, --help
          Print help
  -V, --version
          Print version
```

</details>

<details>
<summary><code>clipcat-notify --help</code></summary>

```text
$ clipcat-notify --help
Clipcat Notification tool

Usage: clipcat-notify [OPTIONS] [COMMAND]

Commands:
  version      Print version information
  completions  Output shell completion code for the specified shell (bash, elvish, fish, powershell, zsh, nushell)
  help         Print this message or the help of the given subcommand(s)

Options:
      --no-clipboard  Do not listen clipboard
      --no-primary    Do not listen primary
      --no-secondary  Do not listen secondary
  -h, --help          Print help
  -V, --version       Print version
```

</details>

<details>
<summary><code>clipcat-gui</code> (Linux-only)</summary>

```text
Usage: clipcat-gui [OPTIONS] [COMMAND]

Commands:
  tray     Run system tray (default)
  manager  Open clipboard manager window
  config   Manage configuration file
  version  Print version information
  help     Print help

Key tray option:
  --autostart-daemon <MODE>  Auto-start clipcatd when unreachable (if-needed | never, default: if-needed)
```

</details>

<details>
<summary><code>clipcat-clip --help</code></summary>

```text
$ clipcat-clip --help
Lightweight clipboard command for local and SSH workflows

Usage: clipcat-clip [OPTIONS] [COMMAND]

Commands:
  copy         Read data from stdin (or --text/--file) and copy to clipboard
  paste        Paste clipboard content to stdout (or --file)
  doctor       Show resolved backend decision and effective settings
  completions  Output shell completion code for the specified shell (bash, elvish, fish, powershell, zsh, nushell)
  config       Manage configuration file
  help         Print this message or the help of the given subcommand(s)

Options:
  -c, --config <CONFIG_FILE>
          Specify a configuration file [env: CLIPCAT_CLIP_CONFIG=]
      --mode <MODE>
          Backend selection mode [env: CLIPCAT_CLIP_MODE=] [possible values: auto, daemon, direct]
      --endpoint <ENDPOINT>
          Daemon gRPC endpoint (http://... or unix socket path) [env: CLIPCAT_CLIP_ENDPOINT=]
      --ssh-endpoint <SSH_ENDPOINT>
          Daemon endpoint used when SSH session is detected [env: CLIPCAT_CLIP_SSH_ENDPOINT=]
      --selection <SELECTION>
          Clipboard selection/kind (clipboard|primary|secondary|c|p|s) [env: CLIPCAT_CLIP_SELECTION=]
      --timeout-ms <TIMEOUT_MS>
          Daemon connect/request timeout in milliseconds [env: CLIPCAT_CLIP_TIMEOUT_MS=]
      --on-unavailable <ON_UNAVAILABLE>
          Behavior when daemon endpoint is unavailable [env: CLIPCAT_CLIP_ON_UNAVAILABLE=] [possible values: fail, fallback-direct]
      --log-level <LOG_LEVEL>
          Specify a log level [env: CLIPCAT_CLIP_LOG_LEVEL=]
      --json
          Output errors as JSON
  -h, --help
          Print help
  -V, --version
          Print version
```

</details>

## Configuration

Configuration files are optional. If no config file is found, Clipcat uses built-in defaults and prints a hint.

For advanced customization, each program has its own config file and supports the same config commands:

```bash
# clipcatd (daemon)
clipcatd config path
clipcatd config show     # current effective config
clipcatd config cat      # raw config file
clipcatd config default  # built-in default template
clipcatd config check
clipcatd config init     # add --force to overwrite

# clipcatctl (CLI client)
clipcatctl config path
clipcatctl config show
clipcatctl config cat
clipcatctl config default
clipcatctl config check
clipcatctl config init   # add --force to overwrite

# clipcat-menu (menu launcher client)
clipcat-menu config path
clipcat-menu config show
clipcat-menu config cat
clipcat-menu config default
clipcat-menu config check
clipcat-menu config init # add --force to overwrite

# clipcat-gui (GUI client, Linux-only)
clipcat-gui config path
clipcat-gui config show
clipcat-gui config cat
clipcat-gui config default
clipcat-gui config check
clipcat-gui config init  # add --force to overwrite

# clipcat-clip (clipboard bridge command)
clipcat-clip config path
clipcat-clip config show
clipcat-clip config cat
clipcat-clip config default
clipcat-clip config check
clipcat-clip config init # add --force to overwrite
```

Use `config default` to see all available settings with defaults, `config show` to inspect the current effective configuration, then `config init` to create a file you can customize.

| Program        | Default Configuration File Path              |
| -------------- | -------------------------------------------- |
| `clipcatd`     | `$XDG_CONFIG_HOME/clipcat/clipcatd.toml`     |
| `clipcatctl`   | `$XDG_CONFIG_HOME/clipcat/clipcatctl.toml`   |
| `clipcat-menu` | `$XDG_CONFIG_HOME/clipcat/clipcat-menu.toml` |
| `clipcat-gui`  | `$XDG_CONFIG_HOME/clipcat/clipcat-gui.toml`  |
| `clipcat-clip` | `$XDG_CONFIG_HOME/clipcat/clipcat-clip.toml` |

For default runtime/cache/data/state file locations and legacy-path compatibility after upgrades, see [Paths](docs/PATHS.md).

<details>
    <summary>Configuration for <b>clipcatd</b></summary>

```toml
# Run as a traditional UNIX daemon.
daemonize = true

# File path for the PID file.
# If this value is omitted, `clipcatd` will place the PID file in `$XDG_RUNTIME_DIR/clipcat/clipcatd/pid`.
#pid_file = "/run/user/<user-id>/clipcat/clipcatd/pid"

# Time window (milliseconds) for collapsing incremental selection updates of the
# same clipboard kind. Some applications (e.g. Chrome, VSCode, Meld) update the
# selection for every character while dragging, which can flood history with
# near-duplicate entries. Within this window, a prefix/suffix grow-or-shrink
# plaintext update replaces the previous current entry instead of creating a new one.
# Applies to both primary and clipboard selections. Set to 0 to disable.
primary_threshold_ms = 5000

# Directory for loading snippets.
# Default: $XDG_DATA_HOME/clipcat/clipcatd/snippets.
#snippet_directory = "/home/<username>/.local/share/clipcat/clipcatd/snippets"

# Maximum character-count difference for incremental deduplication.
# Omit (or set to null) for no limit (default). Set to a small number (e.g. 1)
# to only collapse single-character incremental updates.
#max_incremental_change_chars = 1

# Maximum number of clips in history.
max_history = 50

# Clears the history on startup when set to true.
clear_history_on_start = false

# File path for clip history.
# If this value is omitted, `clipcatd` will persist history in `$XDG_STATE_HOME/clipcat/clipcatd/history`.
#history_file_path = "/home/<username>/.local/state/clipcat/clipcatd/history"

# How often (seconds) history is flushed to disk. Use 0 to disable periodic flush.
#history_flush_interval_seconds = 30

# Legacy toggle: synchronize clipboard and primary selections in both directions.
# Ignored when `[selection_sync]` is set.
#synchronize_selection_with_clipboard = true

# Fine-grained selection synchronization rules.
# When set, this takes precedence over `synchronize_selection_with_clipboard`.
# Each field lists target selections to update when a clip is captured from
# that source selection. Supported values: "clipboard", "primary", "secondary".
# Remove `secondary` entries if you do not use X11 secondary selection.
# Note: `secondary` is X11-only; on Wayland it is unsupported and will be skipped.
# [selection_sync]
# clipboard = ["primary", "secondary"]
# primary   = ["clipboard", "secondary"]
# secondary = ["clipboard", "primary"]

[log]
# Emit log messages to a log file.
# If this value is omitted, `clipcatd` will disable logging to a file.
#file_path = "/path/to/log/file"

# Emit log messages to systemd-journald.
emit_journald = true

# Emit log messages to stdout.
emit_stdout = false

# Emit log messages to stderr.
emit_stderr = false

# Log level: "TRACE", "DEBUG", "INFO", "WARN", or "ERROR".
level = "INFO"

[watcher]
# Enable watching the X11/Wayland clipboard selection.
# This is the standard clipboard - content copied with Ctrl+C / Ctrl+V.
enable_clipboard = true

# Enable watching the X11/Wayland primary selection.
# Primary selection is text highlighted with the mouse (paste with middle click on X11).
enable_primary = true

# Enable watching the X11 secondary selection.
# Secondary selection is rarely used and is unsupported on Wayland.
enable_secondary = false

# Enable or disable capturing images.
capture_image = true

# Re-store the last captured clipboard content when the selection becomes
# unavailable (for example, when the source application exits on X11).
preserve_last_content_on_unavailable = false

# Ignore clips that match any of these MIME types.
sensitive_mime_types = ["x-kde-passwordManagerHint"]

# Ignore text clips that match any of the provided regular expressions.
# The regular expression engine is powered by https://github.com/rust-lang/regex.
denied_text_regex_patterns = []

# Ignore text clips with a length less than or equal to `filter_text_min_length`, in characters (Unicode scalar value), not bytes.
filter_text_min_length = 1

# Ignore text clips with a length greater than `filter_text_max_length`, in characters (Unicode scalar value), not bytes.
filter_text_max_length = 20000000

# Ignore image clips with a size greater than `filter_image_max_size`, in bytes.
filter_image_max_size = 5242880

# Optional capture-time text transforms (plaintext only), applied in order.
# These run after sensitive MIME checks and before deny/size filters and deduplication.
# Default: [] (disabled)
# Supported types: "trim", "normalize_line_endings", "strip_url_tracking_params", "replace_regex"
# [[watcher.transforms]]
# type = "trim"
#
# [[watcher.transforms]]
# type = "normalize_line_endings"
#
# [[watcher.transforms]]
# type = "strip_url_tracking_params"
# # Optional; default removes common tracking params such as utm_*, fbclid, gclid, ...
# denylist = ["utm_*", "fbclid", "gclid", "dclid", "msclkid", "mc_cid", "mc_eid", "igshid"]
#
# [[watcher.transforms]]
# type = "replace_regex"
# pattern = "(?i)example"
# replacement = "redacted"

[grpc]
# Enable gRPC over HTTP.
enable_http = true

# Enable gRPC over Unix domain socket.
enable_local_socket = true

# Host address for gRPC.
host = "127.0.0.1"

# Port number for gRPC.
port = 45045

# Path for the Unix domain socket.
# If this value is omitted, `clipcatd` will place the socket in `$XDG_RUNTIME_DIR/clipcat/clipcatd/grpc.sock`.
#local_socket = "/run/user/<user-id>/clipcat/clipcatd/grpc.sock"

# Optional access token for gRPC clients.
#access_token = ""

# Optional file containing the gRPC access token.
# If readable, its content takes precedence over `access_token`.
#access_token_file_path = "/path/to/access-token"

[dbus]
# Enable D-Bus.
enable = true

# Specify the identifier for the current `clipcat` instance.
# The D-Bus service name will appear as "org.clipcat.clipcat.instance-0".
# If the identifier is not provided, the D-Bus service name will appear as "org.clipcat.clipcat".
#identifier = "instance-0"

[desktop_notification]
# Enable desktop notifications.
enable = true

# Timeout duration in milliseconds.
# This sets the time from when the notification is displayed until it is closed by the notification server.
timeout_ms = 2000

# Define the length of long plaintext.
# If the length of plaintext is greater than or equal to `long_plaintext_length`,
# a desktop notification will be emitted.
# If this value is 0, no desktop notification will be emitted for long plaintext.
long_plaintext_length = 2000

[metrics]
# Enable the Prometheus metrics endpoint.
enable = true

# Metrics HTTP host.
host = "127.0.0.1"

# Metrics HTTP port.
port = 45047

# Snippets, only UTF-8 text is supported.
[[snippets]]
[snippets.Directory]
# Name of snippet.
name = "my-snippets"
# File path to the directory containing snippets.
path = "/home/user/snippets"

[[snippets]]
[snippets.File]
# Name of snippet.
name = "os-release"
# File path to the snippet.
path = "/etc/os-release"

[[snippets]]
[snippets.Text]
# Name of snippet.
name = "cxx-io-speed-up"
# Content of the snippet.
content = '''
int io_speed_up = [] {
    std::ios::sync_with_stdio(false);
    std::cin.tie(nullptr);
    std::cout.tie(nullptr);
    return 0;
}();
'''

[[snippets]]
[snippets.Text]
name = "rust-sieve-primes"
content = '''
fn sieve_primes(n: usize) -> Vec<usize> {
    if n < 2 {
        return Vec::new();
    }
    let root_n = f64::from(n as i32).sqrt().floor() as usize;
    let mut is_prime = vec![true; n + 1];
    for i in 2..=root_n {
        if !is_prime[i] {
            continue;
        }
        for j in ((i << 1)..=n).step_by(i) {
            is_prime[j] = false;
        }
    }
    is_prime
        .into_iter()
        .enumerate()
        .skip(2)
        .filter_map(|(i, x)| if x { Some(i) } else { None })
        .collect()
}
'''
```

> [!WARNING]
> Setting `max_history = 0` will disable history storage. No clips will be stored or
> retrievable, and `clipcat-menu`/`clipcatctl` will display an empty list.

</details>

<details>
    <summary>Configuration for <b>clipcatctl</b></summary>

```toml
# Server endpoint.
# `clipcatctl` connects to the server via a Unix domain socket if `server_endpoint` is a file path, such as:
# "/run/user/<user-id>/clipcat/clipcatd/grpc.sock".
# It connects via HTTP if `server_endpoint` is a URL, like: "http://127.0.0.1:45045".
server_endpoint = "/run/user/<user-id>/clipcat/clipcatd/grpc.sock"

# Maximum gRPC message size in bytes that can be received from the server.
# The default value is 8MB (8 * 1024 * 1024 bytes).
# Increase this value if you encounter "message length too large" errors with large clipboard entries.
grpc_max_message_size = 8388608

[log]
# Emit log messages to a log file.
# Delete this line to disable logging to a file.
file_path = "/path/to/log/file"
# Emit log messages to systemd-journald.
emit_journald = true
# Emit log messages to stdout.
emit_stdout = false
# Emit log messages to stderr.
emit_stderr = false
# Log level.
level = "INFO"
```

</details>

<details>
    <summary>Configuration for <b>clipcat-menu</b></summary>

```toml
# Server endpoint
# The `clipcat-menu` connects to the server via a Unix domain socket if `server_endpoint` is a file path, such as:
# "/run/user/<user-id>/clipcat/clipcatd/grpc.sock".
# It connects via HTTP if `server_endpoint` is a URL, like: "http://127.0.0.1:45045".
server_endpoint = "/run/user/<user-id>/clipcat/clipcatd/grpc.sock"

# The default finder to invoke when no "--finder=<finder>" option is provided.
finder = "rofi"

# Maximum gRPC message size in bytes that can be received from the server.
# The default value is 8MB (8 * 1024 * 1024 bytes).
# Increase this value if you encounter "message length too large" errors with large clipboard entries.
grpc_max_message_size = 8388608

# Options for "rofi".
[rofi]
# Length of line.
line_length = 100
# Length of menu.
menu_length = 30
# Prompt for the menu.
menu_prompt = "Clipcat"
# Extra arguments to pass to `rofi`.
# Rofi supports deleting entries using kb-custom-1 (default: Alt+1).
# To rebind to Shift+Delete:
# extra_arguments = ["-kb-custom-1", "shift+Delete", "-kb-delete-entry", ""]
extra_arguments = ["-mesg", "Please select a clip"]

# Options for "dmenu".
[dmenu]
# Length of line.
line_length = 100
# Length of menu.
menu_length = 30
# Prompt for the menu.
menu_prompt = "Clipcat"
# Extra arguments to pass to `dmenu`.
extra_arguments = [
  "-fn",
  "SauceCodePro Nerd Font Mono-12",
  "-nb",
  "#282828",
  "-nf",
  "#ebdbb2",
  "-sb",
  "#d3869b",
  "-sf",
  "#282828",
]

# Customize your finder.
[custom_finder]
# External program name.
program = "fzf"
# Arguments for calling the external program.
args = []

# Optional command executed after a clip is successfully selected (auto-paste).
# Disabled when unset.
# Examples:
#   X11 (xdotool):     program = "xdotool", args = ["key", "--clearmodifiers", "ctrl+v"]
#   Wayland (wtype):   program = "wtype",   args = ["-M", "ctrl", "-k", "v", "-m", "ctrl"]
#   Wayland (ydotool): program = "ydotool", args = ["key", "29:1", "47:1", "47:0", "29:0"]
#   Wayland (wdotool): program = "wdotool", args = ["key", "--clearmodifiers", "ctrl+v"]
# [after_insert]
# program = "xdotool"
# args = ["key", "--clearmodifiers", "ctrl+v"]

[log]
# Emit log messages to a log file.
# Delete this line to disable logging to a file.
file_path = "/path/to/log/file"
# Emit log messages to systemd-journald.
emit_journald = true
# Emit log messages to stdout.
emit_stdout = false
# Emit log messages to stderr.
emit_stderr = false
# Log level.
level = "INFO"

```

</details>

<details>
    <summary>Configuration for <b>clipcat-gui</b> (Linux-only)</summary>

```toml
[daemon]
# gRPC endpoint of the `clipcatd` daemon.
endpoint = "/run/user/<user-id>/clipcat/clipcatd/grpc.sock"

# Maximum gRPC message size (in bytes) accepted from the server.
grpc_max_message_size = 16777216

# Maximum number of characters shown in clip previews.
preview_length = 80

# Auto-start clipcatd when no daemon is reachable.
# Supported values: "if_needed" (alias: "if-needed"), "never"
autostart = "if_needed"

# Program used to start clipcatd when autostart is enabled.
#program = "clipcatd"

[tray]
# Maximum number of recent clips shown in the tray menu.
menu_length = 20

[manager]
# Ordered save-file dialog backends to try for "Save As".
save_dialog_backends = ["rfd", "zenity", "kdialog", "yad"]

[manager.font]
# Font family names to try first for fallback/proportional rendering.
families = []

# Extra font file paths to load (absolute or `~`/env-expanded).
paths = []

[log]
# Emit log messages to systemd-journald.
emit_journald = true

# Emit log messages to stdout.
emit_stdout = false

# Emit log messages to stderr.
emit_stderr = false

# Log level.
level = "INFO"
```

</details>

## Advanced Highlights

These features are useful once you are up and running. Each item includes the related configuration key.

- **Sensitive content filtering**: Use this when copying passwords or secrets from password managers and you do not want them stored in history. Clipcat checks clipboard MIME metadata before storing a clip and skips matches. Configure it with `[watcher].sensitive_mime_types` (default includes `x-kde-passwordManagerHint`).

- **Capture filters**: Use this to reduce noise from oversized or unwanted clipboard content. Clipcat can ignore text by length/regex and ignore images by size or disable image capture entirely. Configure it with `[watcher].denied_text_regex_patterns`, `filter_text_min_length`, `filter_text_max_length`, `capture_image`, and `filter_image_max_size`.

- **Incremental selection deduplication**: Use this when drag-selecting text generates many intermediate clipboard updates. Within a time window, Clipcat collapses grow/shrink plaintext updates into the current entry instead of creating many history items. Configure it with `primary_threshold_ms` and optional `max_incremental_change_chars`.

- **Selection synchronization rules**: Use this when you want clipboard/primary/secondary selections to stay in sync with custom directions. Clipcat applies per-source sync targets after capture. Configure it with `[selection_sync].clipboard/primary/secondary` (this takes precedence over `synchronize_selection_with_clipboard`).

- **Preserve clipboard on source exit**: Use this on X11 when copied content disappears after the source application closes. Clipcat can restore the last captured clipboard content when the selection becomes unavailable. Enable it with `[watcher].preserve_last_content_on_unavailable = true`.

- **Capture-time plaintext transforms**: Use this to normalize copied text before it enters history (for example trimming spaces or removing URL tracking parameters). Clipcat applies configured plaintext transforms in order after sensitive checks and before content filters/deduplication. Configure it with `[[watcher.transforms]]` (`trim`, `normalize_line_endings`, `strip_url_tracking_params`, `replace_regex`).

- **Event-driven automation**: Use this when you want scripts to react to new clipboard entries. `clipcatctl tail -f` streams newly captured clips, and hooks can inspect/update clips with other `clipcatctl` commands. Run it as a long-lived user command/service (see the `tail -f` integration example in this README).

- **Config inspection and validation**: Use this before starting or deploying `clipcatd` to catch config mistakes early. Clipcat can show the resolved/default/effective config and validate schema/unknown keys/regex/listener settings. Use `clipcatd config path|show|default|check|init` (and equivalent `config` commands for other clients).

## Architecture

Clipcat uses a Client-Server architecture. There are two role types in this architecture: `Server` and `Client`.

For the design rationale (why a daemon is required on Linux, clipboard ownership pitfalls, and workflow trade-offs), see [Architecture & Linux clipboard behavior](docs/ARCHITECTURE.md).

### Clipcat Server

The `clipcat` daemon runs as a background process and performs the following tasks:

- Watches for changes to the clipboard.
- Caches clipboard content.
- Inserts content into the clipboard.
- Acts as a gRPC server, waiting for remote procedure calls from clients.

Currently, `clipcat` supports the following [windowing systems](https://en.wikipedia.org/wiki/Windowing_system):

- `X11`, the following `crate` is leveraged:
  - [x11rb](https://github.com/psychon/x11rb)
- `Wayland`, the following `crate` is leveraged:
  - [wl-clipboard-rs](https://github.com/YaLTeR/wl-clipboard-rs)

> [!NOTE]
> Wayland support depends on the compositor's clipboard/data-control protocol support.
> On GNOME Wayland, you may need the X11 backend workaround; see [GNOME Wayland notes](docs/GNOME_WAYLAND.md).

### Clipcat Client

A `clipcat` client sends requests to the server for the following operations:

- `List`: list the cached clips from server.
- `Insert`: replace the current content of `clipboard` with a clip.
- `Remove`: remove the cached clips from server.

### Understanding X11/Wayland Clipboard Selections

X11 and Wayland provide multiple clipboard-like selections, but platform support differs:

| Selection   | Description                                                                    | How to Copy / Notes                                       |
| ----------- | ------------------------------------------------------------------------------ | --------------------------------------------------------- |
| `Clipboard` | Standard clipboard (Ctrl+C / Ctrl+V)                                           | Copy with Ctrl+C                                          |
| `Primary`   | Mouse selection - text highlighted with mouse (paste with middle mouse button) | Select text with mouse (common on X11; varies on Wayland) |
| `Secondary` | Rarely used, historical X11 feature                                            | X11 only; unsupported on Wayland                          |

Clipcat can watch any combination of these selections using `enable_clipboard`, `enable_primary`, and `enable_secondary` in the `[watcher]` section of your configuration.

> [!Tip]
> If you want to track only standard Ctrl+C copying, set `enable_primary = false` and disable selection sync (`synchronize_selection_with_clipboard = false`, or set `[selection_sync]` targets to empty lists).

### Programs in This Repository

| Program          | Role Type | Comment                                                                                                 |
| ---------------- | --------- | ------------------------------------------------------------------------------------------------------- |
| `clipcatd`       | `Server`  | The `clipcat` server (daemon).                                                                          |
| `clipcatctl`     | `Client`  | The `clipcat` client providing a command line interface.                                                |
| `clipcat-menu`   | `Client`  | The `clipcat` client that calls a built-in finder or an external finder for selecting clips.            |
| `clipcat-gui`    | `Client`  | The `clipcat` GUI client (Linux-only), providing a system tray and a clipboard manager window.          |
| `clipcat-clip`   | `Client`  | Clipboard bridge command for local/SSH/editor workflows (`auto`/`daemon`/`direct`, xclip-style args).   |
| `clipcat-notify` | Utility   | Monitors clipboard events and exits when a change is detected (exit code `0` on success, `1` on error). |

> [!NOTE]
> `clipcat-notify` is a standalone tool that does NOT read the `clipcatd.toml` configuration file. By default, it monitors all clipboard selections (clipboard, primary, and secondary). Use command-line flags to filter which selections to watch:
>
> - `--no-clipboard`: Don't watch the clipboard selection
> - `--no-primary`: Don't watch the primary selection
> - `--no-secondary`: Don't watch the secondary selection
> - `--await-new` (alias: `--skip-initial`): Skip the initial clipboard state and only report a new change after startup
>
> Example: `clipcat-notify --no-primary` to only watch the clipboard selection.
> Example: `clipcat-notify --await-new --no-primary` to wait for a new clipboard change (ignoring the current selection state).

## Troubleshooting

- **Why does Clipcat need a background daemon?** — see [Architecture & Linux clipboard behavior](docs/ARCHITECTURE.md) for the Linux clipboard ownership model, daemon responsibilities, and client workflow split.
- **GNOME Wayland: `clipcatd` watcher fails to start** — this is usually a compositor protocol limitation (GNOME Mutter does not expose the data-control protocols used by the Wayland watcher). Use the X11 backend workaround or see [GNOME Wayland notes](docs/GNOME_WAYLAND.md) for details.
- **Sensitive clipboard content (KeePassXC / 1Password)** — see [Sensitive Clipboard Content](docs/SENSITIVE_CONTENT.md) for MIME-based filtering behavior, KeePassXC defaults, and 1Password limitations/workarounds.
- **X11/Wayland selection differences** — see [X11/Wayland Selection Differences](docs/X11_WAYLAND_SELECTIONS.md) for `clipboard`/`primary`/`secondary` support, selection sync behavior, and X11 ownership-loss notes.
- **SSH / remote clipboard (`clipcat-clip`)** — see [clipcat-clip](docs/CLIPCAT_CLIP.md) for auto/daemon/direct mode, SSH reverse tunnel setup, tmux/Neovim integration, and the "remote desktop + tmux + nvim but want local laptop clipboard" case.

## Contributing

Contributions are welcome! Before you start, please read:

- **[Contributing Guide](CONTRIBUTING.md)** — Development workflow, git conventions, commit message format, and PR process
- **[Coding Conventions](conventions.md)** — Rust coding standards covering imports, attributes, error handling, async patterns, and testing

Quick start:

```bash
# Enter development environment
nix develop

# Or without Nix
cargo build
cargo nextest run
cargo fmt
cargo clippy
```

## License

Clipcat is licensed under the GNU General Public License version 3. See [LICENSE](./LICENSE) for more information.
