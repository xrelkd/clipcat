mod error;

#[cfg(test)]
mod tests;

use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    os::fd::AsRawFd,
    path::{Path, PathBuf},
};

use snafu::ResultExt;

pub use self::error::Error;
use self::error::{CreateLockDirectorySnafu, OpenLockFileSnafu};

pub struct SingleInstance {
    _file: File,
}

impl SingleInstance {
    /// Acquires a per-user singleton lock for `name`.
    ///
    /// # Errors
    ///
    /// Returns an error when the lock directory/file cannot be created or when
    /// another instance is already running.
    pub fn try_acquire(name: &str) -> Result<Self, Error> {
        Self::try_acquire_in(name, default_runtime_dir())
    }

    fn try_acquire_in(name: &str, runtime_dir: impl AsRef<Path>) -> Result<Self, Error> {
        let path = lock_file_path(name, runtime_dir.as_ref());
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .with_context(|_| CreateLockDirectorySnafu { path: parent.to_path_buf() })?;
        }

        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)
            .with_context(|_| OpenLockFileSnafu { path: path.clone() })?;

        #[expect(unsafe_code, reason = "libc::flock is required for process-wide singleton lock")]
        let ret = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
        if ret != 0 {
            let err = std::io::Error::last_os_error();
            if err.kind() == std::io::ErrorKind::WouldBlock
                || err.raw_os_error() == Some(libc::EWOULDBLOCK)
            {
                return Err(Error::AlreadyRunning { name: name.to_owned() });
            }
            return Err(Error::OpenLockFile { path, source: err });
        }

        drop(file.set_len(0));
        drop(write!(file, "{}", std::process::id()));
        drop(file.flush());

        Ok(Self { _file: file })
    }
}

fn default_runtime_dir() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("TMPDIR").map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("/tmp"))
}

fn lock_file_path(name: &str, runtime_dir: &Path) -> PathBuf {
    runtime_dir.join("clipcat-gui").join(format!("{name}.lock"))
}
