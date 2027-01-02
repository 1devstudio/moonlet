//! The open-file limit. launchd starts the daemon with a soft limit of 256,
//! which its terminals, chats and git runs use up; it raises its own, and
//! what it starts gets back the one it was started with.

use std::io;
use std::sync::OnceLock;

/// The soft limit the daemon asks for, at most.
const WANTED: libc::rlim_t = 10240;

/// The limit as it was, once [`raise`] changed it.
static ORIGINAL: OnceLock<libc::rlimit> = OnceLock::new();

/// Raises the soft limit to the hard one or 10240, whichever is lower, never
/// lowering it. Gives the old and new values when it changed.
pub fn raise() -> io::Result<Option<(u64, u64)>> {
    let mut limit = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
    // SAFETY: `limit` is a valid rlimit to write to.
    if unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let wanted = limit.rlim_max.min(WANTED);
    if wanted <= limit.rlim_cur {
        return Ok(None);
    }
    let raised = libc::rlimit { rlim_cur: wanted, rlim_max: limit.rlim_max };
    // SAFETY: `raised` is a valid rlimit to read.
    if unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &raised) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let _ = ORIGINAL.set(limit);
    Ok(Some((limit.rlim_cur as u64, wanted as u64)))
}

/// Every command the daemon spawns calls this.
pub trait ChildLimit {
    /// The child gets the open-file limit this process was started with.
    fn original_open_files(&mut self) -> &mut Self;
}

impl ChildLimit for std::process::Command {
    fn original_open_files(&mut self) -> &mut Self {
        use std::os::unix::process::CommandExt;
        if let Some(&original) = ORIGINAL.get() {
            // SAFETY: setrlimit is a system call that only reads `original`,
            // safe between fork and exec.
            unsafe {
                self.pre_exec(move || match libc::setrlimit(libc::RLIMIT_NOFILE, &original) {
                    0 => Ok(()),
                    _ => Err(io::Error::last_os_error()),
                });
            }
        }
        self
    }
}

impl ChildLimit for tokio::process::Command {
    fn original_open_files(&mut self) -> &mut Self {
        self.as_std_mut().original_open_files();
        self
    }
}
