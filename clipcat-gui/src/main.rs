mod cli;
mod config;
mod daemon;
mod error;
mod manager;
mod platform;
mod single_instance;
mod tray;

#[cfg(target_os = "linux")]
mod shadow {
    use shadow_rs::shadow;
    shadow!(build);

    pub use self::build::CLAP_LONG_VERSION;
}

#[cfg(target_os = "macos")]
mod macos {
    pub fn main() {
        eprintln!("clipcat-gui: macOS GUI is not implemented yet.");
        std::process::exit(1);
    }
}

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
