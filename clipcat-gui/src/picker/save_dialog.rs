use std::path::PathBuf;

pub(super) fn pick_save_path(default_name: &str) -> Option<PathBuf> {
    if let Some(path) = pick_save_path_with_zenity(default_name) {
        return Some(path);
    }
    if let Some(path) = pick_save_path_with_kdialog(default_name) {
        return Some(path);
    }

    tracing::warn!("No save-file dialog tool found (tried zenity, kdialog)");
    None
}

fn pick_save_path_with_zenity(default_name: &str) -> Option<PathBuf> {
    let output = std::process::Command::new("zenity")
        .args([
            "--file-selection",
            "--save",
            "--confirm-overwrite",
            &format!("--filename={default_name}"),
            "--title=Save clip as",
        ])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let path = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    if path.is_empty() { None } else { Some(PathBuf::from(path)) }
}

fn pick_save_path_with_kdialog(default_name: &str) -> Option<PathBuf> {
    let output = std::process::Command::new("kdialog")
        .args(["--getsavefilename", default_name, "*"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let path = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    if path.is_empty() { None } else { Some(PathBuf::from(path)) }
}
