use std::{collections::HashSet, path::Path};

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
    let value: toml::Value =
        toml::from_str(&data).context(ParseConfigSnafu { filename: path.to_path_buf() })?;
    report_unknown_keys(&value, &mut report);

    let config: Config =
        toml::from_str(&data).context(ParseConfigSnafu { filename: path.to_path_buf() })?;

    if config.grpc_max_message_size == 0 {
        report.push_error("grpc_max_message_size must be greater than 0");
    }
    if config.preview_length == 0 {
        report.push_warning("preview_length is 0; output may be empty");
    }
    if config.access_token.is_some() && config.access_token_file_path.is_some() {
        report.push_warning(
            "access_token and access_token_file_path are both set; file content takes precedence \
             at runtime when readable",
        );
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
    let endpoint = &config.server_endpoint;
    let is_unix = endpoint.scheme_str() == Some("unix");
    let has_http_scheme_and_host = endpoint.scheme().is_some() && endpoint.host().is_some();
    let has_path_only =
        endpoint.scheme().is_none() && endpoint.host().is_none() && !endpoint.path().is_empty();
    if !is_unix && !has_http_scheme_and_host && !has_path_only {
        report.push_warning(
            "server_endpoint may be invalid; expected http://<host>:<port>, unix://<path>, or a \
             local socket path",
        );
    }

    Ok(report)
}

fn report_unknown_keys(value: &toml::Value, report: &mut ValidationReport) {
    let Some(table) = value.as_table() else {
        report.push_error("top-level config must be a TOML table");
        return;
    };
    let allowed: HashSet<&str> = [
        "server_endpoint",
        "access_token",
        "access_token_file_path",
        "preview_length",
        "show_source_prefix",
        "grpc_max_message_size",
        "log",
    ]
    .into_iter()
    .collect();
    for key in table.keys() {
        if !allowed.contains(key.as_str()) {
            report.push_warning(format!("unknown top-level key {key:?} (will be ignored)"));
        }
    }
    check_nested_unknown_keys(
        table,
        "log",
        &["file_path", "emit_journald", "emit_stdout", "emit_stderr", "level"],
        report,
    );
}

fn check_nested_unknown_keys(
    table: &toml::value::Table,
    section: &str,
    allowed: &[&str],
    report: &mut ValidationReport,
) {
    let Some(value) = table.get(section) else {
        return;
    };
    let Some(section_table) = value.as_table() else {
        report.push_error(format!("{section} must be a table"));
        return;
    };
    let allowed: HashSet<&str> = allowed.iter().copied().collect();
    for key in section_table.keys() {
        if !allowed.contains(key.as_str()) {
            report.push_warning(format!("unknown key {section}.{key} (will be ignored)"));
        }
    }
}
