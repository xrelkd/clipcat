use super::{Config, DEFAULT_CONFIG_TOML};

#[test]
fn test_default_implementation() {
    let defaults = Config::default();
    assert_eq!(defaults.preview_length, 100);
    assert_eq!(defaults.grpc_max_message_size, 8 * 1024 * 1024);
}

#[test]
fn test_partial_config_preserves_defaults() {
    let toml_str = r#"
access_token = "test_token"
"#;
    let config: Config = toml::from_str(toml_str).unwrap();
    assert_eq!(config.preview_length, 100, "preview_length should default to 100");
    assert_eq!(config.grpc_max_message_size, 8 * 1024 * 1024);
}

#[test]
fn test_all_fields_set() {
    let toml_str = r"
preview_length = 50
grpc_max_message_size = 16777216
";
    let config: Config = toml::from_str(toml_str).unwrap();
    assert_eq!(config.preview_length, 50);
    assert_eq!(config.grpc_max_message_size, 16_777_216);
}

#[test]
fn test_empty_toml_defaults_match_config_default() {
    let toml_str = "";
    let from_toml: Config = toml::from_str(toml_str).unwrap();
    let from_default = Config::default();
    assert_eq!(from_toml.preview_length, from_default.preview_length);
    assert_eq!(from_toml.grpc_max_message_size, from_default.grpc_max_message_size);
    assert_eq!(from_toml.log.level, from_default.log.level);
}

#[test]
fn test_comprehensive_toml_defaults_match_config_default() {
    let toml_str = r#"
preview_length = 100
grpc_max_message_size = 8388608

[log]
emit_journald = false
emit_stdout = false
emit_stderr = false
level = "INFO"
"#;
    let from_toml: Config = toml::from_str(toml_str).unwrap();
    let from_default = Config::default();
    assert_eq!(from_toml.server_endpoint, from_default.server_endpoint);
    assert_eq!(from_toml.preview_length, from_default.preview_length);
    assert_eq!(from_toml.grpc_max_message_size, from_default.grpc_max_message_size);
    assert_eq!(from_toml.log.level, from_default.log.level);
}

#[test]
fn test_path_functions() {
    let path = Config::default_path();
    assert!(path.to_string_lossy().contains("clipcatctl"));

    let path = Config::search_config_file_path();
    assert!(path.to_string_lossy().contains("clipcatctl"));
}

#[test]
fn test_config_fields() {
    let config = Config::default();
    assert_eq!(config.grpc_max_message_size, 8 * 1024 * 1024);
    assert_eq!(config.log.level, tracing::Level::INFO);
    assert!(config.access_token().is_none());

    let mut config = config;
    config.access_token = Some("test_token".to_string());
    assert_eq!(config.access_token(), Some("test_token".to_string()));
}

#[test]
fn test_toml_parsing() {
    let result: Result<Config, _> = toml::from_str("invalid toml [[[");
    assert!(result.is_err());

    let toml_str = r#"
server_endpoint = "http://localhost:8080"
preview_length = 50
"#;
    let config: Config = toml::from_str(toml_str).unwrap();
    assert_eq!(config.preview_length, 50);
}

#[test]
fn test_embedded_default_config_is_deserializable() {
    let config: Config =
        toml::from_slice(DEFAULT_CONFIG_TOML).expect("embedded default config must parse");
    let default = Config::default();
    assert_eq!(config.preview_length, default.preview_length);
    assert_eq!(config.grpc_max_message_size, default.grpc_max_message_size);
    assert_eq!(config.log.level, default.log.level);
    assert_eq!(config.show_source_prefix, default.show_source_prefix);
    assert!(config.access_token.is_none());

    drop(toml::to_string_pretty(&config).expect("parsed default config should serialize"));
}

#[test]
fn test_validate_embedded_default_config_has_no_errors_or_endpoint_warnings() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("clipcatctl.toml");
    std::fs::write(&path, DEFAULT_CONFIG_TOML).unwrap();
    let report = crate::config::validate_file(&path).unwrap();
    assert!(!report.has_errors(), "errors: {:?}", report.lines());
    assert!(
        !report.lines().iter().any(|l| l.contains("server_endpoint")),
        "unexpected endpoint warning: {:?}",
        report.lines()
    );
}

#[test]
fn test_validate_reports_unknown_key() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("clipcatctl.toml");
    std::fs::write(&path, b"unknown_field_1 = 10\n").unwrap();
    let report = crate::config::validate_file(&path).unwrap();
    assert!(report.lines().iter().any(|l| l.contains("unknown top-level key")));
}

#[test]
fn test_validate_reports_missing_access_token_file() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("clipcatctl.toml");
    std::fs::write(&path, b"access_token_file_path = \"/no/such/clipcat-token\"\n").unwrap();
    let report = crate::config::validate_file(&path).unwrap();
    assert!(report.has_errors(), "errors: {:?}", report.lines());
    assert!(report.lines().iter().any(|l| l.contains("access_token_file_path")));
}
