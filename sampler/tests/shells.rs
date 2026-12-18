//! The live sampler recognises a command shell by its command line, on every OS.

use std::{
    process::{Child, Command, Stdio},
    thread,
    time::Duration,
};

use allot_core::{sampler::Sampler, shell::CommandShell};
use allot_sampler::{SystemSampler, process_table};
use allot_shared::types::{Holder, SessionKey};

/// A shell of this process that waits for its stdin to close, with `text` in its command line.
fn shell(text: &str) -> Child {
    let mut command = if cfg!(windows) {
        let mut command = Command::new("cmd.exe");
        command.args(["/d", "/c", &format!("set /p line= & rem {text}")]);
        command
    } else {
        let mut command = Command::new("sh");
        command.args(["-c", &format!("read line; : {text}")]);
        command
    };
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .unwrap()
}

#[test]
fn test_system_sampler_marks_the_command_shells_of_a_tracked_holder() {
    let own_pid = std::process::id();
    let holder = Holder {
        session: SessionKey("s".into()),
        pid: own_pid,
        pid_start_time: process_table().get(own_pid).unwrap().start_time,
    };
    let mut command = shell("shell-snapshots/snapshot-bash-1.sh");
    let mut hook = shell("hook.py");
    let mut sampler = SystemSampler::new().unwrap();

    // As in the daemon, the mark may take a few samples: the first can come before the exec.
    let mut seen = (None, None);
    for _ in 0..3 {
        thread::sleep(Duration::from_millis(300));
        sampler.track_holders(std::slice::from_ref(&holder));
        let sample = sampler.sample().unwrap();
        let shell_of = |pid: u32| {
            let process = sample.processes.iter().find(|process| process.pid == pid);
            process.expect("the shell is sampled").shell
        };
        seen = (shell_of(command.id()), shell_of(hook.id()));
    }
    for child in [&mut command, &mut hook] {
        drop(child.stdin.take());
        child.wait().unwrap();
    }
    assert_eq!(seen, (Some(CommandShell::Fresh), None));
}
