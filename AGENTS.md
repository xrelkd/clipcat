# AGENTS.md

Guidance for agentic coding assistants in this Clipcat repo.

## Read First

- **[conventions.md](conventions.md)** — Rust coding standards (source of truth for style/lints)
- **[CONTRIBUTING.md](CONTRIBUTING.md)** — workflow/commit conventions
- For codebase facts, prefer executable config over prose: `Cargo.toml`, `flake.nix`, `devshell/*.nix`, `.github/workflows/*.yaml`, `rust-toolchain.toml`.

## Environment (Nix-first)

- This repo uses a Nix flake; prefer Nix for building/testing to match CI/tooling.
- Recommended: `nix develop` (or `direnv allow` via `.envrc`) before running Rust commands.
- CI-style commands: `nix develop --command cargo fmt --all -- --check`, `nix develop --command cargo clippy-all`, `nix develop --command cargo nextest-all --release`.
- In the Nix devshell, prefer wrappers when available: `cargo-clippy-all`, `cargo-nextest-all`, `cargo-test-all` (they include the right workspace flags; Linux tests run under a clipboard/X11/Wayland test wrapper).
- If Nix is unavailable, use system toolchain: Rust `stable` (see `rust-toolchain.toml`, MSRV in `Cargo.toml` is 1.99) + `cargo-nextest` + `protobuf` (`protoc`) + `pkg-config`. On Linux, clipboard tests may require `xvfb-run`/a Wayland session; use the Nix devshell if local setup is painful.

## Build / Test / Lint Commands

```bash
# Build
cargo build
cargo build --release
cargo build -p <package>                  # e.g. clipcatd, clipcatctl, crates/client -> clipcat-client package name

# Test (nextest preferred; CI uses it)
cargo nextest run
cargo nextest run --release
cargo nextest run -p <package>            # focused package
cargo nextest run -p <package> <testname> # focused test (name filter)

# Quality (order matters)
cargo fmt
cargo clippy --fix                        # Fix warnings
cargo clippy --all-targets --all-features # or cargo-clippy-all in nix devshell
cargo check
cargo nextest run
```

> Fix lints/format issues in the same commit as the change (no lint-only follow-up commits).

## Critical Conventions

- **Error handling**: Use SNAFU. No `unwrap()` in production.
- **Lint suppression**: Use `#[expect(...)]` with a reason, NOT `#[allow(...)]`
- **Import ordering**: std → third-party → self:: → crate:: (4-group)
- **Derive ordering**: std types → third-party, alphabetical within each group
- **No glob imports**: Never use `use foo::*`
- **unsafe**: Requires `#[expect(unsafe_code, reason = "...")]`

## Project Structure

| Component          | Type   | Description                                                       |
| ------------------ | ------ | ----------------------------------------------------------------- |
| `clipcatd`         | Binary | Daemon (server)                                                   |
| `clipcatctl`       | Binary | CLI client                                                        |
| `clipcat-menu`     | Binary | Menu client with finders                                          |
| `clipcat-notify`   | Binary | Clipboard monitor tool                                            |
| `clipcat-gui`      | Binary | GUI client (Linux-only): system tray and clipboard manager window |
| `crates/server`    | Lib    | gRPC server                                                       |
| `crates/client`    | Lib    | gRPC client                                                       |
| `crates/clipboard` | Lib    | Clipboard operations                                              |
| `crates/proto`     | Lib    | Protocol buffer definitions                                       |
| `crates/base`      | Lib    | Common types                                                      |
| `crates/cli`       | Lib    | CLI utilities                                                     |

## Branch & Commit Convention

- **Base branch**: `develop` (not `main` for features)
- **Branch prefixes**: `feat/*`, `fix/*`, `release/*`, `ci/*`
- **Commits**: One scope per commit. Format: `<type>(<scope>): <description>`
- **Scopes**: `clipcatd`, `clipcatctl`, `clipcat-menu`, `clipcat-notify`, `clipcat-gui`, `crates/base`, `crates/cli`, `crates/client`, `crates/clipboard`, `crates/proto`, `crates/server`, `actions`, `nix`

## Required Tools (Non-Nix)

If not using Nix, install manually:

- Rust 1.99+ (check `rust-toolchain.toml`)
- cargo-nextest
- protobuf compiler (protoc)
- For tests on Linux: xvfb-run
