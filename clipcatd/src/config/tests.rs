use super::Config;
use crate::config::DEFAULT_CONFIG_TOML;

#[test]
fn test_max_history_zero_disables_history() {
    let toml_str = "daemonize = false\nmax_history = 0\n";
    let config: Config = toml::from_str(toml_str).unwrap();
    assert_eq!(config.max_history, 0);
}

#[test]
fn test_serialization_roundtrip() {
    let config = Config::default();
    let serialized = toml::to_string_pretty(&config).expect("Config should serialize");
    let deserialized: Config = toml::from_str(&serialized).expect("Config should deserialize");
    assert_eq!(config.daemonize, deserialized.daemonize);
    assert_eq!(config.max_history, deserialized.max_history);
    assert_eq!(config.primary_threshold_ms, deserialized.primary_threshold_ms);
    assert_eq!(config.max_incremental_change_chars, deserialized.max_incremental_change_chars);
    assert_eq!(config.clear_history_on_start, deserialized.clear_history_on_start);
    assert_eq!(
        config.synchronize_selection_with_clipboard,
        deserialized.synchronize_selection_with_clipboard
    );
    assert_eq!(config.snippets.len(), deserialized.snippets.len());
}

#[test]
fn test_partial_config_uses_defaults() {
    let toml_str = r"max_history = 100";
    let config: Config = toml::from_str(toml_str).expect("Should parse partial config");
    assert_eq!(config.max_history, 100);
    assert!(config.daemonize);
    assert_eq!(config.primary_threshold_ms, 5000);
    assert_eq!(config.max_incremental_change_chars, None);
    assert!(!config.clear_history_on_start);
    assert!(config.synchronize_selection_with_clipboard);
    assert!(config.snippets.is_empty(), "expected default config to have no snippets");
}

#[test]
fn test_embedded_default_config_is_deserializable() {
    let config: Config =
        toml::from_slice(DEFAULT_CONFIG_TOML).expect("embedded default config must parse");
    let default = Config::default();
    assert_eq!(config.daemonize, default.daemonize);
    assert_eq!(config.max_history, default.max_history);
    assert_eq!(config.primary_threshold_ms, default.primary_threshold_ms);
    assert_eq!(config.max_incremental_change_chars, default.max_incremental_change_chars);
    assert_eq!(config.clear_history_on_start, default.clear_history_on_start);
    assert_eq!(
        config.synchronize_selection_with_clipboard,
        default.synchronize_selection_with_clipboard
    );
    assert_eq!(config.history_flush_interval_seconds, default.history_flush_interval_seconds);
    assert_eq!(config.grpc.enable_http, default.grpc.enable_http);
    assert_eq!(config.grpc.enable_local_socket, default.grpc.enable_local_socket);
    assert_eq!(config.grpc.host, default.grpc.host);
    assert_eq!(config.grpc.port, default.grpc.port);
    assert_eq!(config.watcher.enable_clipboard, default.watcher.enable_clipboard);
    assert_eq!(config.watcher.enable_primary, default.watcher.enable_primary);
    assert_eq!(config.watcher.capture_image, default.watcher.capture_image);
    assert_eq!(config.metrics.enable, default.metrics.enable);
    assert_eq!(config.metrics.port, default.metrics.port);
    assert_eq!(config.desktop_notification.enable, default.desktop_notification.enable);
    assert_eq!(config.dbus.enable, default.dbus.enable);
    assert_eq!(config.snippets.len(), 0);

    drop(toml::to_string_pretty(&config).expect("parsed default config should serialize"));
}

#[test]
fn test_validate_embedded_default_config_has_no_errors() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("clipcatd.toml");
    std::fs::write(&path, DEFAULT_CONFIG_TOML).unwrap();
    let report = crate::config::validate_file(&path).unwrap();
    assert!(!report.has_errors(), "errors: {:?}", report.lines());
}

#[test]
fn test_validate_reports_unknown_key() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("clipcatd.toml");
    std::fs::write(&path, b"max_history12345 = 10\n").unwrap();
    let report = crate::config::validate_file(&path).unwrap();
    assert!(report.lines().iter().any(|l| l.contains("unknown top-level key")));
}

