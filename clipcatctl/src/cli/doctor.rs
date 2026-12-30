use std::path::Path;

use clipcat_client::{Clips as _, System as _, Watcher as _};

use crate::{
    cli::output::{self, DoctorReport, DoctorServerReport, OutputFormat},
    config::Config,
    error::Error,
};

pub async fn run(
    config: &Config,
    config_path: &Path,
    config_exists: bool,
    client_version: &str,
    format: OutputFormat,
) -> Result<i32, Error> {
    let server_endpoint = config.server_endpoint.to_string();
    let access_token_configured = config.access_token().is_some();
    let access_token_file_path =
        config.access_token_file_path.as_ref().map(|p| p.display().to_string());
    let grpc_max_message_size = config.grpc_max_message_size;
    let preview_length = config.preview_length;
    let show_source_prefix = config.show_source_prefix;

    let mut server = DoctorServerReport {
        reachable: false,
        version: None,
        watcher_state: None,
        clip_count: None,
        error: None,
    };

    let connect_result = clipcat_client::Client::builder()
        .grpc_endpoint(config.server_endpoint.clone())
        .access_token(config.access_token())
        .max_decoding_message_size(config.grpc_max_message_size)
        .build()
        .await;
    match connect_result {
        Ok(client) => {
            match client.get_version().await {
                Ok(version) => {
                    server.reachable = true;
                    server.version = Some(version.to_string());
                }
                Err(err) => {
                    server.error = Some(err.to_string());
                }
            }

            if server.reachable {
                match client.get_watcher_state().await {
                    Ok(state) => {
                        server.watcher_state = Some(
                            match state {
                                clipcat_base::ClipboardWatcherState::Enabled => "enabled",
                                clipcat_base::ClipboardWatcherState::Disabled => "disabled",
                            }
                            .to_owned(),
                        );
                    }
                    Err(err) => {
                        server.error = Some(err.to_string());
                    }
                }

                match client.length().await {
                    Ok(len) => {
                        server.clip_count = Some(len);
                    }
                    Err(err) => {
                        server.error = Some(err.to_string());
                    }
                }
            }
        }
        Err(err) => {
            server.error = Some(err.to_string());
        }
    }

    let report = DoctorReport {
        ok: server.reachable,
        client_version: client_version.to_owned(),
        config_path: config_path.display().to_string(),
        config_exists,
        server_endpoint,
        access_token_configured,
        access_token_file_path,
        grpc_max_message_size,
        preview_length,
        show_source_prefix,
        server,
    };
    output::render(format, &report)?;
    Ok(0)
}
