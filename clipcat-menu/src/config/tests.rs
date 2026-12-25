use super::{
    Config, DEFAULT_CONFIG_TOML, default_finder, default_line_length, default_menu_length,
};
use crate::finder::FinderType;

#[test]
fn test_partial_config_preserves_defaults() {
    let toml_str = r#"
finder = "rofi"
"#;
    let config: Config = toml::from_str(toml_str).unwrap();
    assert_eq!(config.preview_length, 80, "preview_length should default to 80");
}

#[test]
fn test_all_fields_set() {
    let toml_str = r#"
preview_length = 100
finder = "dmenu"
"#;
    let config: Config = toml::from_str(toml_str).unwrap();
    assert_eq!(config.preview_length, 100);
    assert_eq!(config.finder, FinderType::Dmenu);
}

#[test]
fn test_default_implementation() {
    let defaults = Config::default();
    assert_eq!(defaults.preview_length, 80);
}

#[test]
fn test_empty_toml_defaults_match_config_default() {
    let toml_str = "";
    let from_toml: Config = toml::from_str(toml_str).unwrap();
    let from_default = Config::default();
    assert_eq!(from_toml.preview_length, from_default.preview_length);
    assert_eq!(from_toml.finder, from_default.finder);
    assert_eq!(from_toml.grpc_max_message_size, from_default.grpc_max_message_size);
    assert_eq!(from_toml.after_insert, from_default.after_insert);
    assert_eq!(from_toml.log.level, from_default.log.level);
}

#[test]
fn test_comprehensive_toml_defaults_match_config_default() {
    let finder = default_finder();
    let line_length = default_line_length();
    let menu_length = default_menu_length();
    let toml_str = format!(
        r#"
preview_length = 80
finder = "{finder}"
grpc_max_message_size = 8388608

[rofi]
line_length = {line_length}
menu_length = {menu_length}
menu_prompt = "Clipcat"
extra_arguments = []

[dmenu]
line_length = {line_length}
menu_length = {menu_length}
menu_prompt = "Clipcat"
extra_arguments = []

[fuzzel]
line_length = {line_length}
menu_length = {menu_length}
menu_prompt = "Clipcat"
extra_arguments = []

[choose]
line_length = {line_length}
menu_length = {menu_length}
menu_prompt = "Clipcat"
extra_arguments = []

[custom_finder]
program = "fzf"
args = []

[log]
emit_journald = false
emit_stdout = false
emit_stderr = false
level = "INFO"
"#
    );
    let from_toml: Config = toml::from_str(&toml_str).unwrap();
    let from_default = Config::default();
    assert_eq!(from_toml.preview_length, from_default.preview_length);
    assert_eq!(from_toml.finder, from_default.finder);
    assert_eq!(from_toml.grpc_max_message_size, from_default.grpc_max_message_size);
    assert_eq!(from_toml.rofi, from_default.rofi);
    assert_eq!(from_toml.dmenu, from_default.dmenu);
    assert_eq!(from_toml.fuzzel, from_default.fuzzel);
    assert_eq!(from_toml.choose, from_default.choose);
    assert_eq!(from_toml.custom_finder, from_default.custom_finder);
    assert_eq!(from_toml.after_insert, from_default.after_insert);
    assert_eq!(from_toml.log.level, from_default.log.level);
}

#[test]
fn test_finder_defaults() {
    let expected_menu_length = default_menu_length();
    let expected_line_length = default_line_length();

    let config: Config = toml::from_str("finder = \"rofi\"").unwrap();
    assert_eq!(config.rofi.as_ref().unwrap().menu_length, expected_menu_length);
    assert_eq!(config.rofi.as_ref().unwrap().line_length, expected_line_length);

    let config: Config = toml::from_str("finder = \"dmenu\"").unwrap();
    assert_eq!(config.dmenu.as_ref().unwrap().menu_length, expected_menu_length);
    assert_eq!(config.dmenu.as_ref().unwrap().line_length, expected_line_length);

    let config: Config = toml::from_str("finder = \"fuzzel\"").unwrap();
    assert_eq!(config.fuzzel.as_ref().unwrap().menu_length, expected_menu_length);
    assert_eq!(config.fuzzel.as_ref().unwrap().line_length, expected_line_length);

    let config: Config = toml::from_str("finder = \"choose\"").unwrap();
    assert_eq!(config.choose.as_ref().unwrap().menu_length, expected_menu_length);
    assert_eq!(config.choose.as_ref().unwrap().line_length, expected_line_length);
}

#[test]
fn test_embedded_default_config_is_deserializable() {
    let config: Config =
        toml::from_slice(DEFAULT_CONFIG_TOML).expect("embedded default config must parse");
    let default = Config::default();
    assert_eq!(config.preview_length, default.preview_length);
    assert_eq!(config.grpc_max_message_size, default.grpc_max_message_size);
    assert_eq!(config.log.level, default.log.level);
    // finder is platform-dependent and intentionally omitted from template.
    assert_eq!(config.finder, default.finder);

    drop(toml::to_string_pretty(&config).expect("parsed default config should serialize"));
}

#[cfg(target_os = "macos")]
#[test]
fn test_macos_defaults() {
    assert_eq!(default_finder(), FinderType::Choose);
    assert_eq!(default_menu_length(), 15);
    assert_eq!(default_line_length(), 70);
}

