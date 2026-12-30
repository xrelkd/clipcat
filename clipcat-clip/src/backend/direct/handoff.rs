#[cfg(unix)]
use std::io::Read;

#[cfg(unix)]
use crate::error::Error;

#[cfg(unix)]
pub struct ReadyNotifier {
    write_fd: i32,
    sent: bool,
}

#[cfg(unix)]
impl ReadyNotifier {
    const fn new(write_fd: i32) -> Self { Self { write_fd, sent: false } }

    #[expect(unsafe_code, reason = "libc write/close are required to signal readiness over pipe")]
    pub fn notify_ready(mut self) {
        if self.sent {
            return;
        }
        let buf = *b"1";
        // SAFETY: write readiness byte to pipe.
        unsafe {
            let _ = libc::write(self.write_fd, buf.as_ptr().cast(), 1);
            let _ = libc::close(self.write_fd);
        }
        self.sent = true;
        std::mem::forget(self);
    }
}

#[cfg(unix)]
impl Drop for ReadyNotifier {
    #[expect(unsafe_code, reason = "libc close is required to release pipe fd on drop")]
    fn drop(&mut self) {
        if !self.sent {
            // SAFETY: close pipe fd if readiness was never signaled.
            unsafe {
                let _ = libc::close(self.write_fd);
            }
        }
    }
}

/// Spawns a detached worker process and waits for a one-byte readiness signal.
///
/// # Errors
///
/// Returns an error if process/pipe setup fails or readiness is not signaled.
#[cfg(unix)]
#[expect(
    unsafe_code,
    reason = "libc fork/pipe/setsid/dup2/waitpid are required for clipboard-owner daemon handoff"
)]
pub fn spawn_detached_with_ready<F>(worker: F) -> Result<(), Error>
where
    F: FnOnce(ReadyNotifier) -> Result<(), Error>,
{
    let mut ready_pipe = [0_i32; 2];
    // SAFETY: pipe(2) writes two fds into the provided array.
    let pipe_res = unsafe { libc::pipe(ready_pipe.as_mut_ptr()) };
    if pipe_res != 0 {
        return Err(Error::DirectOperation {
            message: format!(
                "failed to create readiness pipe: {}",
                std::io::Error::last_os_error()
            ),
        });
    }
    let [read_fd, write_fd] = ready_pipe;

    // SAFETY: fork(2) is used to detach the clipboard owner process.
    let pid = unsafe { libc::fork() };
    if pid < 0 {
        // SAFETY: closing valid fds returned by pipe(2).
        unsafe {
            let _ = libc::close(read_fd);
            let _ = libc::close(write_fd);
        }
        return Err(Error::DirectOperation {
            message: format!(
                "failed to fork background copy process: {}",
                std::io::Error::last_os_error()
            ),
        });
    }

    if pid > 0 {
        // SAFETY: closing valid fd.
        unsafe {
            let _ = libc::close(write_fd);
        }
        // SAFETY: read_fd is a valid fd from pipe(2) and ownership is
        // transferred.
        let mut file = unsafe { <std::fs::File as std::os::fd::FromRawFd>::from_raw_fd(read_fd) };
        let mut buf = [0_u8; 1];
        let read_res = file.read(&mut buf);
        drop(file);
        // SAFETY: reap intermediate child to avoid leaving a zombie.
        unsafe {
            let mut status = 0_i32;
            let _ = libc::waitpid(pid, &raw mut status, 0);
        }
        return match read_res {
            Ok(1) if buf[0] == b'1' => Ok(()),
            Ok(_) => Err(Error::DirectOperation {
                message: "background direct copy failed before readiness signal".to_owned(),
            }),
            Err(err) => Err(Error::DirectOperation {
                message: format!("failed waiting for background copy readiness: {err}"),
            }),
        };
    }

    // Child.
    // SAFETY: closing valid fd in child.
    unsafe {
        let _ = libc::close(read_fd);
    }

    // SAFETY: setsid(2) detaches from controlling terminal.
    let sid = unsafe { libc::setsid() };
    if sid < 0 {
        unsafe {
            let _ = libc::close(write_fd);
        }
        std::process::exit(1);
    }

    // SAFETY: second fork ensures process cannot reacquire a controlling TTY.
    let pid2 = unsafe { libc::fork() };
    if pid2 < 0 {
        unsafe {
            let _ = libc::close(write_fd);
        }
        std::process::exit(1);
    }
    if pid2 > 0 {
        // SAFETY: intermediate child exits immediately.
        unsafe {
            let _ = libc::close(write_fd);
            libc::_exit(0);
        }
    }

    redirect_stdio_to_devnull();
    let notifier = ReadyNotifier::new(write_fd);
    let result = worker(notifier);
    match result {
        Ok(()) => {
            // SAFETY: worker exits after selection ownership is lost.
            unsafe {
                libc::_exit(0);
            }
        }
        Err(_) => {
            // SAFETY: worker exits on failure.
            unsafe {
                libc::_exit(1);
            }
        }
    }
}

#[cfg(unix)]
#[expect(unsafe_code, reason = "libc open/dup2/close are required for daemon stdio redirection")]
fn redirect_stdio_to_devnull() {
    // SAFETY: best-effort stdio redirection to /dev/null.
    unsafe {
        let devnull = libc::open(c"/dev/null".as_ptr(), libc::O_RDWR);
        if devnull >= 0 {
            let _ = libc::dup2(devnull, libc::STDIN_FILENO);
            let _ = libc::dup2(devnull, libc::STDOUT_FILENO);
            let _ = libc::dup2(devnull, libc::STDERR_FILENO);
            if devnull > libc::STDERR_FILENO {
                let _ = libc::close(devnull);
            }
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::spawn_detached_with_ready;

    #[test]
    fn spawn_detached_with_ready_waits_for_signal() {
        spawn_detached_with_ready(|notifier| {
            notifier.notify_ready();
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn spawn_detached_with_ready_reports_failure_without_signal() {
        let err = spawn_detached_with_ready(|_notifier| {
            Err(crate::error::Error::DirectOperation { message: "boom".to_owned() })
        })
        .unwrap_err();
        assert!(matches!(err, crate::error::Error::DirectOperation { .. }));
    }
}
