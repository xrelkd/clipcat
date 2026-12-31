use std::{io::Write, path::PathBuf, time::Duration};

use clap::{CommandFactory, Parser, Subcommand};
use clipcat_base::ClipboardKind;
use snafu::ResultExt;
use tokio::{io::AsyncReadExt, runtime::Runtime};

use crate::{
    backend::{self, BackendKind, ResolveInput},
    config::{self, Config, DirectCopyMode, Mode, OnUnavailable},
    error::{self, Error},
    shadow,
};

#[derive(Parser)]
#[command(
    name = clipcat_base::CLIP_PROGRAM_NAME,
    author,
    version,
    long_version = shadow::CLAP_LONG_VERSION,
    about,
    long_about = None
)]
pub struct Cli {
    #[clap(subcommand)]
    commands: Option<Commands>,

    #[clap(
        long = "config",
        short = 'c',
        env = "CLIPCAT_CLIP_CONFIG",
        help = "Specify a configuration file"
    )]
    config_file: Option<PathBuf>,

    #[clap(long = "mode", value_enum, env = "CLIPCAT_CLIP_MODE", help = "Backend selection mode")]
    mode: Option<Mode>,

    #[clap(
        long = "endpoint",
        env = "CLIPCAT_CLIP_ENDPOINT",
        help = "Daemon gRPC endpoint (http://... or unix socket path)"
    )]
    endpoint: Option<http::Uri>,

    #[clap(
        long = "ssh-endpoint",
        env = "CLIPCAT_CLIP_SSH_ENDPOINT",
        help = "Daemon endpoint used when SSH session is detected"
    )]
    ssh_endpoint: Option<http::Uri>,

    #[clap(
        long = "selection",
        global = true,
        env = "CLIPCAT_CLIP_SELECTION",
        help = "Clipboard selection/kind (clipboard|primary|secondary|c|p|s)"
    )]
    selection: Option<ClipboardKind>,

    #[clap(
        long = "timeout-ms",
        env = "CLIPCAT_CLIP_TIMEOUT_MS",
        help = "Daemon connect/request timeout in milliseconds"
    )]
    timeout_ms: Option<u64>,

    #[clap(
        long = "on-unavailable",
        value_enum,
        env = "CLIPCAT_CLIP_ON_UNAVAILABLE",
        help = "Behavior when daemon endpoint is unavailable"
    )]
    on_unavailable: Option<OnUnavailable>,

    #[clap(long = "log-level", env = "CLIPCAT_CLIP_LOG_LEVEL", help = "Specify a log level")]
    log_level: Option<tracing::Level>,

    #[clap(long = "json", global = true, help = "Output errors as JSON")]
    json: bool,
}

#[derive(Clone, Subcommand)]
pub enum Commands {
    #[clap(about = "Read data from stdin (or --text/--file) and copy to clipboard")]
    Copy {
        #[clap(long = "text", help = "Copy literal text instead of stdin")]
        text: Option<String>,

        #[clap(long = "file", short = 'f', help = "Copy file content instead of stdin")]
        file_path: Option<PathBuf>,

        #[clap(
            long = "mime",
            short = 'm',
            help = "MIME type of copied content (default: inferred from input; text/plain; \
                    charset=utf-8 for UTF-8 text)"
        )]
        mime: Option<String>,

        #[clap(
            long = "foreground",
            conflicts_with = "background",
            help = "Keep direct-copy process in foreground"
        )]
        foreground: bool,

        #[clap(
            long = "background",
            conflicts_with = "foreground",
            help = "Detach direct-copy process (default for direct copy)"
        )]
        background: bool,
    },

    #[clap(about = "Paste clipboard content to stdout (or --file)")]
    Paste {
        #[clap(long = "file", short = 'f', help = "Write output to file instead of stdout")]
        file_path: Option<PathBuf>,

        #[clap(long = "base64", help = "Encode output as base64")]
        base64: bool,

        #[clap(long = "show-mime", help = "Print MIME type to stderr")]
        show_mime: bool,
    },

    #[clap(about = "Show resolved backend decision and effective settings")]
    Doctor,

    #[clap(about = "Print the client version information")]
    Version,

    #[clap(about = "Output shell completion code for the specified shell (bash, elvish, fish, \
                    powershell, zsh, nushell)")]
    Completions { shell: clipcat_cli::completions::Shell },

    #[clap(about = "Manage configuration file")]
    Config {
        #[clap(subcommand)]
        command: ConfigCommand,
    },
}

