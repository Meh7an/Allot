//! `allot doctor`: checks the install without changing anything, and says what to do about
//! each problem.

use std::{
    env,
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
};

use allot_client::{BlockingClient, ClientOptions};
use allot_shared::{
    api::HealthResponse,
    config::{Config, HookConfig},
    paths::Paths,
    platform::{ALLOT_BINARIES, CLI_EXE},
    stop::StopRecord,
    update::{UpdateState, UpdateStatus},
};
use allot_updater::Version;
use anstyle::Style;
use anyhow::bail;
use serde::Serialize;

use crate::{
    channel::{self, NPM_LAUNCHER_ENV, first_on_path, is_this_install},
    daemon::describe_stop,
    guard::{self, Installed},
    hook::longest_wait_secs,
    nesting,
    output::{BAD, GOOD, WAIT, paint, print_json},
    registered::PreTool,
    registration::{self, PreToolHook, Signal, State},
    status::now_ms,
};

/// The fix for anything `allot install` sets up: running it again.
const REINSTALL: &str =
    "run the one-line install again (README, Install), or `allot install` from a release folder";
const VERSION: &str = env!("CARGO_PKG_VERSION");

/// How one check came out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Outcome {
    Ok,
    /// Works, but not as it should, or could not be told.
    Warn,
    /// Allot cannot work this way.
    Fail,
}

impl Outcome {
    fn label(self) -> (&'static str, Style) {
        match self {
            Self::Ok => ("ok", GOOD),
            Self::Warn => ("warn", WAIT),
            Self::Fail => ("fail", BAD),
        }
    }
}

/// One line of the report; `--json` prints a list of these.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct Check {
    name: &'static str,
    outcome: Outcome,
    detail: String,
    /// What to do; `None` when there is nothing to do.
    fix: Option<String>,
}

impl Check {
    fn ok(name: &'static str, detail: String) -> Self {
        Self {
            name,
            outcome: Outcome::Ok,
            detail,
            fix: None,
        }
    }

    fn problem(name: &'static str, outcome: Outcome, detail: String, fix: &str) -> Self {
        Self {
            name,
            outcome,
            detail,
            fix: Some(fix.to_owned()),
        }
    }
}

/// Checks the binaries, `PATH`, the config, allotd, and what `allot install` registers, prints
/// the report as text or JSON, and fails when a check failed.
///
/// # Errors
///
/// Fails when the home directory is unknown, or after the report when a check failed.
pub fn doctor(json: bool) -> anyhow::Result<()> {
    let paths = Paths::from_env()?;
    let mut checks = vec![
        check_binaries(&paths),
        check_path(&paths, env::var_os(NPM_LAUNCHER_ENV)),
    ];
    checks.extend(check_config_and_daemon(&paths));
    // Warnings, not failures: `--no-claude` and `--no-autostart` leave these out on purpose.
    checks.extend(registration::inspect(&paths).into_iter().map(
        |inspection| match inspection.state {
            State::Done => Check::ok(inspection.name, inspection.detail),
            State::Missing | State::Unknown => {
                Check::problem(inspection.name, Outcome::Warn, inspection.detail, REINSTALL)
            }
        },
    ));
    checks.extend(check_automatic_leases(&paths));
    checks.extend(nesting::headroom().map(check_nesting));
    if json {
        print_json(&checks)?;
    } else {
        anstream::print!("{}", format_report(&checks));
    }
    let failed = checks
        .iter()
        .filter(|check| check.outcome == Outcome::Fail)
        .count();
    if failed > 0 {
        bail!("{failed} check(s) failed");
    }
    Ok(())
}

fn format_report(checks: &[Check]) -> String {
    let width = checks
        .iter()
        .map(|check| check.name.len())
        .max()
        .unwrap_or(0);
    let mut text = String::new();
    for check in checks {
        let (label, style) = check.outcome.label();
        text.push_str(&format!(
            "{}  {:<width$}  {}\n",
            paint(style, &format!("{label:<4}")),
            check.name,
            check.detail
        ));
        if let Some(fix) = &check.fix {
            text.push_str(&format!("      {:<width$}  fix: {fix}\n", ""));
        }
    }
    let problems = checks
        .iter()
        .filter(|check| check.outcome != Outcome::Ok)
        .count();
    if problems == 0 {
        text.push_str("\nall checks passed\n");
    }
    text
}

