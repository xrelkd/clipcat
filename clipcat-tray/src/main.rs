#[cfg(target_os = "linux")]
mod app;
#[cfg(target_os = "linux")]
mod cli;
#[cfg(target_os = "linux")]
mod config;
#[cfg(target_os = "linux")]
mod error;
#[cfg(target_os = "linux")]
mod tray;

#[cfg(target_os = "linux")]
mod shadow {
    use shadow_rs::shadow;
    shadow!(build);

    pub use self::build::*;
}

#[cfg(target_os = "linux")]
#[derive(Clone, Debug)]
pub enum UiEvent {
    ShowWindow,
    SetClips(Vec<clipcat_base::ClipEntryMetadata>),
}

#[cfg(target_os = "linux")]
#[derive(Clone, Debug)]
pub enum Command {
    Promote(u64),
    Refresh,
    Quit,
}

#[cfg(target_os = "linux")]
fn main() {
    if let Err(err) = cli::Cli::default().run() {
        let error_msg = clipcat_cli::error_helpers::format_error_with_help(
            err,
            "clipcat-tray",
            "clipcat-tray.toml",
        );
        eprintln!("Error: {error_msg}");
        std::process::exit(1);
    }
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("clipcat-tray is only supported on Linux");
}
