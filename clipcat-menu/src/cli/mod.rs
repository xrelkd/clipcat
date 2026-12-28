mod config;

use std::{io::Write, path::PathBuf};

use clap::{CommandFactory, Parser, Subcommand};
use clipcat_base::{ClipEntryMetadata, ClipboardKind};
use clipcat_client::{Client, Clips, System};
use clipcat_external_editor::ExternalEditor;
use snafu::ResultExt;
use tokio::runtime::Runtime;

use crate::{
    config::{CommandAction, Config, DEFAULT_CONFIG_TOML},
    error::{self, Error},
    finder::{FinderRunner, FinderType, MultiSelectionResult, SingleSelectionResult},
    shadow,
};

#[derive(Parser)]
#[command(
    name = clipcat_base::MENU_PROGRAM_NAME,
    author,
    version,
    long_version = shadow::CLAP_LONG_VERSION,
    about,
    long_about = None
)]
pub struct Cli {
    #[command(subcommand)]
    commands: Option<Commands>,

    #[arg(long = "log-level", env = "CLIPCAT_MENU_LOG_LEVEL", help = "Specify a log level")]
    log_level: Option<tracing::Level>,

    #[arg(
        long = "config",
        short = 'c',
        env = "CLIPCAT_MENU_CONFIG_FILE_PATH",
        help = "Specify a configuration file"
    )]
    config_file: Option<PathBuf>,

    #[arg(long, short = 'f', env = "CLIPCAT_MENU_FINDER", help = "Specify a finder")]
    finder: Option<FinderType>,

    #[command(flatten)]
    rofi_config: config::RofiConfig,

    #[command(flatten)]
    dmenu_config: config::DmenuConfig,

    #[command(flatten)]
    fuzzel_config: config::FuzzelConfig,

    #[command(flatten)]
    custom_finder_config: config::CustomFinderConfig,
}

#[derive(Subcommand)]
pub enum Commands {
    #[clap(about = "Print the client and server version information")]
    Version {
        #[clap(long = "client", help = "If true, shows client version only (no server required).")]
        client: bool,
    },