#[cfg(all(
    unix,
    not(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "android",
        target_os = "emscripten"
    ))
))]
#[test]
fn test_non_apple_unix_defaults() {
    assert_eq!(default_finder(), FinderType::Rofi);
    assert_eq!(default_menu_length(), 30);
    assert_eq!(default_line_length(), 100);
}

#[test]
fn test_config_fields() {
    let config = Config::default();
    assert_eq!(config.grpc_max_message_size, 8 * 1024 * 1024);
    assert_eq!(config.log.level, tracing::Level::INFO);

    let custom = crate::config::CustomFinder::default();
    assert_eq!(custom.program, "fzf");
    assert!(custom.args.is_empty(), "expected custom finder to have no default args");

    assert!(config.access_token().is_none());
    let mut config = config;
    config.access_token = Some("test_token".to_string());
    assert_eq!(config.access_token(), Some("test_token".to_string()));
}

#[test]
fn test_path_functions() {
    let path = Config::default_path();
    assert!(path.to_string_lossy().contains("clipcat-menu"));

    let path = Config::search_config_file_path();
    assert!(path.to_string_lossy().contains("clipcat-menu"));
}

#[test]
fn test_toml_parsing() {
    let result: Result<Config, _> = toml::from_str("invalid toml [[[");
    assert!(result.is_err());

    let test_cases = vec![
        ("\"rofi\"", FinderType::Rofi),
        ("\"dmenu\"", FinderType::Dmenu),
        ("\"fuzzel\"", FinderType::Fuzzel),
        ("\"choose\"", FinderType::Choose),
        ("\"custom\"", FinderType::Custom),
        ("\"fzf\"", FinderType::Fzf),
        ("\"skim\"", FinderType::Skim),
        ("\"builtin\"", FinderType::Builtin),
    ];
    for (input, expected) in test_cases {
        let toml_str = format!("finder = {input}");
        let config: Config = toml::from_str(&toml_str).unwrap();
        assert_eq!(config.finder, expected, "Failed for input: {input}");
    }

    let toml_str = r#"
server_endpoint = "http://localhost:8080"
preview_length = 100
finder = "rofi"
"#;
    let config: Config = toml::from_str(toml_str).unwrap();
    assert_eq!(config.preview_length, 100);
    assert_eq!(config.finder, FinderType::Rofi);
}

#[test]
fn test_validate_embedded_default_config_has_no_errors_or_endpoint_warnings() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("clipcat-menu.toml");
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
    let path = dir.path().join("clipcat-menu.toml");
    std::fs::write(&path, b"unknown_field_1 = \"rofi\"\n").unwrap();
    let report = crate::config::validate_file(&path).unwrap();
    assert!(report.lines().iter().any(|l| l.contains("unknown top-level key")));
}

#[test]
fn test_validate_reports_custom_finder_with_empty_program() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("clipcat-menu.toml");
    std::fs::write(&path, b"finder = \"custom\"\n\n[custom_finder]\nprogram = \"\"\nargs = []\n")
        .unwrap();
    let report = crate::config::validate_file(&path).unwrap();
    assert!(report.has_errors(), "errors: {:?}", report.lines());
    assert!(report.lines().iter().any(|l| l.contains("custom_finder.program")));
}

#[test]
fn test_after_insert_command_parsing() {
    let config: Config = toml::from_str(
        r#"
[after_insert]
program = "xdotool"
args = ["key", "--clearmodifiers", "ctrl+v"]
"#,
    )
    .unwrap();
    let action = config.after_insert.expect("after_insert should be present");
    assert_eq!(action.program, "xdotool");
    assert_eq!(action.args, vec!["key", "--clearmodifiers", "ctrl+v"]);

    let config: Config = toml::from_str(
        r#"
[after_insert]
program = "wtype"
"#,
    )
    .unwrap();
    let action = config.after_insert.expect("after_insert should be present");
    assert_eq!(action.program, "wtype");
    assert_eq!(action.args, Vec::<String>::new());
}

#[test]
fn test_validate_reports_after_insert_with_empty_program() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("clipcat-menu.toml");
    std::fs::write(&path, b"[after_insert]\nprogram = \"\"\nargs = []\n").unwrap();
    let report = crate::config::validate_file(&path).unwrap();
    assert!(report.has_errors(), "errors: {:?}", report.lines());
    assert!(report.lines().iter().any(|l| l.contains("after_insert.program")));
}

#[test]
fn test_validate_accepts_valid_after_insert() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("clipcat-menu.toml");
    std::fs::write(
        &path,
        b"finder = \"rofi\"\n[after_insert]\nprogram = \"xdotool\"\nargs = [\"key\", \"ctrl+v\"]\n",
    )
    .unwrap();
    let report = crate::config::validate_file(&path).unwrap();
    assert!(!report.has_errors(), "errors: {:?}", report.lines());
}

#[test]
fn test_validate_reports_unknown_after_insert_key() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("clipcat-menu.toml");
    std::fs::write(&path, b"[after_insert]\nprogram = \"xdotool\"\nunknown = 1\n").unwrap();
    let report = crate::config::validate_file(&path).unwrap();
    assert!(report.lines().iter().any(|l| l.contains("unknown key after_insert.unknown")));
}
