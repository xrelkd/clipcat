mod tail;

use std::{io::Write, num::ParseIntError, path::PathBuf};

use clap::{CommandFactory, Parser, Subcommand};
use clipcat_base::{ClipEntryMetadata, ClipboardKind, ClipboardWatcherState};
use clipcat_client::{Client, Clips as _, System, Watcher as _};
use clipcat_external_editor::ExternalEditor;
use snafu::ResultExt;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    runtime::Runtime,
};

use crate::{
    config::{self, Config},
    error::{self, Error},
    shadow,
};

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

        match &self.commands {
            Some(Commands::Version { client }) if *client => {
                std::io::stdout()
                    .write_all(Self::command().render_long_version().as_bytes())
                    .context(error::WriteStdoutSnafu)?;
                std::io::stdout()
                    .write_all(format!("Client Version: {client_version}\n").as_bytes())
                    .context(error::WriteStdoutSnafu)?;
                return Ok(0);
            }
            Some(Commands::Completions { shell }) => {
                let mut app = Self::command();
                let bin_name = app.get_name().to_string();
                shell.generate(&mut app, &bin_name, &mut std::io::stdout());
                return Ok(0);
            }
            Some(Commands::Config { command }) => {
                match command {
                    ConfigCommand::Show => {
                        let config = self.load_config()?;
                        let toml =
                            toml::to_string_pretty(&config).context(error::SerializeConfigSnafu)?;
                        std::io::stdout()
                            .write_all(toml.as_bytes())
                            .context(error::WriteStdoutSnafu)?;
                    }
                    ConfigCommand::Cat => {
                        let path = self
                            .config_file
                            .as_ref()
                            .map_or_else(Config::search_config_file_path, Clone::clone);
                        let data = std::fs::read(&path)
                            .context(error::ReadConfigFileSnafu { filename: path })?;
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
                        std::io::stdout()
                            .write_all(format!("{}\n", path.display()).as_bytes())
                            .context(error::WriteStdoutSnafu)?;
                    }
                    ConfigCommand::Check => {
                        let path = self
                            .config_file
                            .as_ref()
                            .map_or_else(Config::search_config_file_path, Clone::clone);
                        let report = config::validate_file(&path)
                            .map_err(|source| Error::Config { source })?;
                        let mut out = std::io::stdout();
                        for line in report.lines() {
                            out.write_all(line.as_bytes()).context(error::WriteStdoutSnafu)?;
                            out.write_all(b"\n").context(error::WriteStdoutSnafu)?;
                        }
                        if report.has_errors() {
                            return Err(Error::ConfigValidation {
                                filename: path,
                                errors: report.error_count(),
                            });
                        }
                    }
                    ConfigCommand::Init { force } => {
                        let path = self
                            .config_file
                            .as_ref()
                            .map_or_else(Config::default_path, Clone::clone);
                        init_config_file(&path, *force)?;
                        std::io::stdout()
                            .write_all(
                                format!("Configuration file written to {}\n", path.display())
                                    .as_bytes(),
                            )
                            .context(error::WriteStdoutSnafu)?;
                    }
                }
                return Ok(0);
            }
            _ => {}
        }

        let config = self.load_config()?;
        config.log.registry();

        Runtime::new().context(error::InitializeTokioRuntimeSnafu)?.block_on(Self::execute(
            self.commands,
            config,
            client_version,
        ))
    }

    async fn execute(
        commands: Option<Commands>,
        config: Config,
        client_version: String,
    ) -> Result<i32, Error> {
        let session = Session::connect(&config).await?;
        match commands {
            Some(Commands::Version { .. }) => session.print_version(&client_version).await,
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
            Some(Commands::Completions { .. } | Commands::Config { .. }) => Ok(0),
        }
    }
}

struct Session {
    client: Client,
    preview_length: usize,
    show_source_prefix: bool,
}

impl Session {
    async fn connect(config: &Config) -> Result<Self, Error> {
        let access_token = config.access_token();
        let client = Client::builder()
            .grpc_endpoint(config.server_endpoint.clone())
            .access_token(access_token)
            .max_decoding_message_size(config.grpc_max_message_size)
            .build()
            .await?;
        Ok(Self {
            client,
            preview_length: config.preview_length,
            show_source_prefix: config.show_source_prefix,
        })
    }

