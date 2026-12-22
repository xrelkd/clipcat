use std::path::PathBuf;

use crate::config::SaveDialogBackend;

#[derive(Clone, Debug)]
pub(super) enum SavePathSelection {
    Selected(PathBuf),
    Cancelled,
    Unavailable { tried: Vec<String> },
}

pub(super) fn pick_save_path(
    default_name: &str,
    backends: &[SaveDialogBackend],
    runtime_handle: &tokio::runtime::Handle,
) -> SavePathSelection {
    let mut tried = Vec::new();
    let mut any_available = false;

    for backend in backends {
        let name = backend.as_str();
        let outcome = match backend {
            SaveDialogBackend::Rfd => pick_save_path_with_rfd(default_name, runtime_handle),
            SaveDialogBackend::Zenity => {
                pick_save_path_with_command("zenity", &zenity_args(default_name))
            }
            SaveDialogBackend::Kdialog => {
                pick_save_path_with_command("kdialog", &kdialog_args(default_name))
            }
            SaveDialogBackend::Yad => pick_save_path_with_command("yad", &yad_args(default_name)),
        };

        match outcome {
            BackendOutcome::Selected(path) => return SavePathSelection::Selected(path),
            BackendOutcome::Cancelled => return SavePathSelection::Cancelled,
            BackendOutcome::Unavailable => tried.push(name.to_owned()),
            BackendOutcome::AvailableButFailed => {
                any_available = true;
                tried.push(format!("{name}(failed)"));
            }
        }
    }

    if any_available {
        tracing::warn!("Save dialog backends were available but failed: {}", tried.join(", "));
    } else {
        tracing::warn!("No save-file dialog backend available (tried: {})", tried.join(", "));
    }
    SavePathSelection::Unavailable { tried }
}

enum BackendOutcome {
    Selected(PathBuf),
    Cancelled,
    Unavailable,
    AvailableButFailed,
}

fn pick_save_path_with_rfd(
    default_name: &str,
    runtime_handle: &tokio::runtime::Handle,
) -> BackendOutcome {
    // rfd uses the system file dialog (XDG desktop portal when configured),
    // which preserves the user's recent/favorite locations.
    // Use AsyncFileDialog on the existing Tokio runtime because the portal
    // backend depends on a Tokio reactor (zbus/ashpd).
    let default_name = default_name.to_owned();
    let Some(handle) = runtime_handle.block_on(async move {
        rfd::AsyncFileDialog::new().set_file_name(default_name).save_file().await
    }) else {
        return BackendOutcome::Cancelled;
    };

    let path = handle.path().to_path_buf();
    if path.as_os_str().is_empty() {
        return BackendOutcome::Cancelled;
    }
    BackendOutcome::Selected(path)
}

fn zenity_args(default_name: &str) -> Vec<String> {
    vec![
        String::from("--file-selection"),
        String::from("--save"),
        String::from("--confirm-overwrite"),
        format!("--filename={default_name}"),
        String::from("--title=Save clip as"),
    ]
}

fn kdialog_args(default_name: &str) -> Vec<String> {
    vec![String::from("--getsavefilename"), default_name.to_owned(), String::from("*")]
}

fn yad_args(default_name: &str) -> Vec<String> {
    vec![
        String::from("--file-selection"),
        String::from("--save"),
        String::from("--confirm-overwrite"),
        format!("--filename={default_name}"),
        String::from("--title=Save clip as"),
    ]
}

fn pick_save_path_with_command(program: &str, args: &[String]) -> BackendOutcome {
    let output = match std::process::Command::new(program).args(args).output() {
        Ok(output) => output,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return BackendOutcome::Unavailable;
        }
        Err(err) => {
            tracing::warn!("Failed to launch {program} save dialog: {err}");
            return BackendOutcome::AvailableButFailed;
        }
    };

    if !output.status.success() {
        // Most dialog tools exit non-zero when the user cancels.
        return BackendOutcome::Cancelled;
    }

    let path = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    if path.is_empty() {
        return BackendOutcome::Cancelled;
    }
    BackendOutcome::Selected(PathBuf::from(path))
}
