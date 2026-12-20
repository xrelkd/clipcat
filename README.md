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

**[Installation](#installation) | [Usage](#usage) | [Command Line Interface](#command-line-interface) | [Integration](#integration) | [Contributing](#contributing)**

<details>
<summary>Table of contents</summary>

- [Features](#features)
- [Installation](#installation)
- [Architecture](#architecture)
- [Usage](#usage)
- [Command Line Interface](#command-line-interface)
- [Configuration](#configuration)
- [Integration](#integration)
- [Programs in this Repository](#programs-in-this-repository)
- [Contributing](#contributing)
- [License](#license)

</details>

## Features

- [x] Copy/Paste plaintext
- [x] Copy/Paste images
- [x] Persistent clipboard contents
- [x] Support for snippets
- [x] Support for `X11`
- [x] Support for `Wayland` (experimental)
- [x] Support for `macOS`
- [x] Support for `gRPC`
  - [x] gRPC over `HTTP`
  - [x] gRPC over `Unix domain socket`
- [x] Support for `D-Bus`

## Screenshots and Demonstration

- Demonstration with [Rofi](https://github.com/davatorium/rofi)

  <https://github.com/xrelkd/clipcat/assets/46590321/606a6a3a-6d7d-49d1-98c7-988e3d72df30>

- Use [Rofi](https://github.com/davatorium/rofi) to select clip

  ![screenshot finder rofi](docs/_static/screenshot-finder-rofi.png)

- Use [dmenu](https://tools.suckless.org/dmenu/) to select clip

  ![screenshot finder dmenu](docs/_static/screenshot-finder-dmenu.png)

- Use [skim](https://github.com/lotabout/skim) to select clip

  ![screenshot finder skim](docs/_static/screenshot-finder-skim.png)

## Installation

`Clipcat` can be installed using various package managers on Linux.

Pre-built binaries can also be downloaded from the [GitHub releases page](https://github.com/xrelkd/clipcat/releases).

Detailed instructions for installing `Clipcat` can be found [here](docs/INSTALL.md).

## Architecture

Clipcat uses a Client-Server architecture. There are two role types in this architecture: `Server` and `Client`.

### Clipcat Server

The `clipcat` daemon runs as a background process and performs the following tasks:

- Watches for changes to the clipboard.
- Caches clipboard content.
- Inserts content into the clipboard.
- Acts as a gRPC server, waiting for remote procedure calls from clients.

Currently, `clipcat` supports the following [windowing systems](https://en.wikipedia.org/wiki/Windowing_system):

- `X11`, the following `crate`s are leveraged:
  - [x11rb](https://github.com/psychon/x11rb)
  - [arboard](https://github.com/1Password/arboard)
- `Wayland` (experimentally), the following `crate`s are leveraged:
  - [wl-clipboard-rs](https://github.com/YaLTeR/wl-clipboard-rs)
  - [arboard](https://github.com/1Password/arboard)

### Clipcat Client

A `clipcat` client sends requests to the server for the following operations:

- `List`: list the cached clips from server.
- `Insert`: replace the current content of `clipboard` with a clip.
- `Remove`: remove the cached clips from server.

### Understanding X11/Wayland Clipboard Selections

On X11 and Wayland, there are multiple clipboard-like selections:

| Selection   | Description                                                                    | How to Copy                        |
| ----------- | ------------------------------------------------------------------------------ | ---------------------------------- |
| `Clipboard` | Standard clipboard (Ctrl+C / Ctrl+V)                                           | Copy with Ctrl+C                   |
| `Primary`   | Mouse selection - text highlighted with mouse (paste with middle mouse button) | Select text with mouse             |
| `Secondary` | Rarely used, historical X11 feature                                            | Rarely used in modern applications |

Clipcat can watch any combination of these selections using `enable_clipboard` and `enable_primary` in the `[watcher]` section of your configuration.

> [!Tip]
> If you want to track only standard Ctrl+C copying, set `enable_primary = false` and `synchronize_selection_with_clipboard = false`.

### List of Implementations

| Program        | Role Type | Comment                                                                                      |
| -------------- | --------- | -------------------------------------------------------------------------------------------- |
| `clipcatd`     | `Server`  | The `clipcat` server (daemon).                                                               |
| `clipcatctl`   | `Client`  | The `clipcat` client providing a command line interface.                                     |
| `clipcat-menu` | `Client`  | The `clipcat` client that calls a built-in finder or an external finder for selecting clips. |

## Usage

0. Setup configurations for `clipcat`. Read [configuration](#configuration) section for more details.

> [!IMPORTANT]
> Each program has its own separate configuration file. Use the correct `default-config` command for each program:
>
> - `clipcatd default-config` → `clipcatd.toml` (server config)
> - `clipcatctl default-config` → `clipcatctl.toml` (client config)
> - `clipcat-menu default-config` → `clipcat-menu.toml` (client config)
>
> Using the wrong config file (e.g., using `clipcatctl` config for `clipcatd`) will result in parse errors.

```bash
# Create the config directory first
mkdir -p "$XDG_CONFIG_HOME/clipcat"

# Generate default configs for each program
clipcatd default-config      > "$XDG_CONFIG_HOME/clipcat/clipcatd.toml"
clipcatctl default-config    > "$XDG_CONFIG_HOME/clipcat/clipcatctl.toml"
clipcat-menu default-config  > "$XDG_CONFIG_HOME/clipcat/clipcat-menu.toml"
```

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

## Command Line Interface

Full `--help` output captured from the built binaries in this repository.

<details>
<summary><code>clipcatd --help</code></summary>

```text
$ clipcatd --help
Clipcat Daemon

Usage: clipcatd [OPTIONS] [COMMAND]

Commands:
  version         Print version information
  completions     Output shell completion code for the specified shell (bash, zsh, fish)
  default-config  Output default configuration
  help            Print this message or the help of the given subcommand(s)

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
  completions        Output shell completion code for the specified shell (bash, zsh, fish)
  default-config     Output default configuration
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
  completions     Output shell completion code for the specified shell (bash, zsh, fish)
  default-config  Output default configuration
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
  completions  Output shell completion code for the specified shell (bash, zsh, fish)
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
<summary><code>clipcatd subcommands --help</code></summary>

#### `clipcatd version --help`

```text
$ clipcatd version --help
Print version information

Usage: clipcatd version

Options:
  -h, --help  Print help
```

#### `clipcatd completions --help`

```text
$ clipcatd completions --help
Output shell completion code for the specified shell (bash, zsh, fish)

Usage: clipcatd completions <SHELL>

Arguments:
  <SHELL>  [possible values: bash, elvish, fish, powershell, zsh]

Options:
  -h, --help  Print help
```

#### `clipcatd default-config --help`

```text
$ clipcatd default-config --help
Output default configuration

Usage: clipcatd default-config

Options:
  -h, --help  Print help
```

</details>

<details>
<summary><code>clipcatctl subcommands --help</code></summary>

#### `clipcatctl insert --help`

```text
$ clipcatctl insert --help
Insert new clip into clipboard

Usage: clipcatctl insert [OPTIONS] <DATA>

Arguments:
  <DATA>

Options:
  -k, --kinds <KINDS>  Specify which clipboard to insert ("clipboard", "primary", "secondary") [default: clipboard]
  -h, --help           Print help
```

#### `clipcatctl load --help`

```text
$ clipcatctl load --help
Loads file into clipboard

Usage: clipcatctl load [OPTIONS]

Options:
  -k, --kinds <KINDS>     Specify which clipboard to insert ("clipboard", "primary", "secondary") [default: clipboard]
  -m, --mime <MIME>       Specify the MIME type of the content [default: "text/plain; charset=utf-8"]
  -f, --file <FILE_PATH>
  -h, --help              Print help
```

#### `clipcatctl save --help`

```text
$ clipcatctl save --help
Paste content of current clipboard into file

Usage: clipcatctl save [OPTIONS]

Options:
  -k, --kind <KIND>       Specify which clipboard to extract ("clipboard", "primary", "secondary") [default: clipboard]
  -f, --file <FILE_PATH>
  -h, --help              Print help
```

#### `clipcatctl get --help`

```text
$ clipcatctl get --help
Print clip with <id>

Usage: clipcatctl get [ID]

Arguments:
  [ID]

Options:
  -h, --help  Print help
```

#### `clipcatctl list --help`

```text
$ clipcatctl list --help
Print history of clipboard

Usage: clipcatctl list [OPTIONS]

Options:
      --no-id
  -h, --help   Print help
```

#### `clipcatctl tail --help`

```text
$ clipcatctl tail --help
Print most recent clipboard entries, oldest first; `-f` to follow

Usage: clipcatctl tail [OPTIONS]

Options:
      --no-id
  -n, --lines <LINES>  Print the most recent N entries (oldest of those first) [default: 10]
  -f, --follow         Follow new clipboard entries; reconnects on clipcatd restart
  -h, --help           Print help
```

#### `clipcatctl update --help`

```text
$ clipcatctl update --help
Update clip with <id>

Usage: clipcatctl update <ID> <DATA>

Arguments:
  <ID>
  <DATA>

Options:
  -h, --help  Print help
```

#### `clipcatctl edit --help`

```text
$ clipcatctl edit --help
Edit clip with <id>

Usage: clipcatctl edit --editor <EDITOR> <ID>

Arguments:
  <ID>

Options:
  -e, --editor <EDITOR>  [env: EDITOR=]
  -h, --help             Print help
```

#### `clipcatctl remove --help`

```text
$ clipcatctl remove --help
Remove clips with [ids]

Usage: clipcatctl remove [IDS]...

Arguments:
  [IDS]...

Options:
  -h, --help  Print help
```

#### `clipcatctl promote --help`

```text
$ clipcatctl promote --help
Replace content of clipboard with clip with <id>

Usage: clipcatctl promote [OPTIONS] <ID>

Arguments:
  <ID>

Options:
  -k, --kinds <KINDS>  Specify which clipboard to insert ("clipboard", "primary", "secondary") [default: clipboard]
  -h, --help           Print help
```

#### `clipcatctl clear --help`

```text
$ clipcatctl clear --help
Remove all clips in clipboard

Usage: clipcatctl clear

Options:
  -h, --help  Print help
```

#### `clipcatctl length --help`

```text
$ clipcatctl length --help
Print length of clipboard history

Usage: clipcatctl length

Options:
  -h, --help  Print help
```

#### `clipcatctl enable-watcher --help`

```text
$ clipcatctl enable-watcher --help
Enable clipboard watcher

Usage: clipcatctl enable-watcher

Options:
  -h, --help  Print help
```

#### `clipcatctl disable-watcher --help`

```text
$ clipcatctl disable-watcher --help
Disable clipboard watcher

Usage: clipcatctl disable-watcher

Options:
  -h, --help  Print help
```

#### `clipcatctl toggle-watcher --help`

```text
$ clipcatctl toggle-watcher --help
Toggle clipboard watcher

Usage: clipcatctl toggle-watcher

Options:
  -h, --help  Print help
```

#### `clipcatctl get-watcher-state --help`

```text
$ clipcatctl get-watcher-state --help
Get clipboard watcher state

Usage: clipcatctl get-watcher-state

Options:
  -h, --help  Print help
```

#### `clipcatctl version --help`

```text
$ clipcatctl version --help
Print the client and server version information

Usage: clipcatctl version [OPTIONS]

Options:
      --client  If true, shows client version only (no server required).
  -h, --help    Print help
```

#### `clipcatctl completions --help`

```text
$ clipcatctl completions --help
Output shell completion code for the specified shell (bash, zsh, fish)

Usage: clipcatctl completions <SHELL>

Arguments:
  <SHELL>  [possible values: bash, elvish, fish, powershell, zsh]

Options:
  -h, --help  Print help
```

#### `clipcatctl default-config --help`

```text
$ clipcatctl default-config --help
Output default configuration

Usage: clipcatctl default-config

Options:
  -h, --help  Print help
```

</details>

<details>
<summary><code>clipcat-menu subcommands --help</code></summary>

#### `clipcat-menu version --help`

```text
$ clipcat-menu version --help
Print the client and server version information

Usage: clipcat-menu version [OPTIONS]

Options:
      --client  If true, shows client version only (no server required).
  -h, --help    Print help
```

#### `clipcat-menu completions --help`

```text
$ clipcat-menu completions --help
Output shell completion code for the specified shell (bash, zsh, fish)

Usage: clipcat-menu completions <SHELL>

Arguments:
  <SHELL>  [possible values: bash, elvish, fish, powershell, zsh]

Options:
  -h, --help  Print help
```

#### `clipcat-menu default-config --help`

```text
$ clipcat-menu default-config --help
Output default configuration

Usage: clipcat-menu default-config

Options:
  -h, --help  Print help
```

#### `clipcat-menu list-finder --help`

```text
$ clipcat-menu list-finder --help
Print available text finders

Usage: clipcat-menu list-finder

Options:
  -h, --help  Print help
```

#### `clipcat-menu insert --help`

```text
$ clipcat-menu insert --help
Insert selected clip into clipboard

Usage: clipcat-menu insert [OPTIONS]

Options:
  -k, --kinds <KINDS>  Specify which clipboard to insert ("clipboard", "primary", "secondary") [default: clipboard]
  -h, --help           Print help
```

#### `clipcat-menu remove --help`

```text
$ clipcat-menu remove --help
Remove selected clip

Usage: clipcat-menu remove

Options:
  -h, --help  Print help
```

#### `clipcat-menu edit --help`

```text
$ clipcat-menu edit --help
Edit selected clip

Usage: clipcat-menu edit --editor <EDITOR>

Options:
  -e, --editor <EDITOR>  Specify a external editor [env: EDITOR=]
  -h, --help             Print help
```

</details>

<details>
<summary><code>clipcat-notify subcommands --help</code></summary>

#### `clipcat-notify version --help`

```text
$ clipcat-notify version --help
Print version information

Usage: clipcat-notify version

Options:
  -h, --help  Print help
```

#### `clipcat-notify completions --help`

```text
$ clipcat-notify completions --help
Output shell completion code for the specified shell (bash, zsh, fish)

Usage: clipcat-notify completions <SHELL>

Arguments:
  <SHELL>  [possible values: bash, elvish, fish, powershell, zsh]

Options:
  -h, --help  Print help
```

</details>

## Configuration

| Program        | Default Configuration File Path              |
| -------------- | -------------------------------------------- |
| `clipcatd`     | `$XDG_CONFIG_HOME/clipcat/clipcatd.toml`     |
| `clipcatctl`   | `$XDG_CONFIG_HOME/clipcat/clipcatctl.toml`   |
| `clipcat-menu` | `$XDG_CONFIG_HOME/clipcat/clipcat-menu.toml` |

<details>
    <summary>Configuration for <b>clipcatd</b></summary>

```toml
# Run as a traditional UNIX daemon.
daemonize = true

# Maximum number of clips in history.
max_history = 50

# Synchronize the primary selection with clipboard selection.
# When enabled, copying to clipboard will also update the primary selection,
# and vice versa. This is useful for X11 environments where both selections
# are commonly used together.
synchronize_selection_with_clipboard = true

# Clears the history on startup when set to true
clear_history_on_start = false

# File path for clip history.
# If this value is omitted, `clipcatd` will persist history in `$XDG_CACHE_HOME/clipcat/clipcatd-history`.
history_file_path = "/home/<username>/.cache/clipcat/clipcatd-history"

# File path for the PID file.
# If this value is omitted, `clipcatd` will place the PID file in `$XDG_RUNTIME_DIR/clipcatd.pid`.
pid_file = "/run/user/<user-id>/clipcatd.pid"

# Controls how often the program updates its stored value of the Linux primary selection.
# In the Linux environment, the primary selection automatically updates to reflect the currently highlighted text or object,
# typically updating with every mouse movement.
primary_threshold_ms = 5000

[log]
# Emit log messages to a log file.
# If this value is omitted, `clipcatd` will disable logging to a file.
file_path = "/path/to/log/file"

# Emit log messages to systemd-journald.
emit_journald = true

# Emit log messages to stdout.
emit_stdout = false

# Emit log messages to stderr.
emit_stderr = false

# Log level.
level = "INFO"

[watcher]
# Enable watching the X11/Wayland clipboard selection.
# This is the standard clipboard - content copied with Ctrl+C / Ctrl+V (or Cmd+C / Cmd+V on macOS).
enable_clipboard = true

# Enable watching the X11/Wayland primary selection.
# This is the "primary" selection - text highlighted with mouse selection.
# In X11, there are three selections: clipboard, primary, and secondary.
# - Primary: text highlighted with mouse (paste with middle mouse button)
# - Secondary: less commonly used, rarely used in practice
# - Clipboard: standard clipboard (paste with Ctrl+V)
enable_primary = true

# Ignore clips that match any of the MIME types.
sensitive_mime_types = ["x-kde-passwordManagerHint"]

# Ignore text clips that match any of the provided regular expressions.
# The regular expression engine is powered by https://github.com/rust-lang/regex.
denied_text_regex_patterns = []

# Ignore text clips with a length less than or equal to `filter_text_min_length`, in characters (Unicode scalar value), not bytes.
filter_text_min_length = 1

# Ignore text clips with a length greater than `filter_text_max_length`, in characters (Unicode scalar value), not bytes.
filter_text_max_length = 20000000

# Enable or disable capturing images.
capture_image = true

# Ignore image clips with a size greater than `filter_image_max_size`, in bytes.
filter_image_max_size = 5242880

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
# If this value is omitted, `clipcatd` will place the socket in `$XDG_RUNTIME_DIR/clipcat/grpc.sock`.
local_socket = "/run/user/<user-id>/clipcat/grpc.sock"

[dbus]
# Enable D-Bus.
enable = true

# Specify the identifier for the current `clipcat` instance.
# The D-Bus service name will appear as "org.clipcat.clipcat.instance-0".
# If the identifier is not provided, the D-Bus service name will appear as "org.clipcat.clipcat".
identifier = "instance-0"

[desktop_notification]
# Enable desktop notifications.
enable = true

# Path for an icon; the given icon will be displayed in the desktop notification,
# if your desktop notification server supports showing an icon.
# If this value is not provided, the default value `accessories-clipboard` will be used.
icon = "/path/to/the/icon"

# Timeout duration in milliseconds.
# This sets the time from when the notification is displayed until it is closed by the notification server.
timeout_ms = 2000

# Define the length of long plaintext.
# If the length of plaintext is greater than or equal to `long_plaintext_length`,
# a desktop notification will be emitted.
# If this value is 0, no desktop notification will be emitted for long plaintext.
long_plaintext_length = 2000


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
# "/run/user/<user-id>/clipcat/grpc.sock".
# It connects via HTTP if `server_endpoint` is a URL, like: "http://127.0.0.1:45045".
server_endpoint = "/run/user/<user-id>/clipcat/grpc.sock"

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
# "/run/user/<user-id>/clipcat/grpc.sock".
# It connects via HTTP if `server_endpoint` is a URL, like: "http://127.0.0.1:45045".
server_endpoint = "/run/user/<user-id>/clipcat/grpc.sock"

# The default finder to invoke when no "--finder=<finder>" option is provided.
finder = "rofi"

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

```

</details>

## Integration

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
    <summary>Integrating with <a href="https://i3wm.org/" target="_blank">i3 Window Manager</a></summary>

For `i3` window manager users, it is useful to integrate `clipcat` with `i3`.

Add the following options to your `i3` configuration file (`$XDG_CONFIG_HOME/i3/config`):

```text

exec_always --no-startup-id clipcatd # start clipcatd at startup

set $launcher-clipboard-insert clipcat-menu insert
set $launcher-clipboard-remove clipcat-menu remove

bindsym $mod+p exec $launcher-clipboard-insert
bindsym $mod+o exec $launcher-clipboard-remove

```

> [!Note] You can use `rofi`, `dmenu` or `fuzzel` as the default finder.

</details>

<details>
    <summary>Integrating with <a href="http://leftwm.org/" target="_blank">LeftWM</a></summary>

For `leftwm` users, it is useful to integrate `clipcat` with `leftwm`.

Add the following keybindings to your `leftwm` configuration file (`$XDG_CONFIG_HOME/leftwm/config.ron`):

```ron
(
    /* other configurations */
    keybind: [
        /* select clip from clipboard */
        (command: Execute, value: "clipcat-menu insert", modifier: ["modkey"], key: "p"),
        (command: Execute, value: "clipcat-menu remove", modifier: ["modkey"], key: "o"),
        /* other configurations */
    ],
    /* other configurations */
)
```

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

<details>
    <summary>Starting <b>clipcatd</b> with <a href="https://systemd.io/" target="_blank">systemd</a></summary>

Put the following snippet in `$XDG_CONFIG_HOME/systemd/user/clipcat.service`:

```text
[Unit]
Description=Clipcat Daemon
PartOf=graphical-session.target

[Install]
WantedBy=graphical-session.target

[Service]
# NOTE: We assume that your `clipcatd` is located at `/usr/bin/clipcatd`.
ExecStartPre=/bin/rm -f %t/clipcat/grpc.sock
ExecStart=/usr/bin/clipcatd --no-daemon --replace
Restart=on-failure
Type=simple
```

Enable and start `clipcat` with the following commands:

```bash
systemctl --user daemon-reload
systemctl --user enable clipcat.service
systemctl --user start clipcat.service
systemctl --user status clipcat.service
```

</details>

## Programs in this Repository

- `clipcatd`: The `clipcat` server (daemon).
- `clipcatctl`: The `clipcat` client that provides a command line interface.
- `clipcat-menu`: The `clipcat` client that utilizes a built-in or external finder to select clips.

- `clipcat-notify`: A tool for monitoring clipboard events. It watches the clipboard and exits when a change is detected, returning an exit code of 0 for success and 1 for errors.

> [!Note]
> `clipcat-notify` is a standalone tool that does NOT read the `clipcatd.toml` configuration file. By default, it monitors all clipboard selections (clipboard, primary, and secondary). Use command-line flags to filter which selections to watch:
>
> - `--no-clipboard`: Don't watch the clipboard selection
> - `--no-primary`: Don't watch the primary selection
> - `--no-secondary`: Don't watch the secondary selection
>
> Example: `clipcat-notify --no-primary` to only watch the clipboard selection.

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