#[test]
fn test_validate_reports_invalid_regex() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("clipcatd.toml");
    std::fs::write(&path, b"[watcher]\ndenied_text_regex_patterns = [\"(\"]\n").unwrap();
    let report = crate::config::validate_file(&path).unwrap();
    assert!(report.has_errors(), "errors: {:?}", report.lines());
    assert!(report.lines().iter().any(|l| l.contains("invalid regex pattern")));
}

#[test]
fn test_validate_reports_no_grpc_listener() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("clipcatd.toml");
    std::fs::write(&path, b"[grpc]\nenable_http = false\nenable_local_socket = false\n").unwrap();
    let report = crate::config::validate_file(&path).unwrap();
    assert!(report.has_errors(), "errors: {:?}", report.lines());
    assert!(report.lines().iter().any(|l| l.contains("no gRPC endpoint")));
}

#[test]
fn test_selection_sync_config_overrides_legacy_toggle() {
    let toml_str = r#"
        synchronize_selection_with_clipboard = false
        [selection_sync]
        clipboard = ["primary", "secondary"]
        primary = ["clipboard"]
        secondary = ["clipboard", "primary"]
    "#;
    let config: Config = toml::from_str(toml_str).expect("config should parse");
    let targets = config.resolved_selection_sync_targets();
    assert_eq!(
        targets,
        [
            vec![clipcat_base::ClipboardKind::Primary, clipcat_base::ClipboardKind::Secondary],
            vec![clipcat_base::ClipboardKind::Clipboard],
            vec![clipcat_base::ClipboardKind::Clipboard, clipcat_base::ClipboardKind::Primary],
        ]
    );
}

#[test]
fn test_legacy_synchronize_selection_with_clipboard_maps_to_bidirectional_targets() {
    let config: Config = toml::from_str("synchronize_selection_with_clipboard = true").unwrap();
    assert_eq!(
        config.resolved_selection_sync_targets(),
        [
            vec![clipcat_base::ClipboardKind::Primary],
            vec![clipcat_base::ClipboardKind::Clipboard],
            Vec::new(),
        ]
    );

    let config: Config = toml::from_str("synchronize_selection_with_clipboard = false").unwrap();
    assert_eq!(config.resolved_selection_sync_targets(), [Vec::new(), Vec::new(), Vec::new()]);
}

#[test]
fn test_validate_accepts_selection_sync_table() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("clipcatd.toml");
    std::fs::write(
        &path,
        br#"
[selection_sync]
clipboard = ["primary", "secondary"]
primary = ["clipboard", "secondary"]
secondary = ["clipboard", "primary"]
"#,
    )
    .unwrap();
    let report = crate::config::validate_file(&path).unwrap();
    assert!(!report.has_errors(), "errors: {:?}", report.lines());
    assert!(
        !report.lines().iter().any(|l| l.contains("unknown top-level key")),
        "lines: {:?}",
        report.lines()
    );
}

#[test]
fn test_validate_accepts_watcher_transforms() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("clipcatd.toml");
    std::fs::write(
        &path,
        br#"
[[watcher.transforms]]
type = "trim"

[[watcher.transforms]]
type = "normalize_line_endings"

[[watcher.transforms]]
type = "strip_url_tracking_params"
denylist = ["utm_*", "fbclid"]

[[watcher.transforms]]
type = "replace_regex"
pattern = "foo"
replacement = "bar"
"#,
    )
    .unwrap();
    let report = crate::config::validate_file(&path).unwrap();
    assert!(!report.has_errors(), "errors: {:?}", report.lines());
    assert!(
        !report.lines().iter().any(|l| l.contains("unknown key watcher.transforms")),
        "lines: {:?}",
        report.lines()
    );
}

#[test]
fn test_validate_reports_invalid_transform_regex() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("clipcatd.toml");
    std::fs::write(
        &path,
        br#"
[[watcher.transforms]]
type = "replace_regex"
pattern = "("
replacement = "x"
"#,
    )
    .unwrap();
    let report = crate::config::validate_file(&path).unwrap();
    assert!(report.has_errors(), "errors: {:?}", report.lines());
    assert!(
        report
            .lines()
            .iter()
            .any(|l| l.contains("watcher.transforms[0]") && l.contains("invalid regex pattern")),
        "lines: {:?}",
        report.lines()
    );
}