fn check_binaries(paths: &Paths) -> Check {
    let bin = paths.bin_dir();
    let missing: Vec<&str> = ALLOT_BINARIES
        .into_iter()
        .filter(|name| !bin.join(name).is_file())
        .collect();
    if missing.is_empty() {
        return Check::ok("binaries", format!("{} has all three", bin.display()));
    }
    Check::problem(
        "binaries",
        Outcome::Fail,
        format!("{} lacks {}", bin.display(), missing.join(", ")),
        REINSTALL,
    )
}

/// `npm_launcher` is [`NPM_LAUNCHER_ENV`]'s value.
fn check_path(paths: &Paths, npm_launcher: Option<OsString>) -> Check {
    let installed = match guard::installed(paths) {
        Installed::Version(version) => Some(version),
        Installed::Missing | Installed::Unreadable => None,
    };
    // npm's `allot` is a launcher for the binary in its own package, so on PATH it is never this
    // install's file, and on Windows it is a .cmd that the lookup below cannot see.
    if let Some(launcher) = npm_launcher.filter(|value| !value.is_empty()) {
        return check_launcher(
            Path::new(&launcher),
            &guard::running_version(),
            installed.as_ref(),
            paths,
        );
    }
    let path = env::var_os("PATH").unwrap_or_default();
    let dirs: Vec<PathBuf> = env::split_paths(&path).collect();
    check_found(
        first_on_path(&dirs, CLI_EXE),
        paths,
        installed.as_ref(),
        guard::version_of,
    )
}

/// `running` is the allot the launcher started and `installed` the one in `~/.allot/bin`.
fn check_launcher(
    launcher: &Path,
    running: &Version,
    installed: Option<&Version>,
    paths: &Paths,
) -> Check {
    match installed.and_then(|installed| channel::older_npm_copy(launcher, running, installed)) {
        Some(older) => Check::problem(
            "path",
            Outcome::Warn,
            older.detail(),
            &upgrade_fix(&older, paths),
        ),
        None => Check::ok(
            "path",
            format!("allot runs through npm's launcher {}", launcher.display()),
        ),
    }
}

/// `found` is the first `allot` on PATH, `installed` the version in `~/.allot/bin`, and
/// `read_version` says what version a file is.
fn check_found(
    found: Option<PathBuf>,
    paths: &Paths,
    installed: Option<&Version>,
    read_version: impl FnOnce(&Path) -> Option<Version>,
) -> Check {
    let installed_exe = paths.bin_dir().join(CLI_EXE);
    match found {
        Some(found) if is_this_install(&found, &installed_exe) => {
            Check::ok("path", format!("allot runs {}", found.display()))
        }
        // `cargo install` leaves its copy in ~/.cargo/bin, usually first on PATH.
        Some(found) if same_contents(&found, &installed_exe) => Check::ok(
            "path",
            format!("allot runs {}, a copy of this install", found.display()),
        ),
        Some(found) => {
            let older = installed.and_then(|v| channel::older_copy_of(&found, v, read_version));
            match older {
                Some(older) => Check::problem(
                    "path",
                    Outcome::Warn,
                    older.detail(),
                    &upgrade_fix(&older, paths),
                ),
                None => Check::problem(
                    "path",
                    Outcome::Warn,
                    format!("allot on PATH is {}, not this install", found.display()),
                    &format!(
                        "run `allot install` if that is a newer build; otherwise remove or                          rename it, or put {} first on PATH",
                        paths.bin_dir().display()
                    ),
                ),
            }
        }
        None => Check::problem(
            "path",
            Outcome::Warn,
            "allot is not on PATH".to_owned(),
            &format!("add {} to PATH", paths.bin_dir().display()),
        ),
    }
}

/// The fix for a package-manager copy that `~/.allot/bin` has outgrown.
fn upgrade_fix(older: &channel::OlderCopy, paths: &Paths) -> String {
    format!(
        "`{}`, or put {} first on PATH",
        older.channel.upgrade(),
        paths.bin_dir().display()
    )
}

/// Whether both files can be read and hold the same bytes.
fn same_contents(a: &Path, b: &Path) -> bool {
    matches!((fs::read(a), fs::read(b)), (Ok(a), Ok(b)) if a == b)
}