    #[clap(about = "Output shell completion code for the specified shell (bash, elvish, fish, \
                    powershell, zsh, nushell)")]
    Completions { shell: clipcat_cli::completions::Shell },

    #[clap(about = "Print available text finders")]
    ListFinder,

    #[clap(about = "Insert selected clip into clipboard")]
    Insert {
        #[clap(
            long = "kinds",
            short = 'k',
            default_value = "clipboard",
            help = "Specify which clipboard to insert (\"clipboard\", \"primary\", \"secondary\")"
        )]
        kinds: Vec<ClipboardKind>,
    },

    #[clap(
        aliases = &["rm", "delete", "del"],
        about = "Remove selected clip"
    )]
    Remove,

    #[clap(about = "Edit selected clip")]
    Edit {
        #[clap(long = "editor", short = 'e', env = "EDITOR", help = "Specify a external editor")]
        editor: String,
    },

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
    #[expect(
        clippy::too_many_lines,
        reason = "CLI entry point contains many statements; refactoring would reduce readability"
    )]
    pub fn run(self) -> Result<(), Error> {
        let Self {
            commands,
            log_level,
            config_file,
            finder,
            rofi_config,
            dmenu_config,
            fuzzel_config,
            custom_finder_config,
        } = self;

        match &commands {
            Some(Commands::Version { client }) if *client => {
                print_only_client_version()?;
                return Ok(());
            }
            Some(Commands::Completions { shell }) => {
                let mut app = Self::command();
                let bin_name = app.get_name().to_string();
                shell.generate(&mut app, &bin_name, &mut std::io::stdout());
                return Ok(());
            }
            Some(Commands::Config { command }) => {
                match command {
                    ConfigCommand::Show => {
                        let (config_path, explicit) = config_file.as_ref().map_or_else(
                            || (Config::search_config_file_path(), false),
                            |path| (path.clone(), true),
                        );
                        let mut config = match Config::load(&config_path) {
                            Ok(config) => config,
                            Err(err) => {
                                if !explicit && err.is_not_found() {
                                    eprintln!(
                                        "Warning: config file {} not found, using built-in \
                                         defaults. Run `clipcat-menu config init` to create one.",
                                        config_path.display()
                                    );
                                    Config::default()
                                } else {
                                    return Err(Error::Config { source: err });
                                }
                            }
                        };
                        if let Some(log_level) = log_level {
                            config.log.level = log_level;
                        }
                        let _finder = build_finder(
                            finder,
                            rofi_config,
                            dmenu_config,
                            fuzzel_config,
                            custom_finder_config,
                            &mut config,
                        );
                        let toml =
                            toml::to_string_pretty(&config).context(error::SerializeConfigSnafu)?;
                        std::io::stdout()
                            .write_all(toml.as_bytes())
                            .context(error::WriteStdoutSnafu)?;
                    }
                    ConfigCommand::Cat => {
                        let path = config_file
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
                            .write_all(DEFAULT_CONFIG_TOML)
                            .context(error::WriteStdoutSnafu)?;
                    }
                    ConfigCommand::Path => {
                        let path = config_file
                            .as_ref()
                            .map_or_else(Config::search_config_file_path, Clone::clone);
                        std::io::stdout()
                            .write_all(format!("{}\n", path.display()).as_bytes())
                            .context(error::WriteStdoutSnafu)?;
                    }
                    ConfigCommand::Check => {
                        let path = config_file
                            .as_ref()
                            .map_or_else(Config::search_config_file_path, Clone::clone);
                        let report = crate::config::validate_file(&path)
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
                        let path =
                            config_file.as_ref().map_or_else(Config::default_path, Clone::clone);
                        init_config_file(&path, *force)?;
                        std::io::stdout()
                            .write_all(
                                format!("Configuration file written to {}\n", path.display())
                                    .as_bytes(),
                            )
                            .context(error::WriteStdoutSnafu)?;
                    }
                }
                return Ok(());
            }
            Some(Commands::ListFinder) => {
                for ty in FinderType::available_types() {
                    println!("{ty}");
                }
                return Ok(());
            }
            _ => {}
        }

        let (config_path, explicit) = config_file.as_ref().map_or_else(
            || (Config::search_config_file_path(), false),
            |path| (path.clone(), true),
        );

        let mut config = match Config::load(&config_path) {
            Ok(config) => config,
            Err(err) => {
                if !explicit && err.is_not_found() {
                    eprintln!(
                        "Warning: config file {} not found, using built-in defaults. Run \
                         `clipcat-menu config init` to create one.",
                        config_path.display()
                    );
                    Config::default()
                } else {
                    tracing::error!("Failed to load config file {}: {err}", config_path.display());
                    return Err(Error::Config { source: err });
                }
            }
        };
        if let Some(log_level) = log_level {
            config.log.level = log_level;
        }

        config.log.registry();

        let finder = build_finder(
            finder,
            rofi_config,
            dmenu_config,
            fuzzel_config,
            custom_finder_config,
            &mut config,
        );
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
            let clips = client.list(config.preview_length).await?;

            let after_insert = config.after_insert.as_ref();
            match commands {
                Some(Commands::Version { .. }) => print_version(&client).await?,
                Some(Commands::Insert { mut kinds }) => {
                    if kinds.is_empty() {
                        kinds.push(ClipboardKind::Clipboard);
                    } else {
                        kinds.sort_unstable();
                        kinds.dedup();
                    }

                    insert_clip(&clips, &finder, &client, &kinds, after_insert).await?;
                }
                None => {
                    insert_clip(
                        &clips,
                        &finder,
                        &client,
                        &[ClipboardKind::Clipboard],
                        after_insert,
                    )
                    .await?;
                }
                Some(Commands::Remove) => {
                    let result = finder.multiple_select(&clips).await?;
                    match result {
                        MultiSelectionResult::Select(selections)
                        | MultiSelectionResult::Delete(selections) => {
                            let ids: Vec<_> = selections.iter().map(|(_, clip)| clip.id).collect();
                            let removed_ids = client.batch_remove(&ids).await?;
                            for id in removed_ids {
                                tracing::info!("Removing clip (id: {id:016x})");
                            }
                        }
                        MultiSelectionResult::Cancel => {
                            tracing::info!("Nothing is selected");
                        }
                    }
                }
                Some(Commands::Edit { editor }) => {
                    let result = finder.single_select(&clips).await?;
                    match result {
                        SingleSelectionResult::Select(_, metadata) => {
                            let clip = client.get(metadata.id).await?;
                            if clip.is_utf8_string() {
                                let editor = ExternalEditor::new(editor);
                                let new_data = editor
                                    .execute(&clip.as_utf8_string())
                                    .await
                                    .context(error::CallEditorSnafu)?;
                                let (ok, new_id) = client
                                    .update(clip.id(), new_data.as_bytes(), clip.mime())
                                    .await?;
                                if ok {
                                    tracing::info!("Editing clip (id: {:016x})", new_id);
                                }
                                let _ok = client.mark(new_id, ClipboardKind::Clipboard).await?;
                                drop(client);
                            }
                        }
                        SingleSelectionResult::Delete(index, clip) => {
                            tracing::info!("Deleting clip (index: {index}, id: {:016x})", clip.id);
                            let _removed_ids = client.batch_remove(&[clip.id]).await?;
                        }
                        SingleSelectionResult::Cancel => {
                            tracing::info!("Nothing is selected");
                        }
                    }
                }
                _ => unreachable!(),
            }

            Ok(())
        };

        Runtime::new().context(error::InitializeTokioRuntimeSnafu)?.block_on(fut)
    }
}

