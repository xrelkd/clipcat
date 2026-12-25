use super::{Config, DEFAULT_CONFIG_TOML, SaveDialogBackend};

#[test]
fn default_save_dialog_backends_prefer_rfd() {
    let config = Config::default();
    assert_eq!(
        config.manager.save_dialog_backends,
        vec![
            SaveDialogBackend::Rfd,
            SaveDialogBackend::Zenity,
            SaveDialogBackend::Kdialog,
            SaveDialogBackend::Yad,
        ]
    );
}

#[test]
fn deserialize_manager_save_dialog_backends_from_config() {
    let config: Config = toml::from_str(
        r#"
            [manager]
            save_dialog_backends = ["kdialog", "rfd", "zenity"]
            "#,
    )
    .unwrap_or_else(|err| panic!("config should parse: {err}"));
    assert_eq!(
        config.manager.save_dialog_backends,
        vec![SaveDialogBackend::Kdialog, SaveDialogBackend::Rfd, SaveDialogBackend::Zenity]
    );
}

#[test]
fn deserialize_manager_font_config() {
    let config: Config = toml::from_str(
        r#"
            [manager.font]
            families = ["Monaco Nerd Font Mono", "Noto Sans CJK TC"]
            paths = ["~/.local/share/fonts/MonacoNerdFontMono-Regular.ttf"]
            "#,
    )
    .unwrap_or_else(|err| panic!("config should parse: {err}"));
    assert_eq!(
        config.manager.font.families,
        vec!["Monaco Nerd Font Mono".to_string(), "Noto Sans CJK TC".to_string()]
    );
    assert_eq!(config.manager.font.paths.len(), 1);
}

#[test]
fn combine_separator_resolves_escape_sequences() {
    let config: Config = toml::from_str(
        r#"
            [manager]
            combine_separator = "\\n---\\t"
            "#,
    )
    .unwrap_or_else(|err| panic!("config should parse: {err}"));
    assert_eq!(config.manager.resolved_combine_separator(), "\n---\t");
    assert_eq!(Config::default().manager.resolved_combine_separator(), "\n");
}

#[test]
fn embedded_default_config_is_deserializable() {
    let config: Config =
        toml::from_slice(DEFAULT_CONFIG_TOML).expect("embedded default config must parse");
    let default = Config::default();
    assert_eq!(config.daemon.grpc_max_message_size, default.daemon.grpc_max_message_size);
    assert_eq!(config.daemon.preview_length, default.daemon.preview_length);
    assert_eq!(config.daemon.autostart, default.daemon.autostart);
    assert_eq!(config.daemon.program, default.daemon.program);
    assert_eq!(config.tray.menu_length, default.tray.menu_length);
    assert_eq!(config.manager.save_dialog_backends, default.manager.save_dialog_backends);
    assert_eq!(config.manager.combine_separator, default.manager.combine_separator);
    assert_eq!(config.log.level, default.log.level);

    drop(toml::to_string_pretty(&config).expect("parsed default config should serialize"));
}

#[test]
fn daemon_autostart_defaults_to_if_needed() {
    let config = Config::default();
    assert_eq!(config.daemon.autostart, crate::config::DaemonAutostart::IfNeeded);
    assert_eq!(config.daemon.program, std::path::PathBuf::from("clipcatd"));
}

#[test]
fn daemon_autostart_accepts_kebab_case_alias() {
    let config: Config = toml::from_str(
        r#"
[daemon]
autostart = "if-needed"
"#,
    )
    .expect("config should parse");
    assert_eq!(config.daemon.autostart, crate::config::DaemonAutostart::IfNeeded);

    let config: Config = toml::from_str(
        r#"
[daemon]
autostart = "ifneeded"
"#,
    )
    .expect("config should parse");
    assert_eq!(config.daemon.autostart, crate::config::DaemonAutostart::IfNeeded);
}

#[test]
fn test_validate_embedded_default_config_has_no_errors_or_endpoint_warnings() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("clipcat-gui.toml");
    std::fs::write(&path, DEFAULT_CONFIG_TOML).unwrap();
    let report = crate::config::validate_file(&path).unwrap();
    assert!(!report.has_errors(), "errors: {:?}", report.lines());
    assert!(
        !report.lines().iter().any(|l| l.contains("endpoint")),
        "unexpected endpoint warning: {:?}",
        report.lines()
    );
}

#[test]
fn test_validate_accepts_known_gui_keys() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("clipcat-gui.toml");
    std::fs::write(
        &path,
        br#"
[daemon]
preview_length = 80
autostart = "if_needed"
program = "clipcatd"

[tray]
menu_length = 20
"#,
    )
    .unwrap();
    let report = crate::config::validate_file(&path).unwrap();
    assert!(!report.has_errors(), "errors: {:?}", report.lines());
    assert!(
        !report.lines().iter().any(|l| l.contains("unknown key")),
        "unexpected unknown-key warning: {:?}",
        report.lines()
    );
}

#[test]
fn test_validate_reports_unknown_key() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("clipcat-gui.toml");
    std::fs::write(&path, b"[daemon]\nendpoint1 = \"unix:///tmp/x.sock\"\n").unwrap();
    let report = crate::config::validate_file(&path).unwrap();
    assert!(report.lines().iter().any(|l| l.contains("unknown key daemon.endpoint1")));
}
