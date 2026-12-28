use std::{
    collections::{HashMap, HashSet},
    io::Write,
    sync::Arc,
};

use clap::{CommandFactory, Parser, Subcommand};
use clipcat_base::{ClipFilter, ClipboardKind};
use clipcat_clipboard::ClipboardChange;
use clipcat_server::platform_clipboard::PlatformClipboard;
use serde::Serialize;
use snafu::ResultExt;
use time::OffsetDateTime;
use tokio::runtime::Runtime;

use crate::{error, error::Error, shadow};

#[derive(Parser)]
#[command(
    name = clipcat_base::NOTIFY_PROGRAM_NAME,
    author,
    version,
    long_version = shadow::CLAP_LONG_VERSION,
    about,
    long_about = None
)]
#[expect(clippy::struct_excessive_bools, reason = "CLI flags are naturally boolean toggles")]
pub struct Cli {
    #[clap(subcommand)]
    commands: Option<Commands>,

    #[clap(long = "no-clipboard", help = "Do not listen clipboard")]
    no_clipboard: bool,

    #[clap(long = "no-primary", help = "Do not listen primary")]
    no_primary: bool,

    #[clap(long = "no-secondary", help = "Do not listen secondary")]
    no_secondary: bool,

    #[clap(
        long = "await-new",
        alias = "skip-initial",
        help = "Skip initial clipboard state and only report a new change after startup"
    )]
    await_new: bool,
}

impl Default for Cli {
    fn default() -> Self { Self::parse() }
}

#[derive(Clone, Subcommand)]
enum Commands {
    #[clap(about = "Print version information")]
    Version,

    #[clap(about = "Output shell completion code for the specified shell (bash, elvish, fish, \
                    powershell, zsh, nushell)")]
    Completions { shell: clipcat_cli::completions::Shell },
}

impl Cli {
    pub fn run(self) -> Result<(), Error> {
        match self.commands {
            Some(Commands::Version) => {
                std::io::stdout()
                    .write_all(Self::command().render_long_version().as_bytes())
                    .context(error::WriteStdoutSnafu)?;
                Ok(())
            }
            Some(Commands::Completions { shell }) => {
                let mut app = Self::command();
                let bin_name = app.get_name().to_string();
                shell.generate(&mut app, &bin_name, &mut std::io::stdout());
                Ok(())
            }
            None => self.watch(),
        }
    }

    fn watch(self) -> Result<(), Error> {
        let enable_clipboard = !self.no_clipboard;
        let enable_primary = !self.no_primary;
        let enable_secondary = !self.no_secondary;
        let await_new = self.await_new;

        let clipboard_kinds = {
            let mut clipboard_kinds = Vec::with_capacity(ClipboardKind::MAX_LENGTH);
            if enable_clipboard {
                clipboard_kinds.push(ClipboardKind::Clipboard);
            }
            if enable_primary {
                clipboard_kinds.push(ClipboardKind::Primary);
            }
            if enable_secondary {
                clipboard_kinds.push(ClipboardKind::Secondary);
            }

            if clipboard_kinds.is_empty() {
                return Err(Error::ListenToNothing);
            }

            clipboard_kinds
        };

        Runtime::new()
            .context(error::InitializeTokioRuntimeSnafu)?
            .block_on(watch_events(clipboard_kinds, await_new))?;
        Ok(())
    }
}

async fn capture_baseline(
    clipboard: &dyn PlatformClipboard,
    kinds: &[ClipboardKind],
) -> HashMap<ClipboardKind, Fingerprint> {
    let mut baselines = HashMap::with_capacity(kinds.len());
    for &kind in kinds {
        if let Ok(content) = clipboard.load(kind, None).await
            && !content.is_empty()
        {
            drop(baselines.insert(kind, fingerprint_of(&content)));
        }
    }
    baselines
}

async fn is_same_as_baseline(
    clipboard: &dyn PlatformClipboard,
    kind: ClipboardKind,
    mime: &mime::Mime,
    baselines: &HashMap<ClipboardKind, Fingerprint>,
) -> bool {
    let Some(baseline) = baselines.get(&kind) else {
        return false;
    };
    if &baseline.mime != mime {
        return false;
    }
    clipboard
        .load(kind, Some(mime.clone()))
        .await
        .is_ok_and(|content| fingerprint_of(&content) == *baseline)
}

async fn watch_events(clipboard_kinds: Vec<ClipboardKind>, await_new: bool) -> Result<(), Error> {
    let platform_clipboard = clipcat_server::platform_clipboard::new(
        clipboard_kinds.clone(),
        &Arc::new(ClipFilter::default()),
        &[],
    )
    .context(error::InitializePlatformClipboardSnafu)?;

    let mut baselines = if await_new {
        capture_baseline(platform_clipboard.as_ref(), &clipboard_kinds).await
    } else {
        HashMap::new()
    };
    let mut pending_initial: HashSet<ClipboardKind> = if await_new {
        clipboard_kinds.iter().copied().filter(|kind| !baselines.contains_key(kind)).collect()
    } else {
        HashSet::new()
    };

    let mut subscriber = platform_clipboard.subscribe().context(error::SubscribeClipboardSnafu)?;

    while let Some((kind, change)) = subscriber.next().await {
        if !clipboard_kinds.contains(&kind) {
            continue;
        }

        let ClipboardChange::Available(mime) = change else {
            continue;
        };

        if await_new {
            if is_same_as_baseline(platform_clipboard.as_ref(), kind, &mime, &baselines).await {
                continue;
            }

            if pending_initial.remove(&kind) {
                if let Ok(content) = platform_clipboard.load(kind, Some(mime.clone())).await
                    && !content.is_empty()
                {
                    drop(baselines.insert(kind, fingerprint_of(&content)));
                }
                continue;
            }
        }

        let info = {
            let now = OffsetDateTime::now_local().unwrap_or_else(|_| OffsetDateTime::now_utc());
            ClipInfo { kind, mime, timestamp: now }
        };
        serde_json::to_writer_pretty(std::io::stdout(), &info)
            .context(error::SerializeClipInfoSnafu)?;
        return Ok(());
    }

    drop(platform_clipboard);
    Err(Error::WaitForClipboardEvent)
}

#[derive(Serialize)]
struct ClipInfo {
    #[serde(rename = "clipboard_kind", with = "clipcat_base::serde::clipboard_kind")]
    kind: ClipboardKind,

    #[serde(with = "clipcat_base::serde::mime")]
    mime: mime::Mime,

    #[serde(with = "time::serde::rfc3339")]
    timestamp: OffsetDateTime,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct Fingerprint {
    mime: mime::Mime,
    len: usize,
    content_id: u64,
}

fn fingerprint_of(content: &clipcat_base::ClipboardContent) -> Fingerprint {
    Fingerprint { mime: content.mime(), len: content.len(), content_id: content.id() }
}
