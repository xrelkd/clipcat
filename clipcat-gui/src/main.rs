#[cfg(target_os = "linux")]
mod cli;
#[cfg(target_os = "linux")]
mod config;
#[cfg(target_os = "linux")]
mod daemon;
#[cfg(target_os = "linux")]
mod error;
#[cfg(target_os = "linux")]
mod manager;
#[cfg(target_os = "linux")]
mod single_instance;
#[cfg(target_os = "linux")]
mod tray;

#[cfg(target_os = "linux")]
mod shadow {
    use shadow_rs::shadow;
    shadow!(build);

    pub use self::build::CLAP_LONG_VERSION;
}

#[cfg(target_os = "macos")]
mod macos;

#[cfg(target_os = "linux")]
fn main() {
    if let Err(err) = cli::Cli::default().run() {
        let error_msg = clipcat_cli::error_helpers::format_error_with_help(
            err,
            "clipcat-gui",
            "clipcat-gui.toml",
        );
        eprintln!("Error: {error_msg}");
        std::process::exit(1);
    }
}

#[cfg(target_os = "macos")]
fn main() { macos::main(); }

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn main() {
    eprintln!("clipcat-gui is not supported on this platform");
    std::process::exit(1);
}
