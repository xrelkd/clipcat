use std::{collections::HashSet, path::PathBuf, sync::Arc};

use eframe::egui;

use crate::config::FontConfig;

pub(super) fn configure_style(ctx: &egui::Context) {
    ctx.all_styles_mut(|style| {
        for (text_style, font_id) in &mut style.text_styles {
            let size = match text_style {
                egui::TextStyle::Heading => 24.0,
                egui::TextStyle::Body | egui::TextStyle::Button => 18.0,
                egui::TextStyle::Monospace | egui::TextStyle::Small => 16.0,
                egui::TextStyle::Name(_) => font_id.size + 2.0,
            };
            font_id.size = size;
        }
    });
}

pub(super) fn configure_fonts(ctx: &egui::Context, font: &FontConfig) {
    #[cfg(target_os = "linux")]
    {
        // Prefer on-demand system fallback (script-aware via
        // fontique/fontconfig).
        ctx.add_font_provider(Arc::new(egui_system_font_provider::SystemFontProvider::new()));

        // User-configured fonts take priority when explicitly provided.
        preload_configured_fonts(ctx, font);

        // Best-effort eager fallback for environments where the on-demand
        // provider cannot resolve fonts (or for glyphs not covered by the
        // provider).
        preload_fallback_fonts(ctx);
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (ctx, font);
    }
}

#[cfg(target_os = "linux")]
fn preload_configured_fonts(ctx: &egui::Context, font: &FontConfig) {
    let mut seen: HashSet<PathBuf> = HashSet::new();
    let mut loaded = 0usize;

    for path in &font.paths {
        load_font_path(ctx, path, &mut seen, &mut loaded, egui::FontPriority::Highest);
    }

    for family in &font.families {
        let query = format!(":family={family}");
        let Some(path) = fc_match_file(&query) else {
            tracing::warn!("Configured font family not found via fontconfig: {family}");
            continue;
        };
        load_font_path(ctx, &path, &mut seen, &mut loaded, egui::FontPriority::Highest);
    }
}

#[cfg(target_os = "linux")]
fn preload_fallback_fonts(ctx: &egui::Context) {
    let mut seen: HashSet<PathBuf> = HashSet::new();
    let mut loaded = 0usize;

    for query in fallback_font_queries() {
        let Some(path) = fc_match_file(&query) else {
            continue;
        };
        load_font_path(ctx, &path, &mut seen, &mut loaded, egui::FontPriority::Lowest);
    }

    if loaded == 0 {
        tracing::debug!("No extra fallback fonts preloaded for clipcat-gui manager");
    }
}

#[cfg(target_os = "linux")]
fn load_font_path(
    ctx: &egui::Context,
    path: &std::path::Path,
    seen: &mut HashSet<PathBuf>,
    loaded: &mut usize,
    priority: egui::FontPriority,
) {
    if !seen.insert(path.to_path_buf()) {
        return;
    }
    let data = match std::fs::read(path) {
        Ok(data) => data,
        Err(err) => {
            tracing::debug!("Failed to read font {}: {err}", path.display());
            return;
        }
    };

    let name = format!("font-{}-{loaded}", priority_name(priority));
    tracing::debug!("Loaded font for clipcat-gui manager: {}", path.display());
    ctx.add_font(egui::FontInsert::new(
        &name,
        egui::FontData::from_owned(data),
        vec![
            egui::InsertFontFamily { family: egui::FontFamily::Proportional, priority },
            egui::InsertFontFamily { family: egui::FontFamily::Monospace, priority },
        ],
    ));
    *loaded += 1;
}

#[cfg(target_os = "linux")]
const fn priority_name(priority: egui::FontPriority) -> &'static str {
    match priority {
        egui::FontPriority::Highest => "highest",
        egui::FontPriority::Lowest => "lowest",
    }
}

#[cfg(target_os = "linux")]
fn fallback_font_queries() -> Vec<String> {
    const LANGS: &[&str] = &[
        "zh", "ja", "ko", "ru", "uk", "bg", "ar", "fa", "he", "hi", "th", "lo", "km", "my", "ka",
        "hy", "am",
    ];
    let mut queries: Vec<String> = LANGS.iter().map(|lang| format!(":lang={lang}")).collect();
    queries.extend(
        [
            "Noto Sans CJK SC",
            "Noto Sans CJK TC",
            "Noto Sans CJK JP",
            "Noto Sans CJK KR",
            "Noto Sans Mono CJK SC",
            "Noto Sans Mono CJK TC",
            "Noto Color Emoji",
            "Noto Emoji",
            "Noto Sans Symbols2",
            "Noto Sans Symbols",
            "Symbola",
            "Unifont",
        ]
        .into_iter()
        .map(|family| format!(":family={family}")),
    );
    queries
}

#[cfg(target_os = "linux")]
#[expect(
    clippy::literal_string_with_formatting_args,
    reason = "fontconfig format pattern, not a Rust format arg"
)]
fn fc_match_file(query: &str) -> Option<PathBuf> {
    let output =
        std::process::Command::new("fc-match").args(["--format=%{file}", query]).output().ok()?;
    if !output.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let file = stdout.trim();
    if file.is_empty() {
        return None;
    }
    let path = PathBuf::from(file);
    if !is_supported_font_file(&path) || !path.exists() {
        return None;
    }
    Some(path)
}

#[cfg(target_os = "linux")]
fn is_supported_font_file(path: &std::path::Path) -> bool {
    path.extension().is_some_and(|ext| {
        ext.eq_ignore_ascii_case("ttf")
            || ext.eq_ignore_ascii_case("otf")
            || ext.eq_ignore_ascii_case("ttc")
            || ext.eq_ignore_ascii_case("otc")
    })
}
