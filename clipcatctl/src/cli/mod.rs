mod doctor;
mod output;
mod session;
mod tail;

use std::{io::Write, path::PathBuf};

use clap::{CommandFactory, Parser, Subcommand};
use clipcat_base::ClipboardKind;
use snafu::ResultExt;
use tokio::runtime::Runtime;

use self::{
    output::{OutputFormat, RenderJson, VersionOutput},
    session::Session,
};
use crate::{
    config::{self, Config},
    error::{self, Error},
    shadow,
};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, clap::ValueEnum)]
pub enum OutputFormatArg {
    #[default]
    Text,
    Json,
}

impl From<OutputFormatArg> for OutputFormat {
    fn from(value: OutputFormatArg) -> Self {
        match value {
            OutputFormatArg::Text => Self::Text,
            OutputFormatArg::Json => Self::Json,
        }
    }
}

#[derive(Parser)]
#[command(
    name = clipcat_base::CTL_PROGRAM_NAME,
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
        env = "CLIPCATCTL_CONFIG_FILE_PATH",
        help = "Specify a configuration file"
    )]
    config_file: Option<PathBuf>,

    #[clap(
        long = "server-endpoint",
        env = "CLIPCATCTL_SERVER_ENDPOINT",
        help = "Specify a server endpoint"
    )]
    server_endpoint: Option<http::Uri>,

    #[clap(long = "log-level", env = "CLIPCATCTL_LOG_LEVEL", help = "Specify a log level")]
    log_level: Option<tracing::Level>,

    #[clap(
        long = "output-format",
        global = true,
        value_enum,
        default_value_t = OutputFormatArg::Text,
        help = "Output format"
    )]
    output_format: OutputFormatArg,

    #[clap(long = "json", global = true, help = "Alias for `--output-format json`")]
    json: bool,
}

#[derive(Clone, Subcommand)]
pub enum Commands {
    #[clap(about = "Print the client and server version information")]
    Version {
        #[clap(long = "client", help = "If true, shows client version only (no server required).")]
        client: bool,
    },

    #[clap(about = "Output shell completion code for the specified shell (bash, elvish, fish, \
                    powershell, zsh, nushell)")]
    Completions { shell: clipcat_cli::completions::Shell },

    #[clap(about = "Manage configuration file")]
    Config {
        #[clap(subcommand)]
        command: ConfigCommand,
    },

    #[clap(about = "Show resolved settings and server health")]
    Doctor,

    #[clap(about = "Insert new clip into clipboard")]
    Insert {
        #[clap(
            long = "kinds",
            short = 'k',
            default_value = "clipboard",
            help = "Specify which clipboard to insert (\"clipboard\", \"primary\", \"secondary\")"
        )]
        kinds: Vec<ClipboardKind>,

        data: String,
    },

    #[clap(aliases = &["cut"], about = "Loads file into clipboard")]
    Load {
        #[clap(
            long = "kinds",
            short = 'k',
            default_value = "clipboard",
            help = "Specify which clipboard to insert (\"clipboard\", \"primary\", \"secondary\")"
        )]
        kinds: Vec<ClipboardKind>,

        #[clap(
            long = "mime",
            short = 'm',
            default_value = "text/plain; charset=utf-8",
            help = "Specify the MIME type of the content"
        )]
        mime: mime::Mime,

        #[clap(long = "file", short = 'f')]
        file_path: Option<PathBuf>,
    },

    #[clap(aliases = &["paste"], about = "Paste content of current clipboard into file")]
    Save {
        #[clap(
            long = "kind",
            short = 'k',
            default_value = "clipboard",
            help = "Specify which clipboard to extract (\"clipboard\", \"primary\", \"secondary\")"
        )]
        kind: ClipboardKind,

        #[clap(long = "file", short = 'f')]
        file_path: Option<PathBuf>,
    },

    #[clap(about = "Print clip with <id>")]
    Get {
        #[clap(value_parser = parse_hex)]
        id: Option<u64>,
    },

    #[clap(
        aliases = &["ls"],
        about = "Print history of clipboard"
    )]
    List {
        #[clap(long)]
        no_id: bool,
    },

    #[clap(about = "Print most recent clipboard entries, oldest first; `-f` to follow")]
    Tail {
        #[clap(long)]
        no_id: bool,

        #[clap(
            long = "lines",
            short = 'n',
            default_value = "10",
            help = "Print the most recent N entries (oldest of those first)"
        )]
        lines: u64,

        #[clap(
            long = "follow",
            short = 'f',
            help = "Follow new clipboard entries; reconnects on clipcatd restart"
        )]
        follow: bool,
    },

    #[clap(about = "Update clip with <id>")]
    Update {
        #[clap(value_parser = parse_hex)]
        id: u64,
        data: String,
    },

    #[clap(about = "Edit clip with <id>")]
    Edit {
        #[clap(env = "EDITOR", long = "editor", short = 'e')]
        editor: String,

        #[clap(value_parser= parse_hex )]
        id: u64,
    },

    #[clap(
        aliases = &["rm", "delete", "del"],
        about = "Remove clips with [ids]"
    )]
    Remove { ids: Vec<String> },

    #[clap(name = "promote", about = "Replace content of clipboard with clip with <id>")]
    Mark {
        #[clap(
            long = "kinds",
            short = 'k',
            default_value = "clipboard",
            help = "Specify which clipboard to insert (\"clipboard\", \"primary\", \"secondary\")"
        )]
        kinds: Vec<ClipboardKind>,

        #[clap(value_parser = parse_hex )]
        id: u64,
    },

    #[clap(
        aliases = &["remove-all"],
        about = "Remove all clips in clipboard"
    )]
    Clear,

    #[clap(
        aliases = &["count", "len"],
        about = "Print length of clipboard history"
    )]
    Length,

    #[clap(aliases = &["enable"], about = "Enable clipboard watcher")]
    EnableWatcher,

    #[clap(aliases = &["disable"], about = "Disable clipboard watcher")]
    DisableWatcher,

    #[clap(aliases = &["toggle"], about = "Toggle clipboard watcher")]
    ToggleWatcher,

    #[clap(aliases = &["watcher-state"], about = "Get clipboard watcher state")]
    GetWatcherState,
}