#[derive(Clone, Subcommand)]
pub enum ConfigCommand {
    #[clap(about = "Print the current effective configuration")]
    Show,

    #[clap(about = "Print the raw configuration file contents")]
    Cat,

    #[clap(name = "default", about = "Print the built-in default configuration template")]
    Default,

    #[clap(about = "Print the resolved configuration file path")]
    Path,

    #[clap(about = "Validate the configuration file")]
    Check,

    #[clap(about = "Write the default configuration file")]
    Init {
        #[clap(long, help = "Overwrite existing file")]
        force: bool,
    },
}

impl Default for Cli {
    fn default() -> Self { Self::parse_compat() }
}

impl Cli {
    #[must_use]
    pub fn parse_compat() -> Self { Self::parse_from(normalize_compat_args(std::env::args())) }

    #[must_use]
    pub const fn json_output(&self) -> bool { self.json }

    /// # Errors
    pub fn run(self) -> Result<i32, Error> {
        match &self.commands {
            Some(Commands::Version) => {
                print_only_client_version()?;
                Ok(0)
            }
            Some(Commands::Completions { shell }) => {
                let mut app = Self::command();
                let bin_name = app.get_name().to_string();
                shell.generate(&mut app, &bin_name, &mut std::io::stdout());
                Ok(0)
            }
            Some(Commands::Config { command }) => self.run_config_command(command),
            Some(Commands::Doctor) => self.run_doctor(),
            Some(Commands::Copy { .. } | Commands::Paste { .. }) | None => {
                self.run_runtime_command()
            }
        }
    }

    fn run_config_command(&self, command: &ConfigCommand) -> Result<i32, Error> {
        match command {
            ConfigCommand::Show => {
                let config = self.load_config()?;
                let toml = toml::to_string_pretty(&config).context(error::SerializeConfigSnafu)?;
                std::io::stdout().write_all(toml.as_bytes()).context(error::WriteStdoutSnafu)?;
            }
            ConfigCommand::Cat => {
                let path = self
                    .config_file
                    .as_ref()
                    .map_or_else(Config::search_config_file_path, Clone::clone);
                let data = std::fs::read(&path)
                    .with_context(|_| error::ReadFileSnafu { file_path: path.clone() })?;
                std::io::stdout().write_all(&data).context(error::WriteStdoutSnafu)?;
                if !data.ends_with(b"\n") {
                    std::io::stdout().write_all(b"\n").context(error::WriteStdoutSnafu)?;
                }
            }
            ConfigCommand::Default => {
                std::io::stdout()
                    .write_all(config::DEFAULT_CONFIG_TOML)
                    .context(error::WriteStdoutSnafu)?;
            }
            ConfigCommand::Path => {
                let path = self
                    .config_file
                    .as_ref()
                    .map_or_else(Config::search_config_file_path, Clone::clone);
                std::io::stdout()
                    .write_all(format!("{}\n", path.display()).as_bytes())
                    .context(error::WriteStdoutSnafu)?;
            }
            ConfigCommand::Check => {
                let path = self
                    .config_file
                    .as_ref()
                    .map_or_else(Config::search_config_file_path, Clone::clone);
                let report = config::validate_file(&path)?;
                for line in report.lines() {
                    std::io::stdout()
                        .write_all(format!("{line}\n").as_bytes())
                        .context(error::WriteStdoutSnafu)?;
                }
                if report.has_errors() {
                    return Err(Error::ConfigValidation {
                        file_path: path,
                        errors: report.error_count(),
                    });
                }
            }
            ConfigCommand::Init { force } => {
                let path =
                    self.config_file.as_ref().map_or_else(Config::default_path, Clone::clone);
                init_config_file(&path, *force)?;
                std::io::stdout()
                    .write_all(format!("Initialized config: {}\n", path.display()).as_bytes())
                    .context(error::WriteStdoutSnafu)?;
            }
        }
        Ok(0)
    }

