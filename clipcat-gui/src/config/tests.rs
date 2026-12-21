use super::{Config, SaveDialogBackend};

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
