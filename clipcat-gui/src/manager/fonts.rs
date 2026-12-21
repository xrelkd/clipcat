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
    let mut fonts_to_load = load_fallback_fonts();
    fonts_to_load.extend(load_symbol_fonts());

    if fonts_to_load.is_empty() {
        tracing::warn!(
            "No fallback fonts found for clipcat-gui manager; non-default scripts may not render \
             correctly"
        );
        return;
    }

    let mut fonts = egui::FontDefinitions::default();
    let mut seen: HashSet<PathBuf> = HashSet::new();
    let mut idx = 0usize;
    for (path, data) in fonts_to_load {
        if !seen.insert(path.clone()) {
            continue;
        }
        let name = format!("fallback-{idx}");
        idx += 1;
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

fn load_fallback_fonts() -> Vec<(PathBuf, Vec<u8>)> {
    let mut loaded: Vec<(PathBuf, Vec<u8>)> = Vec::new();
    let mut seen: HashSet<PathBuf> = HashSet::new();

    // Common scripts that may be missing from egui's default font.
    for lang in ["zh", "ja", "ko", "ru", "uk", "bg", "ar", "fa", "he", "hi", "th", "bn"] {
        if loaded.len() >= 6 {
            break;
        }
        if let Some((path, data)) = load_font_from_fontconfig_lang(lang)
            && seen.insert(path.clone())
        {
            loaded.push((path, data));
        }
    }

    if loaded.is_empty()
        && let Some(found) = load_fallback_font_from_font_dirs()
    {
        loaded.push(found);
    }

    loaded
}

fn load_symbol_fonts() -> Vec<(PathBuf, Vec<u8>)> {
    let mut loaded: Vec<(PathBuf, Vec<u8>)> = Vec::new();
    let mut seen: HashSet<PathBuf> = HashSet::new();

    for family in [
        "Noto Color Emoji",
        "Noto Emoji",
        "Apple Color Emoji",
        "Segoe UI Emoji",
        "Twitter Color Emoji",
        "JoyPixels",
        "Noto Sans Symbols2",
        "Noto Sans Symbols",
        "Symbola",
        "DejaVu Sans",
    ] {
        if let Some((path, data)) = load_font_from_fontconfig_family(family)
            && seen.insert(path.clone())
        {
            loaded.push((path, data));
        }
    }

    loaded
}

fn load_font_from_fontconfig_family(family: &str) -> Option<(PathBuf, Vec<u8>)> {
    let pattern = format!(":family={family}");
    let output = std::process::Command::new("fc-list")
        .args([pattern.as_str(), "file", "style"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut candidates: Vec<(u8, PathBuf)> = Vec::new();
    for line in stdout.lines() {
        let Some((path_part, style_part)) = line.split_once(':') else {
            continue;
        };
        let path = PathBuf::from(path_part.trim());
        if !is_supported_font_file(&path) {
            continue;
        }
        let style = style_part.to_ascii_lowercase();
        let rank = if style.contains("regular") {
            0
        } else if style.contains("book") || style.contains("normal") || style.contains("medium") {
            1
        } else {
            2
        };
        candidates.push((rank, path));
    }

    candidates.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    for (_, path) in candidates {
        if let Ok(data) = std::fs::read(&path) {
            return Some((path, data));
        }
    }
    None
}

fn load_font_from_fontconfig_lang(lang: &str) -> Option<(PathBuf, Vec<u8>)> {
    let pattern = format!(":lang={lang}");
    let output = std::process::Command::new("fc-list")
        .args([pattern.as_str(), "file", "style"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut candidates: Vec<(u8, PathBuf)> = Vec::new();
    for line in stdout.lines() {
        let Some((path_part, style_part)) = line.split_once(':') else {
            continue;
        };
        let path = PathBuf::from(path_part.trim());
        if !is_supported_font_file(&path) {
            continue;
        }
        let style = style_part.to_ascii_lowercase();
        let rank = if style.contains("regular") {
            0
        } else if style.contains("book") || style.contains("normal") || style.contains("medium") {
            1
        } else {
            2
        };
        candidates.push((rank, path));
    }

    candidates.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    for (_, path) in candidates {
        if let Ok(data) = std::fs::read(&path) {
            return Some((path, data));
        }
    }

    None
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
            || lower.contains("sarasa");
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
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("ttf") || ext.eq_ignore_ascii_case("otf"))
}