    fn run_doctor(self) -> Result<i32, Error> {
        let mut config = self.load_config()?;
        self.apply_overrides(&mut config);
        init_tracing(&config.log, config.log.level);

        let runtime = Runtime::new().context(error::InitializeTokioRuntimeSnafu)?;
        let resolved = runtime.block_on(
            ResolveInput {
                mode: config.mode,
                endpoint: config.endpoint.clone(),
                ssh_endpoint: config.ssh_endpoint.clone(),
                access_token: config.access_token(),
                grpc_max_message_size: config.grpc_max_message_size,
                timeout: Duration::from_millis(config.timeout_ms),
                on_unavailable: config.on_unavailable,
            }
            .resolve(),
        );

        let (backend, endpoint, reason) = match &resolved {
            Ok(resolved) => {
                let endpoint = resolved
                    .daemon
                    .as_ref()
                    .map_or_else(|| "(none)".to_owned(), |d| d.endpoint.to_string());
                (format!("{:?}", resolved.kind).to_lowercase(), endpoint, "ok".to_owned())
            }
            Err(err) => ("unresolved".to_owned(), "(none)".to_owned(), err.to_string()),
        };

        let report = format!(
            "mode: {:?}\nselection: {:?}\nssh_session: {}\nlocal_display: {}\nendpoint: \
             {}\nssh_endpoint: {}\ntimeout_ms: {}\non_unavailable: {:?}\nresolved_backend: \
             {}\nresolved_endpoint: {}\nresolution: {}\n",
            config.mode,
            config.selection,
            backend::is_ssh_session(),
            backend::direct::is_supported(),
            config.endpoint.as_deref().unwrap_or("(none)"),
            config.ssh_endpoint.as_deref().unwrap_or("(none)"),
            config.timeout_ms,
            config.on_unavailable,
            backend,
            endpoint,
            reason,
        );
        std::io::stdout().write_all(report.as_bytes()).context(error::WriteStdoutSnafu)?;
        Ok(0)
    }

    fn run_runtime_command(self) -> Result<i32, Error> {
        let Some(command) = self.commands.clone() else {
            Self::command().print_help().context(error::WriteStdoutSnafu)?;
            println!();
            return Ok(0);
        };

        let mut config = self.load_config()?;
        self.apply_overrides(&mut config);
        init_tracing(&config.log, config.log.level);

        let runtime = Runtime::new().context(error::InitializeTokioRuntimeSnafu)?;

        match command {
            Commands::Copy { text, file_path, mime, foreground, background } => {
                Self::run_copy_command(
                    &config, runtime, text, file_path, mime, foreground, background,
                )
            }
            Commands::Paste { file_path, base64, show_mime } => {
                Self::run_paste_command(&config, &runtime, file_path, base64, show_mime)
            }
            Commands::Version
            | Commands::Config { .. }
            | Commands::Completions { .. }
            | Commands::Doctor => Ok(0),
        }
    }

    fn resolve_backend(
        config: &Config,
        runtime: &Runtime,
    ) -> Result<backend::ResolvedBackend, Error> {
        runtime.block_on(
            ResolveInput {
                mode: config.mode,
                endpoint: config.endpoint.clone(),
                ssh_endpoint: config.ssh_endpoint.clone(),
                access_token: config.access_token(),
                grpc_max_message_size: config.grpc_max_message_size,
                timeout: Duration::from_millis(config.timeout_ms),
                on_unavailable: config.on_unavailable,
            }
            .resolve(),
        )
    }

    fn run_copy_command(
        config: &Config,
        runtime: Runtime,
        text: Option<String>,
        file_path: Option<PathBuf>,
        mime: Option<String>,
        foreground: bool,
        background: bool,
    ) -> Result<i32, Error> {
        let text_input = text.is_some();
        let data = runtime.block_on(read_input(text, file_path))?;
        let mime = match mime {
            Some(mime) => mime
                .parse::<mime::Mime>()
                .map_err(|source| Error::ParseMime { value: mime, source })?,
            None => infer_mime(&data, text_input),
        };
        let direct_copy_mode = if foreground {
            DirectCopyMode::Foreground
        } else if background {
            DirectCopyMode::Background
        } else {
            config.direct_copy_mode
        };

        let resolved = Self::resolve_backend(config, &runtime)?;
        match resolved.kind {
            BackendKind::Daemon => {
                let target = resolved.daemon.ok_or_else(|| Error::DaemonUnavailable {
                    reason: "daemon backend selected but no target resolved".to_owned(),
                })?;
                let _id = runtime.block_on(backend::daemon::copy(
                    &target,
                    &data,
                    mime,
                    config.selection,
                ))?;
                Ok(0)
            }
            BackendKind::Direct => {
                if !backend::direct::is_supported() {
                    return Err(Error::DirectUnavailable {
                        reason: "no desktop display detected (WAYLAND_DISPLAY/DISPLAY)".to_owned(),
                    });
                }
                drop(runtime);
                backend::direct::copy::copy(config.selection, &data, &mime, direct_copy_mode)?;
                Ok(0)
            }
        }
    }