#[derive(Clone, Subcommand)]
pub enum ConfigCommand {
    #[clap(about = "Print the current effective configuration")]
    Show,

    #[clap(about = "Print the raw configuration file contents")]
    Cat,

    #[clap(name = "default", about = "Print the built-in default configuration template")]
    DefaultTemplate,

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
    fn default() -> Self { Self::parse() }
}

impl Cli {
    fn run_config_command(
        &self,
        command: &ConfigCommand,
        format: OutputFormat,
    ) -> Result<i32, Error> {
        match command {
            ConfigCommand::Show => {
                let config = self.load_config()?;
                if matches!(format, OutputFormat::Json) {
                    let value = serde_json::to_value(&config).context(error::SerializeJsonSnafu)?;
                    value.print_json()?;
                } else {
                    let toml =
                        toml::to_string_pretty(&config).context(error::SerializeConfigSnafu)?;
                    std::io::stdout()
                        .write_all(toml.as_bytes())
                        .context(error::WriteStdoutSnafu)?;
                }
            }
            ConfigCommand::Cat => {
                let path = self
                    .config_file
                    .as_ref()
                    .map_or_else(Config::search_config_file_path, Clone::clone);
                let data =
                    std::fs::read(&path).context(error::ReadConfigFileSnafu { filename: path })?;
                std::io::stdout().write_all(&data).context(error::WriteStdoutSnafu)?;
                if !data.ends_with(b"\n") {
                    std::io::stdout().write_all(b"\n").context(error::WriteStdoutSnafu)?;
                }
            }
            ConfigCommand::DefaultTemplate => {
                std::io::stdout()
                    .write_all(config::DEFAULT_CONFIG_TOML)
                    .context(error::WriteStdoutSnafu)?;
            }
            ConfigCommand::Path => {
                let path = self
                    .config_file
                    .as_ref()
                    .map_or_else(Config::search_config_file_path, Clone::clone);
                if matches!(format, OutputFormat::Json) {
                    serde_json::json!({ "path": path.display().to_string() }).print_json()?;
                } else {
                    std::io::stdout()
                        .write_all(format!("{}\n", path.display()).as_bytes())
                        .context(error::WriteStdoutSnafu)?;
                }
            }
            ConfigCommand::Check => {
                let path = self
                    .config_file
                    .as_ref()
                    .map_or_else(Config::search_config_file_path, Clone::clone);
                let report =
                    config::validate_file(&path).map_err(|source| Error::Config { source })?;
                if matches!(format, OutputFormat::Json) {
                    serde_json::json!({
                        "path": path.display().to_string(),
                        "ok": !report.has_errors(),
                        "errors": report.error_count(),
                        "lines": report.lines(),
                    })
                    .print_json()?;
                } else {
                    let mut out = std::io::stdout();
                    for line in report.lines() {
                        out.write_all(line.as_bytes()).context(error::WriteStdoutSnafu)?;
                        out.write_all(b"\n").context(error::WriteStdoutSnafu)?;
                    }
                }
                if report.has_errors() {
                    return Err(Error::ConfigValidation {
                        filename: path,
                        errors: report.error_count(),
                    });
                }
            }
            ConfigCommand::Init { force } => {
                let path =
                    self.config_file.as_ref().map_or_else(Config::default_path, Clone::clone);
                init_config_file(&path, *force)?;
                if matches!(format, OutputFormat::Json) {
                    serde_json::json!({
                        "path": path.display().to_string(),
                        "initialized": true,
                    })
                    .print_json()?;
                } else {
                    std::io::stdout()
                        .write_all(
                            format!("Configuration file written to {}\n", path.display())
                                .as_bytes(),
                        )
                        .context(error::WriteStdoutSnafu)?;
                }
            }
        }
        Ok(0)
    }

