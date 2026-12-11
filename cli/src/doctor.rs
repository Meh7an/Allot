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
    config::Config,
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
    output::{BAD, GOOD, WAIT, paint, print_json},
    registration::{self, State},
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

    use super::*;
    use crate::{output::plain, test_support::TempDir};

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