    fn run_paste_command(
        config: &Config,
        runtime: &Runtime,
        file_path: Option<PathBuf>,
        base64: bool,
        show_mime: bool,
    ) -> Result<i32, Error> {
        let resolved = Self::resolve_backend(config, runtime)?;
        let output = match resolved.kind {
            BackendKind::Daemon => {
                let target = resolved.daemon.ok_or_else(|| Error::DaemonUnavailable {
                    reason: "daemon backend selected but no target resolved".to_owned(),
                })?;
                runtime.block_on(backend::daemon::paste(&target, config.selection))?
            }
            BackendKind::Direct => {
                if !backend::direct::is_supported() {
                    return Err(Error::DirectUnavailable {
                        reason: "no desktop display detected (WAYLAND_DISPLAY/DISPLAY)".to_owned(),
                    });
                }
                backend::direct::paste::paste(config.selection)?
            }
        };

        if show_mime {
            eprintln!("mime: {}", output.mime);
        }

        let data = if base64 { base64_encode(&output.data).into_bytes() } else { output.data };
        runtime.block_on(write_output(file_path, &data))?;
        Ok(0)
    }

    fn apply_overrides(&self, config: &mut Config) {
        if let Some(mode) = self.mode {
            config.mode = mode;
        }
        if let Some(endpoint) = &self.endpoint {
            config.endpoint = Some(endpoint.to_string());
        }
        if let Some(endpoint) = &self.ssh_endpoint {
            config.ssh_endpoint = Some(endpoint.to_string());
        }
        if let Some(selection) = self.selection {
            config.selection = selection;
        }
        if let Some(timeout_ms) = self.timeout_ms {
            config.timeout_ms = timeout_ms;
        }
        if let Some(on_unavailable) = self.on_unavailable {
            config.on_unavailable = on_unavailable;
        }
        if let Some(log_level) = self.log_level {
            config.log.level = log_level;
        }
    }

    fn load_config(&self) -> Result<Config, Error> {
        let config_path =
            self.config_file.as_ref().map_or_else(Config::search_config_file_path, Clone::clone);

        if config_path.exists() {
            let config = Config::load(&config_path)?;
            tracing::debug!("Load config from {}", config_path.display());
            Ok(config)
        } else {
            tracing::debug!("Config file not found, using defaults");
            Ok(Config::default())
        }
    }
}

fn print_only_client_version() -> Result<(), Error> {
    let client_version = Cli::command().get_version().unwrap_or_default().to_string();
    std::io::stdout()
        .write_all(Cli::command().render_long_version().as_bytes())
        .context(error::WriteStdoutSnafu)?;
    std::io::stdout()
        .write_all(format!("Client Version: {client_version}\n").as_bytes())
        .context(error::WriteStdoutSnafu)?;
    Ok(())
}

fn init_config_file(path: &std::path::Path, force: bool) -> Result<(), Error> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|_| error::WriteFileSnafu { file_path: parent.to_path_buf() })?;
    }
    if path.exists() && !force {
        return Err(Error::ConfigFileExists { file_path: path.to_path_buf() });
    }
    std::fs::write(path, config::DEFAULT_CONFIG_TOML)
        .with_context(|_| error::WriteFileSnafu { file_path: path.to_path_buf() })
}

async fn read_input(text: Option<String>, file_path: Option<PathBuf>) -> Result<Vec<u8>, Error> {
    if let Some(text) = text {
        return Ok(text.into_bytes());
    }
    if let Some(file_path) = file_path {
        return tokio::fs::read(&file_path)
            .await
            .with_context(|_| error::ReadFileSnafu { file_path });
    }

    let mut buf = Vec::new();
    let mut stdin = tokio::io::stdin();
    let _n = stdin.read_to_end(&mut buf).await.context(error::ReadStdinSnafu)?;
    Ok(buf)
}

