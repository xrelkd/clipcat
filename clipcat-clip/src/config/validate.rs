use std::path::Path;

use clipcat_cli::config::{ValidationReport, check_parent_writable, check_readable_file};
use snafu::ResultExt;

use crate::config::{
    Config, Error,
    error::{OpenConfigSnafu, ParseConfigSnafu},
    expand_path,
};

/// Validates a configuration file and returns a report of issues.
///
/// # Errors
///
/// Returns an error if the file cannot be read or parsed as TOML/config schema.
pub fn validate_file<P: AsRef<Path>>(path: P) -> Result<ValidationReport, Error> {
    let path = path.as_ref();
    let mut report = ValidationReport::new(path.to_path_buf());

    let data =
        std::fs::read_to_string(path).context(OpenConfigSnafu { filename: path.to_path_buf() })?;
    let _value: toml::Value =
        toml::from_str(&data).context(ParseConfigSnafu { filename: path.to_path_buf() })?;

    let config: Config =
        toml::from_str(&data).context(ParseConfigSnafu { filename: path.to_path_buf() })?;

    if config.timeout_ms == 0 {
        report.push_error("timeout_ms must be greater than 0");
    }
    if config.grpc_max_message_size == 0 {
        report.push_error("grpc_max_message_size must be greater than 0");
    }

    if let Some(path) = &config.access_token_file_path {
        match expand_path(path) {
            Ok(path) => check_readable_file(&path, "access_token_file_path", &mut report),
            Err(err) => report.push_error(format!("access_token_file_path: {err}")),
        }
    }

    if let Some(path) = &config.log.file_path {
        match expand_path(path) {
            Ok(path) => check_parent_writable(&path, "log.file_path", &mut report),
            Err(err) => report.push_error(format!("log.file_path: {err}")),
        }
    }

    if let Some(endpoint) = &config.endpoint
        && endpoint.parse::<http::Uri>().is_err()
    {
        report.push_error(format!("endpoint is not a valid URI: {endpoint}"));
    }

    if let Some(endpoint) = &config.ssh_endpoint
        && endpoint.parse::<http::Uri>().is_err()
    {
        report.push_error(format!("ssh_endpoint is not a valid URI: {endpoint}"));
    }

    Ok(report)
}
