use std::{collections::HashSet, path::Path};

use clipcat_cli::config::{ValidationReport, check_parent_writable, check_readable_file};
use snafu::ResultExt;

use crate::config::{Config, Error, SnippetConfig, error, expand_path};

/// Validates a configuration file and returns a report of issues.
///
/// # Errors
///
/// Returns an error if the file cannot be read or parsed as TOML/config schema.
#[expect(
    clippy::too_many_lines,
    reason = "Validation collects many independent checks in one place for clarity"
)]
pub fn validate_file<P: AsRef<Path>>(path: P) -> Result<ValidationReport, Error> {
    let path = path.as_ref();
    let mut report = ValidationReport::new(path.to_path_buf());

    let data = std::fs::read_to_string(path)
        .context(error::OpenConfigSnafu { filename: path.to_path_buf() })?;

    let value: toml::Value =
        toml::from_str(&data).context(error::ParseConfigSnafu { filename: path.to_path_buf() })?;
    report_unknown_keys(&value, &mut report);

    let mut config: Config =
        toml::from_str(&data).context(error::ParseConfigSnafu { filename: path.to_path_buf() })?;

    // Resolve paths similarly to load(), but without side effects (no log
    // registry).
    match config.log.file_path.as_ref().map(expand_path) {
        Some(Ok(p)) => config.log.file_path = Some(p),
        Some(Err(err)) => report.push_error(format!("log.file_path: {err}")),
        None => {}
    }

    match config.grpc.access_token_file_path.as_ref().map(expand_path) {
        Some(Ok(p)) => config.grpc.access_token_file_path = Some(p),
        Some(Err(err)) => report.push_error(format!("grpc.access_token_file_path: {err}")),
        None => {}
    }

    match expand_path(&config.history_file_path) {
        Ok(p) => config.history_file_path = p,
        Err(err) => report.push_error(format!("history_file_path: {err}")),
    }

    match expand_path(&config.pid_file) {
        Ok(p) => config.pid_file = p,
        Err(err) => report.push_error(format!("pid_file: {err}")),
    }

    match expand_path(&config.grpc.local_socket) {
        Ok(p) => config.grpc.local_socket = p,
        Err(err) => report.push_error(format!("grpc.local_socket: {err}")),
    }

    // Semantic checks.
    if !config.grpc.enable_http && !config.grpc.enable_local_socket {
        report.push_error(
            "grpc: both enable_http and enable_local_socket are false; daemon would have no gRPC \
             endpoint",
        );
    }

    if config.grpc.enable_http && config.grpc.port == 0 {
        report.push_warning(
            "grpc.port is 0 (ephemeral port); this is usually not intended for a daemon",
        );
    }

    let metrics_enabled = config.metrics.enable;
    let grpc_http_enabled = config.grpc.enable_http;
    if metrics_enabled && grpc_http_enabled {
        let same_host = config.metrics.host == config.grpc.host;
        let same_port = config.metrics.port == config.grpc.port;
        if same_host && same_port {
            report.push_error("metrics and gRPC HTTP are configured to the same host:port");
        }
    }

    if config.grpc.access_token.is_some() && config.grpc.access_token_file_path.is_some() {
        report.push_warning(
            "grpc.access_token and grpc.access_token_file_path are both set; file content takes \
             precedence at runtime when readable",
        );
    }

    if let Some(path) = &config.grpc.access_token_file_path {
        check_readable_file(path, "grpc.access_token_file_path", &mut report);
    }

    if config.max_history == 0 {
        report.push_warning("max_history is 0; clipboard history capacity will be zero");
    }

    if config.primary_threshold_ms < 0 {
        report.push_warning("primary_threshold_ms is negative; expected non-negative milliseconds");
    }

    if config.max_incremental_change_chars == Some(0) {
        report.push_warning(
            "max_incremental_change_chars is 0; this disables incremental deduplication in a \
             likely unintended way",
        );
    }

    if config.watcher.filter_text_min_length > config.watcher.filter_text_max_length {
        report.push_error(format!(
            "watcher.filter_text_min_length ({}) is greater than watcher.filter_text_max_length \
             ({})",
            config.watcher.filter_text_min_length, config.watcher.filter_text_max_length
        ));
    }

    if config.watcher.filter_image_max_size == 0 {
        report.push_warning("watcher.filter_image_max_size is 0; all images may be filtered out");
    }

    if !config.watcher.enable_clipboard
        && !config.watcher.enable_primary
        && !config.watcher.enable_secondary
    {
        report.push_warning("watcher: all clipboard kinds are disabled; nothing will be captured");
    }

    if let Err(err) = regex::RegexSet::new(&config.watcher.denied_text_regex_patterns) {
        report.push_error(format!(
            "watcher.denied_text_regex_patterns: invalid regex pattern: {err}"
        ));
    }

    for (index, rule) in config.watcher.transforms.iter().enumerate() {
        if let clipcat_server::TransformRule::ReplaceRegex { pattern, .. } = rule
            && let Err(err) = regex::Regex::new(pattern)
        {
            report.push_error(format!(
                "watcher.transforms[{index}] (replace_regex): invalid regex pattern `{pattern}`: \
                 {err}"
            ));
        }
    }

    if config.watcher.sensitive_x11_atoms.is_some() {
        report.push_warning(
            "watcher.sensitive_x11_atoms is deprecated; use watcher.sensitive_mime_types instead",
        );
    }

    if let Some(selection_sync) = &config.selection_sync {
        if !config.synchronize_selection_with_clipboard {
            report.push_warning(
                "selection_sync is set; it takes precedence over \
                 synchronize_selection_with_clipboard=false",
            );
        }
        for (name, targets) in [
            ("selection_sync.clipboard", &selection_sync.clipboard),
            ("selection_sync.primary", &selection_sync.primary),
            ("selection_sync.secondary", &selection_sync.secondary),
        ] {
            let mut seen = HashSet::new();
            for target in targets {
                if !seen.insert(*target) {
                    report.push_warning(format!("{name} contains duplicate target {target:?}"));
                }
            }
        }
    }

    // Path existence/permission hints (non-fatal where appropriate).
    check_parent_writable(&config.history_file_path, "history_file_path", &mut report);
    check_parent_writable(&config.pid_file, "pid_file", &mut report);
    if config.grpc.enable_local_socket {
        check_parent_writable(&config.grpc.local_socket, "grpc.local_socket", &mut report);
    }
    if let Some(path) = &config.log.file_path {
        check_parent_writable(path, "log.file_path", &mut report);
    }

    // Snippets.
    let mut snippet_names = HashSet::new();
    for (i, snippet) in config.snippets.iter().enumerate() {
        match snippet {
            SnippetConfig::Text { name, content } => {
                if name.trim().is_empty() {
                    report.push_warning(format!("snippets[{i}]: name is empty"));
                }
                if content.is_empty() {
                    report.push_warning(format!("snippets[{i}] ({name}): text content is empty"));
                }
                if !snippet_names.insert(name.clone()) {
                    report.push_warning(format!("snippets[{i}]: duplicate snippet name {name:?}"));
                }
            }
            SnippetConfig::File { name, path } => {
                if name.trim().is_empty() {
                    report.push_warning(format!("snippets[{i}]: name is empty"));
                }
                if !snippet_names.insert(name.clone()) {
                    report.push_warning(format!("snippets[{i}]: duplicate snippet name {name:?}"));
                }
                match expand_path(path) {
                    Ok(path) => check_readable_file(
                        &path,
                        &format!("snippets[{i}] ({name}) path"),
                        &mut report,
                    ),
                    Err(err) => report.push_error(format!("snippets[{i}] ({name}) path: {err}")),
                }
            }
            SnippetConfig::Directory { name, path } => {
                if name.trim().is_empty() {
                    report.push_warning(format!("snippets[{i}]: name is empty"));
                }
                if !snippet_names.insert(name.clone()) {
                    report.push_warning(format!("snippets[{i}]: duplicate snippet name {name:?}"));
                }
                match expand_path(path) {
                    Ok(path) => {
                        if !path.exists() {
                            report.push_error(format!(
                                "snippets[{i}] ({name}) directory does not exist: {}",
                                path.display()
                            ));
                        } else if !path.is_dir() {
                            report.push_error(format!(
                                "snippets[{i}] ({name}) is not a directory: {}",
                                path.display()
                            ));
                        }
                    }
                    Err(err) => report.push_error(format!("snippets[{i}] ({name}) path: {err}")),
                }
            }
        }
    }

    Ok(report)
}