async fn write_output(file_path: Option<PathBuf>, data: &[u8]) -> Result<(), Error> {
    if let Some(file_path) = file_path {
        return tokio::fs::write(&file_path, data)
            .await
            .with_context(|_| error::WriteFileSnafu { file_path });
    }

    let mut stdout = tokio::io::stdout();
    tokio::io::AsyncWriteExt::write_all(&mut stdout, data)
        .await
        .context(error::WriteStdoutSnafu)?;
    tokio::io::AsyncWriteExt::flush(&mut stdout).await.context(error::WriteStdoutSnafu)?;
    Ok(())
}

fn init_tracing(log_config: &clipcat_cli::config::LogConfig, fallback_level: tracing::Level) {
    use tracing_subscriber::{fmt, layer::SubscriberExt, util::SubscriberInitExt};

    let level_filter = tracing_subscriber::filter::LevelFilter::from_level(fallback_level);
    let file_layer = log_config.file_path.as_ref().and_then(|path| {
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .ok()
            .map(|file| fmt::layer().with_ansi(false).with_writer(file))
    });
    let journald_layer = log_config
        .emit_journald
        .then(|| tracing_journald::layer().ok())
        .flatten()
        .map(|layer| layer.with_syslog_identifier(clipcat_base::CLIP_PROGRAM_NAME.to_string()));

    tracing_subscriber::registry().with(level_filter).with(file_layer).with(journald_layer).init();
}

fn infer_mime(data: &[u8], text_input: bool) -> mime::Mime {
    if text_input {
        return mime::TEXT_PLAIN_UTF_8;
    }
    if simdutf8::basic::from_utf8(data).is_ok() {
        mime::TEXT_PLAIN_UTF_8
    } else {
        mime::APPLICATION_OCTET_STREAM
    }
}

fn base64_encode(data: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b0 = chunk[0];
        let b1 = chunk.get(1).copied().unwrap_or(0);
        let b2 = chunk.get(2).copied().unwrap_or(0);
        out.push(char::from(ALPHABET[usize::from(b0 >> 2)]));
        out.push(char::from(ALPHABET[usize::from(((b0 & 0b0000_0011) << 4) | (b1 >> 4))]));
        if chunk.len() >= 2 {
            out.push(char::from(ALPHABET[usize::from(((b1 & 0b0000_1111) << 2) | (b2 >> 6))]));
        } else {
            out.push('=');
        }
        if chunk.len() == 3 {
            out.push(char::from(ALPHABET[usize::from(b2 & 0b0011_1111)]));
        } else {
            out.push('=');
        }
    }
    out
}

