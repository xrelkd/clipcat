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

    #[clap(about = "Output shell completion code for the specified shell (bash, zsh, fish)")]
    Completions { shell: clap_complete::Shell },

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
    #[clap(about = "Print the built-in default configuration template")]
    Show,

    #[clap(about = "Print the resolved configuration file path")]
    Path,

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

    #[expect(
        clippy::too_many_lines,
        reason = "CLI run function contains many statements; refactoring would reduce readability"
    )]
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
                clap_complete::generate(*shell, &mut app, bin_name, &mut std::io::stdout());
                return Ok(0);
            }
            Some(Commands::Config { command }) => {
                match command {
                    ConfigCommand::Show => {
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

        let fut = async move {
            let client = {
                let access_token = config.access_token();
                Client::builder()
                    .grpc_endpoint(config.server_endpoint)
                    .access_token(access_token)
                    .max_decoding_message_size(config.grpc_max_message_size)
                    .build()
                    .await?
            };

            let server_version = client
                .get_version()
                .await
                .map_or_else(|_err| "unknown".to_string(), |version| version.to_string());

            match self.commands {
                Some(Commands::Version { .. }) => {
                    let info = format!(
                        "Client Version: {client_version}\nServer Version: {server_version}\n",
                    );
                    std::io::stdout()
                        .write_all(Self::command().render_long_version().as_bytes())
                        .context(error::WriteStdoutSnafu)?;
                    std::io::stdout()
                        .write_all(info.as_bytes())
                        .context(error::WriteStdoutSnafu)?;

                    return Ok(0);
                }
                None => {
                    print_list(&client, config.preview_length, false, config.show_source_prefix)
                        .await?;
                }
                Some(Commands::List { no_id }) => {
                    print_list(&client, config.preview_length, no_id, config.show_source_prefix)
                        .await?;
                }
                Some(Commands::Get { id }) => {
                    let data = if let Some(id) = id {
                        client.get(id).await?.preview_information(None)
                    } else {
                        client
                            .list(config.preview_length)
                            .await?
                            .into_iter()
                            .find(|metadata| metadata.kind == ClipboardKind::Clipboard)
                            .map(|metadata| metadata.preview)
                            .unwrap_or_default()
                    };

                    println!("{data}");
                }
                Some(Commands::Tail { no_id, lines, follow }) => {
                    return tail::run(
                        &client,
                        config.preview_length,
                        config.show_source_prefix,
                        no_id,
                        lines,
                        follow,
                    )
                    .await;
                }
                Some(Commands::Insert { kinds, data }) => {
                    for kind in kinds {
                        let _id =
                            client.insert(data.as_bytes(), mime::TEXT_PLAIN_UTF_8, kind).await?;
                    }
                }
                Some(Commands::Length) => {
                    println!("{len}", len = client.length().await?);
                }
                Some(Commands::Load { kinds, file_path, mime }) => {
                    let (data, mime) = load_file_or_read_stdin(file_path, mime).await?;
                    for kind in kinds {
                        let _id = client.insert(&data, mime.clone(), kind).await?;
                    }
                }
                Some(Commands::Save { file_path, kind }) => {
                    let data = client.get_current_clip(kind).await?.encoded()?;
                    save_file_or_write_stdout(file_path, data).await?;
                }
                Some(Commands::Remove { ids }) => {
                    let ids = ids
                        .into_iter()
                        .filter_map(|id| match parse_hex(&id) {
                            Ok(id) => Some(id),
                            Err(err) => {
                                eprintln!("Failed to parse ID {id}, error: {err}");
                                None
                            }
                        })
                        .collect::<Vec<u64>>();

                    if ids.is_empty() {
                        println!("Nothing is removed");
                        return Ok(0);
                    }
                    drop(client.batch_remove(&ids).await?);
                }
                Some(Commands::Clear) => {
                    client.clear().await?;
                }
                Some(Commands::Edit { id, editor }) => {
                    let data = client.get(id).await?;
                    if data.is_utf8_string() {
                        let editor = ExternalEditor::new(editor);
                        let data = editor
                            .execute(&data.as_utf8_string())
                            .await
                            .context(error::CallEditorSnafu)?;
                        let (ok, new_id) =
                            client.update(id, data.as_bytes(), mime::TEXT_PLAIN_UTF_8).await?;
                        if ok {
                            println!("{new_id:016x}");
                        }
                        let _ok = client.mark(new_id, ClipboardKind::Clipboard).await?;
                    } else {
                        println!(
                            "{id:016x} is a {}, you could not edit with text editor",
                            data.mime().essence_str()
                        );
                    }
                }
                Some(Commands::Update { id, data }) => {
                    let (ok, new_id) =
                        client.update(id, data.as_bytes(), mime::TEXT_PLAIN_UTF_8).await?;
                    if ok {
                        println!("{new_id:016x}");
                    }
                }
                Some(Commands::Mark { id, mut kinds }) => {
                    if kinds.is_empty() {
                        kinds.push(ClipboardKind::Clipboard);
                    } else {
                        kinds.sort_unstable();
                        kinds.dedup();
                    }
                    for kind in kinds {
                        if client.mark(id, kind).await? {
                            println!("Ok ({kind})");
                        }
                    }
                }
                Some(Commands::EnableWatcher) => {
                    print_watcher_state(client.enable_watcher().await?);
                }
                Some(Commands::DisableWatcher) => {
                    print_watcher_state(client.disable_watcher().await?);
                }
                Some(Commands::ToggleWatcher) => {
                    print_watcher_state(client.toggle_watcher().await?);
                }
                Some(Commands::GetWatcherState) => {
                    print_watcher_state(client.get_watcher_state().await?);
                }
                _ => unreachable!(),
            }

            drop(client);
            Ok(0)
        };

        Runtime::new().context(error::InitializeTokioRuntimeSnafu)?.block_on(fut)
    }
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
    fn init_config_file_replaces_symlink() {
        let dir = std::env::temp_dir().join("clipcatctl-test-init-symlink");
        drop(std::fs::remove_dir_all(&dir));
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("target.toml");
        std::fs::write(&target, b"old").unwrap();
        let link = dir.join("clipcatctl.toml");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        init_config_file(&link, true).unwrap();
        assert!(!std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
        let content = std::fs::read(&link).unwrap();
        assert_eq!(content, crate::config::DEFAULT_CONFIG_TOML);
        drop(std::fs::remove_dir_all(&dir));
    }
}
