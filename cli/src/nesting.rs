//! Whether this Claude session nears the limit on nested Windows jobs. Past it, a program that
//! puts its children in jobs of its own, such as CMake or Node, cannot start any. `allot` runs
//! as a descendant of the session's `claude.exe`, so its own children show what is left.

/// Fewer levels left than this is worth a warning: tools nest a few jobs each, and allotd adds
/// one every time it starts.
pub const LOW: u32 = 16;

/// More levels than Windows nests, so the count is never cut short.
const MOST: u32 = 1_000;

/// How many more jobs a command started here can nest; `None` where jobs do not exist or the
/// count failed.
pub fn headroom() -> Option<u32> {
    measured(MOST)
}

/// The levels left when they are fewer than [`LOW`]. Counts no further, so it is quick.
pub fn low_headroom() -> Option<u32> {
    measured(LOW).filter(|&left| left < LOW)
}

#[cfg(windows)]
fn measured(most: u32) -> Option<u32> {
    allot_sampler::job_headroom(most).ok()
}

#[cfg(not(windows))]
fn measured(_most: u32) -> Option<u32> {
    None
}

/// What `left` levels mean for the session's commands.
pub fn describe(left: u32) -> String {
    if left == 0 {
        "this Claude Code session is at Windows' limit on nested jobs: CMake, Node and other \
         programs that put their children in jobs cannot start any (error 50, \
         AssignProcessToJobObject)"
            .to_owned()
    } else {
        format!(
            "this Claude Code session is near Windows' limit on nested jobs, with {left} left: \
             past it CMake, Node and other programs that put their children in jobs cannot start \
             any"
        )
    }
}