fn normalize_compat_args<I, T>(args: I) -> Vec<String>
where
    I: IntoIterator<Item = T>,
    T: Into<String>,
{
    args.into_iter()
        .map(Into::into)
        .map(|arg| match arg.as_str() {
            "-o" | "-out" => "paste".to_owned(),
            "-i" | "-in" => "copy".to_owned(),
            "-selection" | "-sel" => "--selection".to_owned(),
            _ => arg,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use clap::Parser;

    use super::{Cli, Commands, ConfigCommand};

    #[test]
    fn parse_copy_with_text() {
        let cli = Cli::try_parse_from(["clipcat-clip", "copy", "--text", "hello"]).unwrap();
        match cli.commands {
            Some(Commands::Copy { text, .. }) => assert_eq!(text.as_deref(), Some("hello")),
            _ => panic!("expected copy command"),
        }
    }

    #[test]
    fn parse_paste_command() {
        let cli = Cli::try_parse_from(["clipcat-clip", "paste"]).unwrap();
        assert!(matches!(cli.commands, Some(Commands::Paste { .. })));
    }

    #[test]
    fn parse_completions_command() {
        let cli = Cli::try_parse_from(["clipcat-clip", "completions", "zsh"]).unwrap();
        assert!(matches!(cli.commands, Some(Commands::Completions { .. })));
    }

    #[test]
    fn parse_config_path_command() {
        let cli = Cli::try_parse_from(["clipcat-clip", "config", "path"]).unwrap();
        match cli.commands {
            Some(Commands::Config { command }) => assert!(matches!(command, ConfigCommand::Path)),
            _ => panic!("expected config command"),
        }
    }

    #[test]
    fn parse_doctor_command() {
        let cli = Cli::try_parse_from(["clipcat-clip", "doctor"]).unwrap();
        assert!(matches!(cli.commands, Some(Commands::Doctor)));
    }

    #[test]
    fn parse_mode_and_endpoint_flags() {
        let cli = Cli::try_parse_from([
            "clipcat-clip",
            "--mode",
            "daemon",
            "--endpoint",
            clipcat_base::DEFAULT_CLIP_SSH_FORWARD_ENDPOINT,
            "paste",
        ])
        .unwrap();
        assert_eq!(cli.mode, Some(crate::config::Mode::Daemon));
        assert!(cli.endpoint.is_some());
    }

    #[test]
    fn init_config_file_writes_template() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("clipcat-clip.toml");
        super::init_config_file(&path, false).unwrap();
        let content = std::fs::read_to_string(&path).unwrap();
        assert!(content.contains("mode = \"auto\""));
    }

    #[test]
    fn init_config_file_refuses_overwrite_without_force() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("clipcat-clip.toml");
        super::init_config_file(&path, false).unwrap();
        let err = super::init_config_file(&path, false).unwrap_err();
        assert!(matches!(err, crate::error::Error::ConfigFileExists { .. }));
    }

    #[test]
    fn parse_xclip_style_paste_args() {
        let cli = Cli::try_parse_from(super::normalize_compat_args([
            "clipcat-clip",
            "-selection",
            "clipboard",
            "-o",
        ]))
        .unwrap();
        assert!(matches!(cli.commands, Some(Commands::Paste { .. })));
        assert_eq!(cli.selection, Some(clipcat_base::ClipboardKind::Clipboard));
    }

    #[test]
    fn parse_xclip_style_copy_args() {
        let cli = Cli::try_parse_from(super::normalize_compat_args([
            "clipcat-clip",
            "-i",
            "-selection",
            "primary",
        ]))
        .unwrap();
        assert!(matches!(cli.commands, Some(Commands::Copy { .. })));
        assert_eq!(cli.selection, Some(clipcat_base::ClipboardKind::Primary));
    }

    #[test]
    fn parse_short_selection_names() {
        let cli = Cli::try_parse_from(["clipcat-clip", "--selection", "c", "paste"]).unwrap();
        assert_eq!(cli.selection, Some(clipcat_base::ClipboardKind::Clipboard));
        let cli = Cli::try_parse_from(["clipcat-clip", "--selection", "p", "paste"]).unwrap();
        assert_eq!(cli.selection, Some(clipcat_base::ClipboardKind::Primary));
        let cli = Cli::try_parse_from(["clipcat-clip", "--selection", "s", "paste"]).unwrap();
        assert_eq!(cli.selection, Some(clipcat_base::ClipboardKind::Secondary));
    }

    #[test]
    fn parse_paste_base64_and_show_mime() {
        let cli =
            Cli::try_parse_from(["clipcat-clip", "paste", "--base64", "--show-mime"]).unwrap();
        match cli.commands {
            Some(Commands::Paste { file_path, base64, show_mime }) => {
                assert!(file_path.is_none());
                assert!(base64);
                assert!(show_mime);
            }
            _ => panic!("expected paste command"),
        }
    }

    #[test]
    fn infer_mime_detects_binary() {
        assert_eq!(super::infer_mime(b"hello", false), mime::TEXT_PLAIN_UTF_8);
        assert_eq!(super::infer_mime(&[0xff, 0xfe, 0x00], false), mime::APPLICATION_OCTET_STREAM);
        assert_eq!(super::infer_mime(&[0xff, 0xfe], true), mime::TEXT_PLAIN_UTF_8);
    }

    #[test]
    fn base64_encode_roundtrip_basic() {
        assert_eq!(super::base64_encode(b""), "");
        assert_eq!(super::base64_encode(b"f"), "Zg==");
        assert_eq!(super::base64_encode(b"foo"), "Zm9v");
        assert_eq!(super::base64_encode(b"hello"), "aGVsbG8=");
    }
}
