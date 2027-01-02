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

/// Sets `limit` in the child, between fork and exec.
fn give_back(command: &mut std::process::Command, limit: libc::rlimit) {
    use std::os::unix::process::CommandExt;
    // SAFETY: setrlimit is a system call that only reads `limit`, safe
    // between fork and exec.
    unsafe {
        command.pre_exec(move || {
            // A refusal is ignored: a child that keeps the raised limit is
            // harmless, one that fails to start is not.
            libc::setrlimit(libc::RLIMIT_NOFILE, &limit);
            Ok(())
        });
    }
}

impl ChildLimit for std::process::Command {
    fn original_open_files(&mut self) -> &mut Self {
        if let Some(&original) = ORIGINAL.get() {
            give_back(self, original);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_child_starts_even_when_its_limit_cannot_be_set() {
        // A soft limit above the hard one is always refused.
        let refused = libc::rlimit { rlim_cur: 2, rlim_max: 1 };
        let mut command = std::process::Command::new("/usr/bin/true");
        give_back(&mut command, refused);
        assert!(command.status().expect("the child starts").success());
    }
}