    fn load_config(&self) -> Result<Config, Error> {
        let (config_file, explicit) = self.config_file.as_ref().map_or_else(
            || (Config::search_config_file_path(), false),
            |path| (path.clone(), true),
        );

        let mut config = match Config::load(&config_file) {
            Ok(config) => config,
            Err(err) => {
                if !explicit && err.is_not_found() {
                    eprintln!(
                        "Warning: config file {} not found, using built-in defaults. Run `{} \
                         config init` to create one.",
                        config_file.display(),
                        clipcat_base::CTL_PROGRAM_NAME
                    );
                    Config::default()
                } else {
                    return Err(Error::Config { source: err });
                }
            }
        };

        if let Some(endpoint) = &self.server_endpoint {
            config.server_endpoint = endpoint.clone();
        }

        if let Some(log_level) = self.log_level {
            config.log.level = log_level;
        }

        Ok(config)
    }

    pub fn run(self) -> Result<i32, Error> {
        let client_version = Self::command().get_version().unwrap_or_default().to_string();
        let format = self.output_format();
        let config_path =
            self.config_file.as_ref().map_or_else(Config::search_config_file_path, Clone::clone);
        let config_exists = config_path.exists();

        match &self.commands {
            Some(Commands::Version { client }) if *client => {
                let report = VersionOutput {
                    client: client_version,
                    server: String::new(),
                    long_version: Self::command().render_long_version(),
                };
                output::render(format, &report)?;
                return Ok(0);
            }
            Some(Commands::Completions { shell }) => {
                let mut app = Self::command();
                let bin_name = app.get_name().to_string();
                shell.generate(&mut app, &bin_name, &mut std::io::stdout());
                return Ok(0);
            }
            Some(Commands::Config { command }) => {
                return self.run_config_command(command, format);
            }
            _ => {}
        }

        let config = self.load_config()?;
        config.log.registry();

        Runtime::new().context(error::InitializeTokioRuntimeSnafu)?.block_on(async move {
            match self.commands {
                Some(Commands::Doctor) => {
                    doctor::run(&config, &config_path, config_exists, &client_version, format).await
                }
                commands => Self::execute(commands, config, client_version, format).await,
            }
        })
    }

    async fn execute(
        commands: Option<Commands>,
        config: Config,
        client_version: String,
        format: OutputFormat,
    ) -> Result<i32, Error> {
        let session = Session::connect(&config, format).await?;
        match commands {
            Some(Commands::Version { .. }) => {
                session.print_version(&client_version, &Self::command().render_long_version()).await
            }
            None => session.list(false).await,
            Some(Commands::List { no_id }) => session.list(no_id).await,
            Some(Commands::Get { id }) => session.get(id).await,
            Some(Commands::Tail { no_id, lines, follow }) => {
                session.tail(no_id, lines, follow).await
            }
            Some(Commands::Insert { kinds, data }) => session.insert(kinds, &data).await,
            Some(Commands::Length) => session.length().await,
            Some(Commands::Load { kinds, file_path, mime }) => {
                session.load(kinds, file_path, mime).await
            }
            Some(Commands::Save { file_path, kind }) => session.save(file_path, kind).await,
            Some(Commands::Remove { ids }) => session.remove(ids).await,
            Some(Commands::Clear) => session.clear().await,
            Some(Commands::Edit { id, editor }) => session.edit(id, editor).await,
            Some(Commands::Update { id, data }) => session.update(id, &data).await,
            Some(Commands::Mark { id, kinds }) => session.mark(id, kinds).await,
            Some(Commands::EnableWatcher) => session.enable_watcher().await,
            Some(Commands::DisableWatcher) => session.disable_watcher().await,
            Some(Commands::ToggleWatcher) => session.toggle_watcher().await,
            Some(Commands::GetWatcherState) => session.get_watcher_state().await,
            Some(Commands::Completions { .. } | Commands::Config { .. } | Commands::Doctor) => {
                Ok(0)
            }
        }
    }