    async fn print_version(&self, client_version: &str) -> Result<i32, Error> {
        let server_version = self
            .client
            .get_version()
            .await
            .map_or_else(|_err| "unknown".to_string(), |version| version.to_string());
        let info = format!("Client Version: {client_version}\nServer Version: {server_version}\n");
        std::io::stdout()
            .write_all(Cli::command().render_long_version().as_bytes())
            .context(error::WriteStdoutSnafu)?;
        std::io::stdout().write_all(info.as_bytes()).context(error::WriteStdoutSnafu)?;
        Ok(0)
    }

    async fn list(&self, no_id: bool) -> Result<i32, Error> {
        print_list(&self.client, self.preview_length, no_id, self.show_source_prefix).await?;
        Ok(0)
    }

    async fn get(&self, id: Option<u64>) -> Result<i32, Error> {
        let data = if let Some(id) = id {
            self.client.get(id).await?.preview_information(None)
        } else {
            self.client
                .list(self.preview_length)
                .await?
                .into_iter()
                .find(|metadata| metadata.kind == ClipboardKind::Clipboard)
                .map_or_default(|metadata| metadata.preview)
        };
        println!("{data}");
        Ok(0)
    }

    async fn tail(&self, no_id: bool, lines: u64, follow: bool) -> Result<i32, Error> {
        tail::run(&self.client, self.preview_length, self.show_source_prefix, no_id, lines, follow)
            .await
    }

    async fn insert(&self, kinds: Vec<ClipboardKind>, data: &str) -> Result<i32, Error> {
        for kind in normalize_kinds(kinds) {
            let _id = self.client.insert(data.as_bytes(), mime::TEXT_PLAIN_UTF_8, kind).await?;
        }
        Ok(0)
    }

    async fn load(
        &self,
        kinds: Vec<ClipboardKind>,
        file_path: Option<PathBuf>,
        mime: mime::Mime,
    ) -> Result<i32, Error> {
        let (data, mime) = load_file_or_read_stdin(file_path, mime).await?;
        for kind in normalize_kinds(kinds) {
            let _id = self.client.insert(&data, mime.clone(), kind).await?;
        }
        Ok(0)
    }

    async fn save(&self, file_path: Option<PathBuf>, kind: ClipboardKind) -> Result<i32, Error> {
        let data = self.client.get_current_clip(kind).await?.encoded()?;
        save_file_or_write_stdout(file_path, data).await?;
        Ok(0)
    }

    async fn length(&self) -> Result<i32, Error> {
        println!("{len}", len = self.client.length().await?);
        Ok(0)
    }

    async fn remove(&self, ids: Vec<String>) -> Result<i32, Error> {
        let ids = parse_ids(ids);
        if ids.is_empty() {
            println!("Nothing is removed");
            return Ok(0);
        }
        drop(self.client.batch_remove(&ids).await?);
        Ok(0)
    }

    async fn clear(&self) -> Result<i32, Error> {
        self.client.clear().await?;
        Ok(0)
    }

    async fn edit(&self, id: u64, editor: String) -> Result<i32, Error> {
        let data = self.client.get(id).await?;
        if data.is_utf8_string() {
            let editor = ExternalEditor::new(editor);
            let data =
                editor.execute(&data.as_utf8_string()).await.context(error::CallEditorSnafu)?;
            let (ok, new_id) =
                self.client.update(id, data.as_bytes(), mime::TEXT_PLAIN_UTF_8).await?;
            if ok {
                println!("{new_id:016x}");
            }
            let _ok = self.client.mark(new_id, ClipboardKind::Clipboard).await?;
        } else {
            println!(
                "{id:016x} is a {}, you could not edit with text editor",
                data.mime().essence_str()
            );
        }
        Ok(0)
    }

    async fn update(&self, id: u64, data: &str) -> Result<i32, Error> {
        let (ok, new_id) = self.client.update(id, data.as_bytes(), mime::TEXT_PLAIN_UTF_8).await?;
        if ok {
            println!("{new_id:016x}");
        }
        Ok(0)
    }

    async fn mark(&self, id: u64, kinds: Vec<ClipboardKind>) -> Result<i32, Error> {
        for kind in normalize_kinds(kinds) {
            if self.client.mark(id, kind).await? {
                println!("Ok ({kind})");
            }
        }
        Ok(0)
    }

    async fn enable_watcher(&self) -> Result<i32, Error> {
        print_watcher_state(self.client.enable_watcher().await?);
        Ok(0)
    }