fn report_unknown_keys(value: &toml::Value, report: &mut ValidationReport) {
    let Some(table) = value.as_table() else {
        report.push_error("top-level config must be a TOML table");
        return;
    };

    let allowed_top: HashSet<&str> = [
        "daemonize",
        "pid_file",
        "primary_threshold_ms",
        "max_incremental_change_chars",
        "max_history",
        "clear_history_on_start",
        "synchronize_selection_with_clipboard",
        "selection_sync",
        "history_file_path",
        "snippet_directory",
        "history_flush_interval_seconds",
        "log",
        "watcher",
        "grpc",
        "dbus",
        "metrics",
        "desktop_notification",
        "snippets",
    ]
    .into_iter()
    .collect();

    for key in table.keys() {
        if !allowed_top.contains(key.as_str()) {
            report.push_warning(format!("unknown top-level key {key:?} (will be ignored)"));
        }
    }

    check_nested_unknown_keys(
        table,
        "grpc",
        &[
            "enable_http",
            "enable_local_socket",
            "host",
            "port",
            "local_socket",
            "access_token",
            "access_token_file_path",
        ],
        report,
    );
    check_nested_unknown_keys(table, "metrics", &["enable", "host", "port"], report);
    check_nested_unknown_keys(table, "dbus", &["enable", "identifier"], report);
    check_nested_unknown_keys(
        table,
        "selection_sync",
        &["clipboard", "primary", "secondary"],
        report,
    );
    check_nested_unknown_keys(
        table,
        "desktop_notification",
        &["enable", "timeout_ms", "long_plaintext_length"],
        report,
    );
    check_nested_unknown_keys(
        table,
        "watcher",
        &[
            "enable_clipboard",
            "enable_primary",
            "enable_secondary",
            "sensitive_mime_types",
            "sensitive_x11_atoms",
            "filter_text_min_length",
            "filter_text_max_length",
            "denied_text_regex_patterns",
            "capture_image",
            "preserve_last_content_on_unavailable",
            "filter_image_max_size",
            "transforms",
        ],
        report,
    );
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