    #[must_use]
    pub fn output_format(&self) -> OutputFormat {
        if self.json { OutputFormat::Json } else { self.output_format.into() }
    }

    #[must_use]
    pub fn json_output(&self) -> bool { matches!(self.output_format(), OutputFormat::Json) }
}

const fn parse_hex(src: &str) -> Result<u64, std::num::ParseIntError> {
    u64::from_str_radix(src, 16)
}

fn init_config_file(path: &std::path::Path, force: bool) -> Result<(), Error> {
    if path.exists() && !force {
        return Err(Error::ConfigFileExists { filename: path.to_path_buf() });
    }

    if let Ok(metadata) = std::fs::symlink_metadata(path)
        && metadata.file_type().is_symlink()
    {
        eprintln!(
            "Warning: removing existing symlink {} before writing config file.",
            path.display()
        );
        std::fs::remove_file(path)
            .context(error::InitConfigSnafu { filename: path.to_path_buf() })?;
    }

    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .context(error::InitConfigSnafu { filename: path.to_path_buf() })?;
    }
    std::fs::write(path, config::DEFAULT_CONFIG_TOML)
        .context(error::InitConfigSnafu { filename: path.to_path_buf() })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use clap::Parser;

    use super::{Cli, Commands, ConfigCommand, init_config_file};

    #[test]
    fn parse_config_show() {
        let cli = Cli::try_parse_from(["clipcatctl", "config", "show"]).unwrap();
        assert!(matches!(cli.commands, Some(Commands::Config { command: ConfigCommand::Show })));
    }

    #[test]
    fn parse_config_default() {
        let cli = Cli::try_parse_from(["clipcatctl", "config", "default"]).unwrap();
        assert!(matches!(
            cli.commands,
            Some(Commands::Config { command: ConfigCommand::DefaultTemplate })
        ));
    }

    #[test]
    fn parse_config_cat() {
        let cli = Cli::try_parse_from(["clipcatctl", "config", "cat"]).unwrap();
        assert!(matches!(cli.commands, Some(Commands::Config { command: ConfigCommand::Cat })));
    }

    #[test]
    fn parse_config_path() {
        let cli = Cli::try_parse_from(["clipcatctl", "config", "path"]).unwrap();
        assert!(matches!(cli.commands, Some(Commands::Config { command: ConfigCommand::Path })));
    }

    #[test]
    fn parse_config_init_force() {
        let cli = Cli::try_parse_from(["clipcatctl", "config", "init", "--force"]).unwrap();
        assert!(matches!(
            cli.commands,
            Some(Commands::Config { command: ConfigCommand::Init { force: true } })
        ));
    }

    #[test]
    fn parse_global_json_flag() {
        let cli = Cli::try_parse_from(["clipcatctl", "--json", "list"]).unwrap();
        assert!(cli.json);
        assert!(matches!(cli.commands, Some(Commands::List { no_id: false })));
    }

    #[test]
    fn parse_global_output_format_flag() {
        let cli = Cli::try_parse_from(["clipcatctl", "--output-format", "json", "list"]).unwrap();
        assert_eq!(cli.output_format, super::OutputFormatArg::Json);
        assert!(matches!(cli.commands, Some(Commands::List { no_id: false })));
    }

    #[test]
    fn parse_config_check() {
        let cli = Cli::try_parse_from(["clipcatctl", "config", "check"]).unwrap();
        assert!(matches!(cli.commands, Some(Commands::Config { command: ConfigCommand::Check })));
    }

    #[test]
    fn parse_doctor() {
        let cli = Cli::try_parse_from(["clipcatctl", "doctor"]).unwrap();
        assert!(matches!(cli.commands, Some(Commands::Doctor)));
    }

    #[test]
    fn parse_doctor_json() {
        let cli = Cli::try_parse_from(["clipcatctl", "--json", "doctor"]).unwrap();
        assert!(cli.json);
        assert!(matches!(cli.commands, Some(Commands::Doctor)));
    }

    #[test]
    fn init_config_file_replaces_symlink() {
        let dir = tempfile::tempdir().expect("tempdir");
        let target = dir.path().join("target.toml");
        std::fs::write(&target, b"old").unwrap();
        let link = dir.path().join("clipcatctl.toml");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        init_config_file(&link, true).unwrap();
        assert!(!std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
        let content = std::fs::read(&link).unwrap();
        assert_eq!(content, crate::config::DEFAULT_CONFIG_TOML);
    }
}