    async fn disable_watcher(&self) -> Result<i32, Error> {
        print_watcher_state(self.client.disable_watcher().await?);
        Ok(0)
    }

    async fn toggle_watcher(&self) -> Result<i32, Error> {
        print_watcher_state(self.client.toggle_watcher().await?);
        Ok(0)
    }

    async fn get_watcher_state(&self) -> Result<i32, Error> {
        print_watcher_state(self.client.get_watcher_state().await?);
        Ok(0)
    }
}

fn normalize_kinds(mut kinds: Vec<ClipboardKind>) -> Vec<ClipboardKind> {
    if kinds.is_empty() {
        kinds.push(ClipboardKind::Clipboard);
    } else {
        kinds.sort_unstable();
        kinds.dedup();
    }
    kinds
}

fn parse_ids(ids: Vec<String>) -> Vec<u64> {
    ids.into_iter()
        .filter_map(|id| match parse_hex(&id) {
            Ok(id) => Some(id),
            Err(err) => {
                eprintln!("Failed to parse ID {id}, error: {err}");
                None
            }
        })
        .collect()
}

async fn load_file_or_read_stdin(
    file_path: Option<PathBuf>,
    mime: mime::Mime,
) -> Result<(bytes::BytesMut, mime::Mime), Error> {
    let mut content = bytes::BytesMut::new();

    if let Some(file_path) = file_path {
        let mut file = tokio::fs::OpenOptions::new()
            .read(true)
            .open(&file_path)
            .await
            .context(error::ReadFileSnafu { filename: file_path.clone() })?;
        loop {
            let size = file
                .read_buf(&mut content)
                .await
                .context(error::ReadFileSnafu { filename: file_path.clone() })?;
            if size == 0 {
                break;
            }
        }
    } else {
        let mut file = tokio::io::stdin();
        loop {
            let size = file.read_buf(&mut content).await.context(error::ReadStdinSnafu)?;
            if size == 0 {
                break;
            }
        }
    }

    if mime.type_() == mime::TEXT {
        let _unused = simdutf8::basic::from_utf8(&content).context(error::CheckUtf8StringSnafu)?;
    }

    Ok((content, mime))
}

async fn save_file_or_write_stdout<Data>(
    file_path: Option<PathBuf>,
    data: Data,
) -> Result<(), Error>
where
    Data: AsRef<[u8]> + Send + Unpin,
{
    if let Some(file_path) = file_path {
        tokio::fs::write(&file_path, data)
            .await
            .context(error::ReadFileSnafu { filename: file_path.clone() })
    } else {
        tokio::io::stdout().write_all(data.as_ref()).await.context(error::WriteStdoutSnafu)
    }
}

#[inline]
fn print_watcher_state(state: ClipboardWatcherState) {
    let project_name = clipcat_base::PROJECT_NAME_WITH_INITIAL_CAPITAL;
    let msg = match state {
        ClipboardWatcherState::Enabled => format!("{project_name} is watching clipboard."),
        ClipboardWatcherState::Disabled => format!("{project_name} is not watching clipboard."),
    };
    println!("{msg}");
}

fn format_metadata_line(
    metadata: &ClipEntryMetadata,
    no_id: bool,
    show_source_prefix: bool,
) -> String {
    let ClipEntryMetadata { id, preview, kind, .. } = metadata;
    let prefix = if show_source_prefix { format!("{} ", kind.prefix()) } else { String::new() };
    if no_id { format!("{prefix}{preview}\n") } else { format!("{id:016x}: {prefix}{preview}\n") }
}

async fn print_list(
    client: &Client,
    preview_length: usize,
    no_id: bool,
    show_source_prefix: bool,
) -> Result<(), Error> {
    let metadata_list = client.list(preview_length).await?;
    let mut stdout = tokio::io::stdout();
    for metadata in metadata_list {
        let line = format_metadata_line(&metadata, no_id, show_source_prefix);
        stdout.write_all(line.as_bytes()).await.context(error::WriteStdoutSnafu)?;
    }
    Ok(())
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

const fn parse_hex(src: &str) -> Result<u64, ParseIntError> { u64::from_str_radix(src, 16) }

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
    fn parse_config_check() {
        let cli = Cli::try_parse_from(["clipcatctl", "config", "check"]).unwrap();
        assert!(matches!(cli.commands, Some(Commands::Config { command: ConfigCommand::Check })));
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
