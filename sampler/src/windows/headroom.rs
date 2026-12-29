//! How many more jobs Windows lets a process started from here nest.
//!
//! Windows refuses a job past about 100 levels, a process never leaves a job, and a child starts
//! in all of its parent's. So a session whose `claude.exe` sits near the limit passes that on to
//! every command, and a program that puts its children in jobs of its own, as libuv does for
//! CMake and Node, then cannot start any. No call reports the depth, so it is measured: a child
//! that never runs is put in one job after another until Windows refuses.

use std::{
    env,
    os::windows::{io::AsRawHandle, process::CommandExt},
    process::{Child, Command, Stdio},
};

use allot_shared::{Error, Result};
use windows::Win32::{
    Foundation::{ERROR_NOT_SUPPORTED, HANDLE},
    System::Threading::{CREATE_NO_WINDOW, CREATE_SUSPENDED},
};

use crate::windows::jobs::job_around;

/// A child that was started suspended and ends without having run.
struct Suspended(Child);

impl Drop for Suspended {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// How many more jobs a child of this process can be nested in, counted up to `most`. This
/// process and its ancestors gain no level.
///
/// # Errors
///
/// [`Error::Sampler`] when the child cannot be started, or a job fails for another reason than
/// the depth limit.
pub fn job_headroom(most: u32) -> Result<u32> {
    let failed = |error: &dyn std::fmt::Display| {
        Error::Sampler(format!("measuring how deep jobs can nest: {error}"))
    };
    let exe = env::current_exe().map_err(|error| failed(&error))?;
    let child = Command::new(exe)
        .creation_flags((CREATE_SUSPENDED | CREATE_NO_WINDOW).0)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(Suspended)
        .map_err(|error| failed(&error))?;
    let process = HANDLE(child.0.as_raw_handle());
    // Open until the count is done: the levels last as long as the child anyway.
    let mut jobs = Vec::new();
    for nested in 0..most {
        match job_around(process, true) {
            Ok(job) => jobs.push(job),
            Err(error) if error.code() == ERROR_NOT_SUPPORTED.to_hresult() => return Ok(nested),
            Err(error) => return Err(failed(&error)),
        }
    }
    Ok(most)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Far more levels than Windows nests.
    const MOST_LEVELS: u32 = 1_000;

    #[test]
    fn test_job_headroom_finds_the_limit_and_spends_none_of_it() {
        let first = job_headroom(MOST_LEVELS).unwrap();
        assert!(first > 0 && first < MOST_LEVELS, "{first} level(s)");
        assert_eq!(job_headroom(MOST_LEVELS).unwrap(), first);
    }

    #[test]
    fn test_job_headroom_stops_counting_at_the_most_asked_for() {
        assert_eq!(job_headroom(3).unwrap(), 3);
    }
}
