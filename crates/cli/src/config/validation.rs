use std::path::{Path, PathBuf};

/// Validation report for a configuration file.
#[derive(Clone, Debug, Default)]
pub struct ValidationReport {
    path: PathBuf,
    errors: Vec<String>,
    warnings: Vec<String>,
}

impl ValidationReport {
    /// Creates a new report for `path`.
    #[must_use]
    pub fn new(path: PathBuf) -> Self { Self { path, ..Self::default() } }

    /// Returns true when at least one error exists.
    #[must_use]
    pub const fn has_errors(&self) -> bool { !self.errors.is_empty() }

    /// Returns the number of errors.
    #[must_use]
    pub const fn error_count(&self) -> usize { self.errors.len() }

    /// Formats report lines for terminal output.
    #[must_use]
    pub fn lines(&self) -> Vec<String> {
        let mut lines = Vec::new();
        lines.push(format!("Config: {}", self.path.display()));
        if self.errors.is_empty() && self.warnings.is_empty() {
            lines.push("OK: configuration is valid.".to_string());
            return lines;
        }
        for err in &self.errors {
            lines.push(format!("ERROR: {err}"));
        }
        for warn in &self.warnings {
            lines.push(format!("WARN: {warn}"));
        }
        lines.push(format!(
            "Summary: {} error(s), {} warning(s)",
            self.errors.len(),
            self.warnings.len()
        ));
        lines
    }

    /// Adds an error message.
    pub fn push_error(&mut self, msg: impl Into<String>) { self.errors.push(msg.into()); }

    /// Adds a warning message.
    pub fn push_warning(&mut self, msg: impl Into<String>) { self.warnings.push(msg.into()); }
}

/// Checks that `path` exists, is a file, and is readable.
pub fn check_readable_file(path: &Path, label: &str, report: &mut ValidationReport) {
    match std::fs::metadata(path) {
        Ok(meta) => {
            if !meta.is_file() {
                report.push_error(format!("{label} is not a file: {}", path.display()));
                return;
            }
            if std::fs::File::open(path).is_err() {
                report.push_error(format!("{label} is not readable: {}", path.display()));
            }
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            report.push_error(format!("{label} does not exist: {}", path.display()));
        }
        Err(err) => {
            report.push_error(format!("{label} cannot be accessed: {} ({err})", path.display()));
        }
    }
}

/// Checks that the parent directory of `path` exists and is not read-only.
pub fn check_parent_writable(path: &Path, label: &str, report: &mut ValidationReport) {
    let Some(parent) = path.parent() else {
        report.push_warning(format!("{label} has no parent directory: {}", path.display()));
        return;
    };
    if !parent.exists() {
        report
            .push_warning(format!("{label} parent directory does not exist: {}", parent.display()));
        return;
    }
    let metadata = match std::fs::metadata(parent) {
        Ok(m) => m,
        Err(err) => {
            report.push_warning(format!(
                "{label} parent directory cannot be inspected: {} ({err})",
                parent.display()
            ));
            return;
        }
    };
    if metadata.permissions().readonly() {
        report.push_warning(format!("{label} parent directory is read-only: {}", parent.display()));
    }
}
