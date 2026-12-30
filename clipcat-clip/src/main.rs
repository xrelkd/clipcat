mod backend;
mod cli;
mod config;
mod error;
mod shadow {
    use shadow_rs::shadow;
    shadow!(build);

    pub use self::build::*;
}

use self::cli::Cli;

fn main() {
    let cli = Cli::default();
    let json = cli.json_output();
    match cli.run() {
        Ok(exit_code) => {
            std::process::exit(exit_code);
        }
        Err(err) => {
            if json {
                let payload = serde_json::json!({
                    "error": {
                        "code": err.error_code(),
                        "message": err.to_string(),
                    }
                });
                eprintln!("{payload}");
            } else {
                let error_msg = clipcat_cli::error_helpers::format_error_with_help(
                    &err,
                    "clipcat-clip",
                    "clipcat-clip.toml",
                );
                eprintln!("Error: {error_msg}");
            }
            std::process::exit(1);
        }
    }
}