/// The config file, then allotd: whether it runs, its version, and whether it took the config.
fn check_config_and_daemon(paths: &Paths) -> Vec<Check> {
    let config = match Config::load(&paths.config_file()) {
        Ok(_) => Check::ok(
            "config",
            format!("{} is valid or absent", paths.config_file().display()),
        ),
        Err(error) => Check::problem(
            "config",
            Outcome::Fail,
            error.to_string(),
            "fix the file; allotd keeps the previous config until it is valid",
        ),
    };
    let client = match BlockingClient::new(ClientOptions::installed(paths, false)) {
        Ok(client) => client,
        Err(error) => {
            let daemon = Check::problem(
                "allotd",
                Outcome::Fail,
                format!("{error:#}"),
                "run `allot doctor` again; reinstall if it keeps failing",
            );
            return vec![config, daemon];
        }
    };
    let (daemon, update) = match client.health() {
        Ok(health) => {
            // An allotd that predates the update check, or has no sample yet, says nothing.
            let update = client.ui_state().ok().and_then(|state| state.update);
            (
                check_running(&health, client.base_url()),
                update.as_ref().map(check_update),
            )
        }
        Err(error) if error.is_unreachable() => (
            check_not_running(client.stop_record().as_ref(), client.base_url(), now_ms()),
            None,
        ),
        Err(error) => (
            Check::problem(
                "allotd",
                Outcome::Fail,
                format!("{error:#}"),
                "`allot daemon stop`, then `allot daemon start`",
            ),
            None,
        ),
    };
    let mut checks = vec![config, daemon];
    checks.extend(update);
    checks
}

/// Whether automatic leases are on, what the registered lease check hook leaves of the wait, and
/// the events that end an automatic lease. Nothing when the config cannot be read, which the
/// config check reports.
fn check_automatic_leases(paths: &Paths) -> Vec<Check> {
    let Ok(config) = Config::load(&paths.config_file()) else {
        return Vec::new();
    };
    let hook = config.hook;
    let mut checks = vec![check_automatic_setting(&hook)];
    if hook.automatic_leases {
        checks.extend(
            registration::pre_tool_hook(paths)
                .and_then(|registered| check_hook_wait(hook.wait_secs, registered)),
        );
    }
    checks.extend(
        registration::end_signals(paths)
            .map(|signals| check_end_signals(hook.automatic_leases, &signals)),
    );
    checks
}

/// Whether commands started here can still nest jobs, given the `left` levels: those of the
/// Claude session doctor runs in, or of the terminal.
fn check_nesting(left: u32) -> Check {
    const NAME: &str = "job nesting";
    if left < nesting::LOW {
        return Check::problem(
            NAME,
            Outcome::Warn,
            nesting::describe(left),
            "restart this Claude Code session; its processes keep their jobs until they end",
        );
    }
    Check::ok(
        NAME,
        format!(
            "commands started here can nest {left} more Windows jobs (only this session or \
             terminal is measured)"
        ),
    )
}

fn check_automatic_setting(hook: &HookConfig) -> Check {
    let detail = if hook.automatic_leases {
        format!(
            "on: the hook takes a lease for a heavy command itself and waits up to {} s for room              (hook.wait_secs)",
            hook.wait_secs
        )
    } else {
        "off: a heavy command is blocked until Claude asks for a lease (hook.automatic_leases, \
         or Settings > Service)"
            .to_owned()
    };
    Check::ok("automatic leases", detail)
}

/// What the lease check hook's registration leaves of `wait_secs`. An entry an older allot wrote
/// passes no `--timeout`, so the hook plans for 10 s and waits 5 s at most: that is reported, but
/// it is no warning, since the entry works and `allot install` leaves it as it is. A warning is for
/// a registration that contradicts itself or the setting: a `timeout` shorter than the hook plans
/// for, or a `--timeout` shorter than the wait and its 5 s. `None` when there is no entry, which
/// the hooks check reports.
fn check_hook_wait(wait_secs: u64, registered: PreToolHook) -> Option<Check> {
    const NAME: &str = "hook wait";
    let (PreToolHook::Plugin(hook) | PreToolHook::Entry(hook)) = registered else {
        return None;
    };
    let PreTool {
        timeout,
        timeout_arg,
    } = hook;
    let planned = timeout_arg.unwrap_or(10);
    let waits = longest_wait_secs(wait_secs, timeout_arg);
    if timeout < planned {
        return Some(Check::problem(
            NAME,
            Outcome::Warn,
            format!(
                "Claude Code cuts the lease check hook off after {timeout} s, but it plans for \
                 {planned} s: a command it is still checking then runs with no lease"
            ),
            &format!(
                "raise `timeout` of the allot PreToolUse hook in ~/.claude/settings.json to at \
                 least {planned}"
            ),
        ));
    }
    if waits < wait_secs && timeout_arg.is_some() {
        return Some(Check::problem(
            NAME,
            Outcome::Warn,
            format!("the hook waits at most {waits} s of the {wait_secs} s hook.wait_secs allows"),
            &format!(
                "set `--timeout` and `timeout` of the allot PreToolUse hook in \
                 ~/.claude/settings.json to {}, or lower hook.wait_secs to {waits}",
                wait_secs + 5
            ),
        ));
    }
    let detail = if waits < wait_secs {
        let shipped = PreTool::shipped();
        format!(
            "the hook waits at most {waits} s of the {wait_secs} s hook.wait_secs allows: its \
             entry in ~/.claude/settings.json is from an older Allot and passes no --timeout, so \
             it plans for {planned} s; for the whole wait, set the entry's `timeout` to {} and add \
             \"--timeout\", \"{}\" to its `args`",
            shipped.timeout, shipped.timeout
        )
    } else {
        format!("the hook waits up to {waits} s for room; its timeout is {timeout} s")
    };
    Some(Check::ok(NAME, detail))
}