async fn insert_clip(
    clips: &[ClipEntryMetadata],
    finder: &FinderRunner,
    client: &Client,
    clipboard_kinds: &[ClipboardKind],
    after_insert: Option<&CommandAction>,
) -> Result<(), Error> {
    let result = finder.single_select(clips).await?;
    match result {
        SingleSelectionResult::Select(index, clip) => {
            tracing::info!("Inserting clip (index: {index}, id: {:016x})", clip.id);
            for &clipboard_kind in clipboard_kinds {
                let _ok = client.mark(clip.id, clipboard_kind).await?;
            }
            run_after_insert_action(after_insert).await?;
        }
        SingleSelectionResult::Delete(index, clip) => {
            tracing::info!("Deleting clip (index: {index}, id: {:016x})", clip.id);
            let _removed_ids = client.batch_remove(&[clip.id]).await?;
        }
        SingleSelectionResult::Cancel => {
            tracing::info!("Nothing is selected");
        }
    }

    Ok(())
}

async fn run_after_insert_action(action: Option<&CommandAction>) -> Result<(), Error> {
    let Some(action) = action else {
        return Ok(());
    };

    if action.program.trim().is_empty() {
        return Err(Error::Operation { error: "after_insert.program is empty".to_string() });
    }

    let status = tokio::process::Command::new(&action.program)
        .args(&action.args)
        .status()
        .await
        .context(error::RunAfterInsertCommandSnafu { program: action.program.clone() })?;

    if status.success() {
        Ok(())
    } else {
        Err(Error::AfterInsertCommandFailed { program: action.program.clone(), status })
    }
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
    std::fs::write(path, DEFAULT_CONFIG_TOML)
        .context(error::InitConfigSnafu { filename: path.to_path_buf() })?;
    Ok(())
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

async fn print_version(client: &Client) -> Result<(), Error> {
    let client_version = Cli::command().get_version().unwrap_or_default().to_string();
    let server_version = client
        .get_version()
        .await
        .map_or_else(|_err| "unknown".to_string(), |version| version.to_string());

    let info = format!("Client Version: {client_version}\nServer Version: {server_version}\n");
    std::io::stdout()
        .write_all(Cli::command().render_long_version().as_bytes())
        .context(error::WriteStdoutSnafu)?;
    std::io::stdout().write_all(info.as_bytes()).context(error::WriteStdoutSnafu)?;
    Ok(())
}

fn build_finder(
    finder: Option<FinderType>,
    rofi_config: config::RofiConfig,
    dmenu_config: config::DmenuConfig,
    fuzzel_config: config::FuzzelConfig,
    custom_finder_config: config::CustomFinderConfig,
    config: &mut Config,
) -> FinderRunner {
    if let Some(finder) = finder {
        config.finder = finder;
    }

    let mut finder = FinderRunner::from_config(config);
    match config.finder {
        FinderType::Rofi => {
            if let Some(line_length) = rofi_config.line_length {
                finder.set_line_length(line_length);
            }

            if let Some(menu_length) = rofi_config.menu_length {
                finder.set_menu_length(menu_length);
            }

            if let Some(args) = rofi_config.extra_arguments {
                finder.set_extra_arguments(
                    &args.split(',').map(ToString::to_string).collect::<Vec<_>>(),
                );
            }

            if let Some(show_source_prefix) = rofi_config.show_source_prefix {
                finder.set_show_source_prefix(show_source_prefix);
            }
        }
        FinderType::Dmenu => {
            if let Some(line_length) = dmenu_config.line_length {
                finder.set_line_length(line_length);
            }

            if let Some(menu_length) = dmenu_config.menu_length {
                finder.set_menu_length(menu_length);
            }

            if let Some(args) = dmenu_config.extra_arguments {
                finder.set_extra_arguments(
                    &args.split(',').map(ToString::to_string).collect::<Vec<_>>(),
                );
            }

            if let Some(show_source_prefix) = dmenu_config.show_source_prefix {
                finder.set_show_source_prefix(show_source_prefix);
            }
        }
        FinderType::Fuzzel => {
            if let Some(line_length) = fuzzel_config.line_length {
                finder.set_line_length(line_length);
            }

            if let Some(menu_length) = fuzzel_config.menu_length {
                finder.set_menu_length(menu_length);
            }

            if let Some(args) = fuzzel_config.extra_arguments {
                finder.set_extra_arguments(
                    &args.split(',').map(ToString::to_string).collect::<Vec<_>>(),
                );
            }

            if let Some(show_source_prefix) = fuzzel_config.show_source_prefix {
                finder.set_show_source_prefix(show_source_prefix);
            }
        }
        FinderType::Custom => {
            if let Some(path) = custom_finder_config.program_path {
                finder.set_program_path(path);
            }

            if let Some(args) = &custom_finder_config.arguments {
                finder.set_arguments(&args.split(',').map(ToString::to_string).collect::<Vec<_>>());
            }
        }
        _ => {}
    }

    finder
}

#[cfg(test)]
mod tests {
    use clap::Parser;

    use crate::cli::{Cli, Commands, ConfigCommand, init_config_file};

    #[test]
    fn test_command_simple() {
        if let Some(Commands::Version { .. }) =
            Cli::parse_from(["program_name", "version"]).commands
        {
            // everything is good.
        } else {
            panic!();
        }
    }

    #[test]
    fn parse_config_show() {
        let cli = Cli::try_parse_from(["clipcat-menu", "config", "show"]).unwrap();
        assert!(matches!(cli.commands, Some(Commands::Config { command: ConfigCommand::Show })));
    }

    #[test]
    fn parse_config_default() {
        let cli = Cli::try_parse_from(["clipcat-menu", "config", "default"]).unwrap();
        assert!(matches!(
            cli.commands,
            Some(Commands::Config { command: ConfigCommand::DefaultTemplate })
        ));
    }

    #[test]
    fn parse_config_cat() {
        let cli = Cli::try_parse_from(["clipcat-menu", "config", "cat"]).unwrap();
        assert!(matches!(cli.commands, Some(Commands::Config { command: ConfigCommand::Cat })));
    }

    #[test]
    fn parse_config_path() {
        let cli = Cli::try_parse_from(["clipcat-menu", "config", "path"]).unwrap();
        assert!(matches!(cli.commands, Some(Commands::Config { command: ConfigCommand::Path })));
    }

    #[test]
    fn parse_config_init_force() {
        let cli = Cli::try_parse_from(["clipcat-menu", "config", "init", "--force"]).unwrap();
        assert!(matches!(
            cli.commands,
            Some(Commands::Config { command: ConfigCommand::Init { force: true } })
        ));
    }

    #[test]
    fn parse_config_check() {
        let cli = Cli::try_parse_from(["clipcat-menu", "config", "check"]).unwrap();
        assert!(matches!(cli.commands, Some(Commands::Config { command: ConfigCommand::Check })));
    }

    #[test]
    fn init_config_file_replaces_symlink() {
        let dir = tempfile::tempdir().expect("tempdir");
        let target = dir.path().join("target.toml");
        std::fs::write(&target, b"old").unwrap();
        let link = dir.path().join("clipcat-menu.toml");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        init_config_file(&link, true).unwrap();
        assert!(!std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
        let content = std::fs::read(&link).unwrap();
        assert_eq!(content, crate::config::DEFAULT_CONFIG_TOML);
    }
}
