use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::Arc,
};

use eframe::egui;

pub(super) fn configure_style(ctx: &egui::Context) {
    let mut style = (*ctx.style()).clone();
    for (text_style, font_id) in &mut style.text_styles {
        let size = match text_style {
            egui::TextStyle::Heading => 24.0,
            egui::TextStyle::Body | egui::TextStyle::Button => 18.0,
            egui::TextStyle::Monospace | egui::TextStyle::Small => 16.0,
            egui::TextStyle::Name(_) => font_id.size + 2.0,
        };
        font_id.size = size;
    }
    ctx.set_style(style);
}

pub(super) fn configure_fonts(ctx: &egui::Context) {
    let mut fonts_to_load = Vec::new();
    let mut seen: HashSet<PathBuf> = HashSet::new();

    // Prioritize broad Unicode coverage first, then emoji/symbol fonts.
    // We prefer fc-match (one best match per query) over fc-list (full scan).
    for query in unicode_coverage_queries() {
        push_font_match(&mut fonts_to_load, &mut seen, &query);
    }
    for query in emoji_symbol_queries() {
        push_font_match(&mut fonts_to_load, &mut seen, &query);
    }

    if fonts_to_load.is_empty()
        && let Some(found) = load_fallback_font_from_font_dirs()
    {
        let _ = seen.insert(found.0.clone());
        fonts_to_load.push(found);
    }

    if fonts_to_load.is_empty() {
        tracing::warn!(
            "No fallback fonts found for clipcat-gui manager; non-default scripts may not render \
             correctly"
        );
        return;
    }

    let mut fonts = egui::FontDefinitions::default();
    for (idx, (path, data)) in fonts_to_load.into_iter().enumerate() {
        let name = format!("fallback-{idx}");
        tracing::info!("Loaded fallback font for clipcat-gui manager: {}", path.display());
        drop(fonts.font_data.insert(name.clone(), Arc::new(egui::FontData::from_owned(data))));

        if let Some(family) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
            family.push(name.clone());
        }
        if let Some(family) = fonts.families.get_mut(&egui::FontFamily::Monospace) {
            family.push(name);
        }
    }

    ctx.set_fonts(fonts);
}

fn unicode_coverage_queries() -> Vec<String> {
    // Languages/scripts commonly missing from egui defaults. Keep this broad to
    // avoid tofu for CJK and non-Latin clipboard content.
    const LANGS: &[&str] = &[
        "zh", "ja", "ko", // CJK
        "ru", "uk", "bg", "sr", "mk", "be", // Cyrillic
        "el", // Greek
        "ar", "fa", "ur", // Arabic/Persian/Urdu
        "he", "yi", // Hebrew/Yiddish
        "hi", "mr", "ne", "bn", "pa", "gu", "ta", "te", "kn", "ml", "si", // Indic
        "th", "lo", "km", "my", // SE Asian
        "ka", "hy", "am", "ti", // other scripts
        "vi", "tr", "pl", "cs", "ro",
        "hu", // Latin-ext heavy locales (usually covered, low cost)
    ];
    LANGS.iter().map(|lang| format!(":lang={lang}")).collect()
}

fn emoji_symbol_queries() -> Vec<String> {
    // Prefer common emoji/symbol families; fc-match resolves the best installed
    // one.
    [
        "Noto Color Emoji",
        "Noto Emoji",
        "Apple Color Emoji",
        "Segoe UI Emoji",
        "Twitter Color Emoji",
        "JoyPixels Emoji",
        "Noto Sans Symbols2",
        "Noto Sans Symbols",
        "Symbola",
        "Unifont Upper",
        "Unifont",
    ]
    .into_iter()
    .map(|family| format!(":family={family}"))
    .collect()
}

fn push_font_match(fonts: &mut Vec<(PathBuf, Vec<u8>)>, seen: &mut HashSet<PathBuf>, query: &str) {
    let Some(path) = fc_match_file(query) else {
        return;
    };
    if !seen.insert(path.clone()) {
        return;
    }
    match std::fs::read(&path) {
        Ok(data) => fonts.push((path, data)),
        Err(err) => {
            tracing::debug!("Failed to read fallback font {}: {err}", path.display());
        }
    }
}

fn fc_match_file(query: &str) -> Option<PathBuf> {
    // `fc-match` is more efficient than scanning all fonts with `fc-list` for
    // each query.
    let output =
        std::process::Command::new("fc-match").args(["--format=%{file}", query]).output().ok()?;
    if !output.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let path = PathBuf::from(stdout.trim());
    if stdout.trim().is_empty() || !is_supported_font_file(&path) || !path.exists() {
        return None;
    }
    Some(path)
}

fn load_fallback_font_from_font_dirs() -> Option<(PathBuf, Vec<u8>)> {
    for dir in font_search_dirs() {
        if let Some(found) = find_font_in_dir(&dir) {
            return Some(found);
        }
    }
    None
}

fn font_search_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();

    if let Some(data_home) = std::env::var_os("XDG_DATA_HOME") {
        dirs.push(PathBuf::from(data_home).join("fonts"));
    }
    if let Some(home) = std::env::var_os("HOME") {
        let home = PathBuf::from(home);
        dirs.push(home.join(".local/share/fonts"));
        dirs.push(home.join(".fonts"));
    }
    if let Some(data_dirs) = std::env::var_os("XDG_DATA_DIRS") {
        for dir in std::env::split_paths(&data_dirs) {
            dirs.push(dir.join("fonts"));
        }
    }

    dirs.push(PathBuf::from("/usr/local/share/fonts"));
    dirs.push(PathBuf::from("/usr/share/fonts"));

    dirs
}

fn find_font_in_dir(dir: &Path) -> Option<(PathBuf, Vec<u8>)> {
    let entries = std::fs::read_dir(dir).ok()?;
    let mut stack: Vec<PathBuf> =
        entries.filter_map(Result::ok).map(|entry| entry.path()).collect();
    while let Some(path) = stack.pop() {
        if path.is_dir() {
            if let Ok(entries) = std::fs::read_dir(&path) {
                for entry in entries.flatten() {
                    stack.push(entry.path());
                }
            }
            continue;
        }

        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !is_supported_font_file(&path) {
            continue;
        }

        let lower = name.to_ascii_lowercase();
        let is_candidate = lower.contains("cjk")
            || lower.contains("sourcehan")
            || lower.contains("source han")
            || lower.contains("notosans")
            || lower.contains("noto sans")
            || lower.contains("notoserif")
            || lower.contains("noto serif")
            || lower.contains("dejavu")
            || lower.contains("liberation")
            || lower.contains("arial")
            || lower.contains("wenquanyi")
            || lower.contains("wqy")
            || lower.contains("sarasa")
            || lower.contains("unifont");
        if !is_candidate {
            continue;
        }

        if let Ok(data) = std::fs::read(&path) {
            return Some((path, data));
        }
    }
    None
}

fn is_supported_font_file(path: &Path) -> bool {
    path.extension().is_some_and(|ext| {
        ext.eq_ignore_ascii_case("ttf")
            || ext.eq_ignore_ascii_case("otf")
            || ext.eq_ignore_ascii_case("ttc")
            || ext.eq_ignore_ascii_case("otc")
    })
}