/// The events that end an automatic lease whose command never started. A missing one only
/// matters while automatic leases are on.
fn check_end_signals(on: bool, signals: &[(&'static str, Signal)]) -> Check {
    const NAME: &str = "end signals";
    let describe = |signal: &Signal| match signal {
        Signal::Registered => "registered".to_owned(),
        Signal::Missing => "missing".to_owned(),
        Signal::FromPlugin => "from the plugin".to_owned(),
        Signal::LeftOut(reason) => format!("left out, {reason}"),
        Signal::TooOld(version) => {
            format!("registered, but Claude Code {version} does not know it")
        }
    };
    let mut detail = signals
        .iter()
        .map(|(event, signal)| format!("{event} {}", describe(signal)))
        .collect::<Vec<_>>()
        .join("; ");
    let missing = signals.iter().any(|(_, signal)| *signal == Signal::Missing);
    let too_old = signals
        .iter()
        .any(|(_, signal)| matches!(signal, Signal::TooOld(_)));
    if !on {
        if missing || too_old {
            detail.push_str("; not needed while automatic leases are off");
        }
        return Check::ok(NAME, detail);
    }
    if missing {
        return Check::problem(
            NAME,
            Outcome::Warn,
            format!("{detail}: a lease whose command never started stays until the next stop"),
            REINSTALL,
        );
    }
    if too_old {
        return Check::problem(
            NAME,
            Outcome::Warn,
            detail,
            "update Claude Code, or remove the Interrupt hook that runs allot from \
             ~/.claude/settings.json",
        );
    }
    Check::ok(NAME, detail)
}

/// What allotd knows about newer releases: a warning when one is out or the last check or
/// install failed, and what to do about it.
fn check_update(update: &UpdateStatus) -> Check {
    let latest = update.latest.as_deref().unwrap_or("a newer release");
    let reason = update.reason.as_deref().unwrap_or("no reason was given");
    let installed = &update.installed;
    match update.state {
        UpdateState::Available => Check::problem(
            "update",
            Outcome::Warn,
            format!("{latest} is out; allotd is {installed}"),
            "`allot update`",
        ),
        UpdateState::InstallFailed => Check::problem(
            "update",
            Outcome::Warn,
            format!("installing {latest} failed: {reason}"),
            "`allot update` tries again; its log is update.log in the logs folder",
        ),
        UpdateState::CheckFailed => Check::problem(
            "update",
            Outcome::Warn,
            format!("the last check for a newer release failed: {reason}"),
            "allotd tries again within the hour; `allot update --check` asks now",
        ),
        UpdateState::Installing => Check::ok("update", format!("installing {latest}")),
        UpdateState::Disabled => Check::ok(
            "update",
            "checking for newer releases is off (update.check in the config)".to_owned(),
        ),
        UpdateState::Unchecked | UpdateState::Checking => Check::ok(
            "update",
            "no check for a newer release has finished yet; allotd checks soon after it \
             starts, then daily"
                .to_owned(),
        ),
        _ => Check::ok("update", format!("{installed} is the newest release")),
    }
}

fn check_not_running(stopped: Option<&StopRecord>, url: &str, now_ms: i64) -> Check {
    match stopped {
        Some(record) => Check::problem(
            "allotd",
            Outcome::Warn,
            format!("stopped: {}", describe_stop(record, now_ms)),
            "`allot daemon start` when you want leases again",
        ),
        None => Check::problem(
            "allotd",
            Outcome::Warn,
            format!("not running at {url}"),
            "`allot daemon start`; sessions also start it on their first heavy command",
        ),
    }
}

fn check_running(health: &HealthResponse, url: &str) -> Check {
    if let Some(error) = &health.config_error {
        return Check::problem(
            "allotd",
            Outcome::Fail,
            format!("allotd {} rejected the config: {error}", health.version),
            "fix the config file; allotd reloads it by itself",
        );
    }
    if health.version != VERSION {
        return Check::problem(
            "allotd",
            Outcome::Warn,
            format!(
                "allotd {} runs at {url}, but this allot is {VERSION}",
                health.version
            ),
            "`allot daemon stop`, then `allot daemon start`, to run the installed build",
        );
    }
    Check::ok(
        "allotd",
        format!(
            "allotd {} running at {url} (pid {})",
            health.version, health.pid
        ),
    )
}

#[cfg(test)]
mod tests {
    use std::{fs, process};

    use allot_shared::config::MAX_HOOK_WAIT_SECS;

    use super::*;
    use crate::{output::plain, registered::ClaudeVersion, test_support::TempDir};

    fn health(version: &str, config_error: Option<&str>) -> HealthResponse {
        HealthResponse {
            version: version.into(),
            pid: 4_242,
            uptime_secs: 5,
            config_error: config_error.map(Into::into),
        }
    }

    #[test]
    fn test_check_running_flags_another_version_and_a_rejected_config() {
        let url = "http://127.0.0.1:47800";
        assert_eq!(
            check_running(&health(VERSION, None), url).outcome,
            Outcome::Ok
        );
        let old = check_running(&health("0.0.1", None), url);
        assert_eq!(old.outcome, Outcome::Warn);
        assert!(old.detail.contains("allotd 0.0.1 runs"), "{}", old.detail);
        let rejected = check_running(&health(VERSION, Some("bad cores")), url);
        assert_eq!(rejected.outcome, Outcome::Fail);
        assert!(
            rejected.detail.ends_with("bad cores"),
            "{}",
            rejected.detail
        );
    }

    fn update(state: UpdateState, reason: Option<&str>) -> UpdateStatus {
        UpdateStatus {
            installed: "0.6.1".into(),
            state,
            latest: Some("0.7.0".into()),
            checked_at_ms: Some(5),
            release_url: None,
            reason: reason.map(Into::into),
            notes: Vec::new(),
            announce: None,
        }
    }

    #[test]
    fn test_check_update_warns_with_the_fix_when_a_release_is_out_or_a_step_failed() {
        let available = check_update(&update(UpdateState::Available, None));
        assert_eq!(available.outcome, Outcome::Warn);
        assert_eq!(available.detail, "0.7.0 is out; allotd is 0.6.1");
        assert_eq!(available.fix.as_deref(), Some("`allot update`"));

        let install = check_update(&update(UpdateState::InstallFailed, Some("no space")));
        assert_eq!(install.outcome, Outcome::Warn);
        assert_eq!(install.detail, "installing 0.7.0 failed: no space");

        let check = check_update(&update(UpdateState::CheckFailed, Some("offline")));
        assert_eq!(check.outcome, Outcome::Warn);
        assert!(
            check.detail.ends_with("failed: offline"),
            "{}",
            check.detail
        );
    }

    #[test]
    fn test_check_update_is_ok_when_current_off_busy_or_not_checked_yet() {
        for state in [
            UpdateState::UpToDate,
            UpdateState::Disabled,
            UpdateState::Installing,
            UpdateState::Unchecked,
            UpdateState::Checking,
        ] {
            let check = check_update(&update(state, None));
            assert_eq!(check.outcome, Outcome::Ok, "{state:?}");
            assert_eq!(check.fix, None, "{state:?}");
        }
        let off = check_update(&update(UpdateState::Disabled, None));
        assert!(off.detail.contains("update.check"), "{}", off.detail);
    }

    #[test]
    fn test_check_not_running_tells_a_stop_by_the_user_from_a_missing_allotd() {
        let url = "http://127.0.0.1:47800";
        let missing = check_not_running(None, url, 0);
        assert_eq!(missing.outcome, Outcome::Warn);
        assert_eq!(missing.detail, format!("not running at {url}"));

        let record = StopRecord {
            stopped_at_ms: 0,
            by: allot_shared::stop::StoppedBy::Cli,
        };
        let stopped = check_not_running(Some(&record), url, 61_000);
        assert_eq!(stopped.outcome, Outcome::Warn);
        assert!(
            stopped
                .detail
                .starts_with("stopped: you stopped it with `allot daemon stop` 1m 01s ago;"),
            "{}",
            stopped.detail
        );
        assert_eq!(
            stopped.fix.as_deref(),
            Some("`allot daemon start` when you want leases again")
        );
    }

    #[test]
    fn test_check_path_accepts_the_npm_launcher() {
        let paths = Paths::under(env::temp_dir().join("allot-doctor-npm"));
        let launcher = Path::new("npm").join("bin").join("allot.js");
        let check = check_path(&paths, Some(launcher.clone().into_os_string()));
        assert_eq!(check.outcome, Outcome::Ok);
        assert!(
            check.detail.ends_with(&launcher.display().to_string()),
            "{}",
            check.detail
        );
        assert_ne!(
            check_path(&paths, Some(OsString::new())).detail,
            check.detail
        );
    }

    #[test]
    fn test_check_found_accepts_only_an_identical_copy() {
        let root = env::temp_dir().join(format!("allot-doctor-copy-{}", process::id()));
        let paths = Paths::under(root.join("home"));
        fs::create_dir_all(paths.bin_dir()).unwrap();
        fs::write(paths.bin_dir().join(CLI_EXE), "build one").unwrap();
        let cargo_bin = root.join("cargo");
        fs::create_dir_all(&cargo_bin).unwrap();
        let found = cargo_bin.join(CLI_EXE);

        fs::write(&found, "build one").unwrap();
        let copy = check_found(Some(found.clone()), &paths, None, |_| None);
        assert_eq!(copy.outcome, Outcome::Ok);
        assert!(
            copy.detail.contains("a copy of this install"),
            "{}",
            copy.detail
        );

        fs::write(&found, "build two").unwrap();
        let other = check_found(Some(found), &paths, None, |_| None);
        assert_eq!(other.outcome, Outcome::Warn);
        assert!(other.fix.unwrap().contains("allot install"));
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn test_check_launcher_warns_when_the_npm_copy_is_older_than_the_install() {
        let paths = Paths::under(env::temp_dir().join("allot-doctor-launcher"));
        let launcher = Path::new("npm").join("bin").join("allot.js");
        let version = |text: &str| Version::parse(text).unwrap();

        let older = check_launcher(
            &launcher,
            &version("0.6.1"),
            Some(&version("0.7.0")),
            &paths,
        );
        assert_eq!(older.outcome, Outcome::Warn);
        assert!(older.detail.contains("npm 0.6.1"), "{}", older.detail);
        let fix = older.fix.unwrap();
        assert!(fix.contains("npm install -g @meh7an/allot@latest"), "{fix}");

        for installed in [Some(version("0.6.1")), Some(version("0.5.0")), None] {
            let same = check_launcher(&launcher, &version("0.6.1"), installed.as_ref(), &paths);
            assert_eq!(same.outcome, Outcome::Ok, "{installed:?}");
        }
    }

    #[test]
    fn test_check_found_names_the_upgrade_for_an_older_package_manager_copy() {
        let root = TempDir::new();
        let paths = Paths::under(root.path().join("home"));
        fs::create_dir_all(paths.bin_dir()).unwrap();
        fs::write(paths.bin_dir().join(CLI_EXE), "build two").unwrap();
        let cellar = root
            .path()
            .join("Cellar")
            .join("allot")
            .join("0.6.1")
            .join("bin");
        fs::create_dir_all(&cellar).unwrap();
        let found = cellar.join(CLI_EXE);
        fs::write(&found, "build one").unwrap();
        let version = |text: &str| Version::parse(text).unwrap();

        let older = check_found(Some(found.clone()), &paths, Some(&version("0.7.0")), |_| {
            Some(version("0.6.1"))
        });

        assert_eq!(older.outcome, Outcome::Warn);
        assert!(older.detail.contains("Homebrew 0.6.1"), "{}", older.detail);
        assert!(older.fix.unwrap().contains("`brew upgrade allot`"));

        let newer = check_found(Some(found), &paths, Some(&version("0.7.0")), |_| {
            Some(version("0.8.0"))
        });
        assert!(
            newer.detail.ends_with("not this install"),
            "{}",
            newer.detail
        );
    }

    fn hook(timeout: u64, timeout_arg: Option<u64>) -> PreToolHook {
        PreToolHook::Entry(PreTool {
            timeout,
            timeout_arg,
        })
    }

    #[test]
    fn test_check_automatic_setting_says_whether_the_switch_is_on() {
        let off = check_automatic_setting(&HookConfig::default());
        assert_eq!(off.outcome, Outcome::Ok);
        assert!(off.detail.starts_with("off:"), "{}", off.detail);
        let on = check_automatic_setting(&HookConfig {
            automatic_leases: true,
            wait_secs: 45,
            ..HookConfig::default()
        });
        assert_eq!(on.outcome, Outcome::Ok);
        assert!(
            on.detail.contains("on:") && on.detail.contains("45 s"),
            "{}",
            on.detail
        );
    }

    #[test]
    fn test_check_hook_wait_is_plain_for_the_shipped_registration_up_to_the_longest_wait() {
        for wait in [60, MAX_HOOK_WAIT_SECS] {
            let check = check_hook_wait(wait, PreToolHook::Plugin(PreTool::shipped())).unwrap();
            assert_eq!((check.outcome, check.fix), (Outcome::Ok, None));
            assert!(
                check.detail.contains(&format!("up to {wait} s")),
                "{}",
                check.detail
            );
        }
    }

    #[test]
    fn test_check_hook_wait_reports_an_older_entrys_limit_without_a_warning() {
        // No `--timeout`: the hook plans for 10 s and waits 5.
        let check = check_hook_wait(60, hook(10, None)).unwrap();
        assert_eq!((check.outcome, check.fix), (Outcome::Ok, None));
        assert!(
            check.detail.contains("at most 5 s of the 60 s")
                && check.detail.contains("no --timeout")
                && check.detail.contains("\"--timeout\", \"330\""),
            "{}",
            check.detail
        );
    }

    #[test]
    fn test_check_hook_wait_is_plain_when_the_registration_leaves_room() {
        let check = check_hook_wait(60, hook(330, Some(330))).unwrap();
        assert_eq!((check.outcome, check.fix), (Outcome::Ok, None));
        assert!(check.detail.contains("up to 60 s"), "{}", check.detail);
        // A short wait fits the 10 s a hook plans for without the argument.
        let short = check_hook_wait(5, hook(10, None)).unwrap();
        assert!(short.detail.contains("up to 5 s"), "{}", short.detail);
        let none = check_hook_wait(0, hook(10, None)).unwrap();
        assert!(none.detail.contains("up to 0 s"), "{}", none.detail);
    }

    #[test]
    fn test_check_hook_wait_warns_when_a_timeout_argument_leaves_too_little() {
        let check = check_hook_wait(60, hook(40, Some(40))).unwrap();
        assert_eq!(check.outcome, Outcome::Warn);
        assert!(
            check.detail.contains("at most 35 s of the 60 s"),
            "{}",
            check.detail
        );
        let fix = check.fix.unwrap();
        assert!(
            fix.contains("to 65") && fix.contains("hook.wait_secs to 35"),
            "{fix}"
        );
    }

    #[test]
    fn test_check_hook_wait_warns_when_claude_code_cuts_the_hook_off_early() {
        for registered in [hook(10, Some(330)), hook(5, None)] {
            let check = check_hook_wait(60, registered).unwrap();
            assert_eq!(check.outcome, Outcome::Warn, "{registered:?}");
            assert!(
                check.detail.contains("runs with no lease"),
                "{}",
                check.detail
            );
            assert!(check.fix.is_some());
        }
    }

    #[test]
    fn test_check_hook_wait_leaves_a_missing_entry_to_the_hooks_check() {
        assert_eq!(check_hook_wait(60, PreToolHook::Missing), None);
    }

    fn signals(interrupt: Signal) -> Vec<(&'static str, Signal)> {
        vec![
            ("PostToolBatch", Signal::Registered),
            ("PermissionDenied", Signal::Registered),
            ("Stop", Signal::Missing),
            ("SubagentStop", Signal::Registered),
            ("Interrupt", interrupt),
        ]
    }

    #[test]
    fn test_check_end_signals_lists_each_event_and_warns_on_a_missing_one_when_on() {
        let check = check_end_signals(true, &signals(Signal::Registered));
        assert_eq!(check.outcome, Outcome::Warn);
        assert!(
            check.detail.starts_with("PostToolBatch registered; PermissionDenied registered; Stop missing; SubagentStop registered; Interrupt registered"),
            "{}",
            check.detail
        );
        assert_eq!(check.fix.as_deref(), Some(REINSTALL));
    }

    #[test]
    fn test_check_end_signals_need_nothing_while_the_switch_is_off() {
        let check = check_end_signals(false, &signals(Signal::Missing));
        assert_eq!((check.outcome, check.fix), (Outcome::Ok, None));
        assert!(check.detail.contains("Stop missing"), "{}", check.detail);
        assert!(
            check
                .detail
                .ends_with("not needed while automatic leases are off")
        );
    }

    #[test]
    fn test_check_end_signals_accept_an_interrupt_left_out_and_name_why() {
        let mut all = signals(Signal::LeftOut(
            "Claude Code 2.1.331 is older than 2.1.335".into(),
        ));
        all[2].1 = Signal::Registered;
        let check = check_end_signals(true, &all);
        assert_eq!((check.outcome, check.fix), (Outcome::Ok, None));
        assert!(
            check
                .detail
                .contains("Interrupt left out, Claude Code 2.1.331 is older"),
            "{}",
            check.detail
        );
    }

    #[test]
    fn test_check_end_signals_warn_about_an_interrupt_entry_the_claude_code_does_not_know() {
        let mut all = signals(Signal::TooOld(ClaudeVersion(2, 1, 331)));
        all[2].1 = Signal::FromPlugin;
        let check = check_end_signals(true, &all);
        assert_eq!(check.outcome, Outcome::Warn);
        assert!(
            check
                .detail
                .contains("Claude Code 2.1.331 does not know it"),
            "{}",
            check.detail
        );
        assert!(check.fix.unwrap().contains("update Claude Code"));
    }

    #[test]
    fn test_check_automatic_leases_reads_the_config_and_the_registered_hooks() {
        let home = TempDir::new();
        let paths = Paths::under(home.path());
        fs::create_dir_all(paths.config_file().parent().unwrap()).unwrap();
        fs::create_dir_all(home.path().join(".claude")).unwrap();
        let exe = paths.bin_dir().join(CLI_EXE);
        let settings = serde_json::json!({ "hooks": { "PreToolUse": [{ "hooks": [{
            "command": exe, "args": ["hook", "pre-tool"], "timeout": 10,
        }] }] } });
        fs::write(
            home.path().join(".claude/settings.json"),
            settings.to_string(),
        )
        .unwrap();
        let names = |checks: &[Check]| checks.iter().map(|check| check.name).collect::<Vec<_>>();

        // Off: the setting and the events, and no wait to check.
        let off = check_automatic_leases(&paths);
        assert_eq!(names(&off), ["automatic leases", "end signals"]);
        assert!(off[0].detail.starts_with("off:"), "{}", off[0].detail);

        fs::write(
            paths.config_file(),
            "[hook]\nautomatic_leases = true\nwait_secs = 30\n",
        )
        .unwrap();
        let on = check_automatic_leases(&paths);
        assert_eq!(names(&on), ["automatic leases", "hook wait", "end signals"]);
        assert!(on[0].detail.contains("30 s"), "{}", on[0].detail);
        assert!(
            on[1].detail.contains("at most 5 s of the 30 s"),
            "{}",
            on[1].detail
        );
        assert_eq!(on[2].outcome, Outcome::Warn, "{}", on[2].detail);

        // A config that cannot be read is the config check's to report.
        fs::write(paths.config_file(), "[hook]\nautomatic_leases = 3\n").unwrap();
        assert!(check_automatic_leases(&paths).is_empty());
    }

    #[test]
    fn test_check_nesting_asks_for_a_restart_near_and_at_the_limit() {
        for left in [0, nesting::LOW - 1] {
            let check = check_nesting(left);
            assert_eq!(check.outcome, Outcome::Warn);
            assert!(
                check.fix.unwrap().starts_with("restart this Claude Code"),
                "{left} left"
            );
        }
        assert_eq!(check_nesting(nesting::LOW).outcome, Outcome::Ok);
    }

    #[test]
    fn test_format_report_puts_each_fix_under_its_check() {
        let checks = [
            Check::ok("binaries", "all three".into()),
            Check::problem("path", Outcome::Warn, "not on PATH".into(), "add it"),
        ];
        let text = plain(format_report(&checks));
        assert_eq!(
            text,
            "ok    binaries  all three\nwarn  path      not on PATH\n                fix: add \
             it\n"
        );
        let healthy = plain(format_report(&checks[..1]));
        assert!(healthy.ends_with("\nall checks passed\n"), "{healthy}");
    }

    #[test]
    fn test_check_json_names_the_outcome_in_snake_case() {
        let check = Check::problem("path", Outcome::Warn, "x".into(), "y");
        assert_eq!(
            serde_json::to_value(&check).unwrap(),
            serde_json::json!({ "name": "path", "outcome": "warn", "detail": "x", "fix": "y" })
        );
    }
}
