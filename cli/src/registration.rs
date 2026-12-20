//! The parts of the setup that live in Claude Code's and the OS's own configuration: the
//! Claude Code plugin, and what starts allotd at login. Where the plugin cannot be installed
//! (no `claude`, or one too old for `claude plugin`), the setup without it: the MCP server, the
//! hooks, the CLAUDE.md rule and the skill copy. `allot install` sets them up and `allot
//! uninstall` removes them again. A file is only written when something in it changes, after a
//! copy of the old one is kept beside it.

mod autostart;
mod claude_json;
mod claude_md;
mod json;
#[cfg(target_os = "macos")]
mod launchd;
mod mcp;
mod plugin;
mod settings;
#[cfg(target_os = "linux")]
mod systemd;
#[cfg(windows)]
mod task;

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use allot_shared::{
    atomic_file,
    paths::Paths,
    platform::{CLI_EXE, DAEMON_EXE, MCP_EXE},
};
use anyhow::{Context, bail};
use serde_json::Value;

use self::{claude_md::Added, plugin::PluginState};
use crate::registered::{
    ClaudeVersion, END_SIGNAL_EVENTS, HOOKS, HookSpec, INTERRUPT, INTERRUPT_EVENT,
    InterruptSupport, MCP_NAME, PreTool, hook_registered, is_allot_hook, mcp_registered,
    missing_hooks, missing_of, pre_tool_registered,
};
#[cfg(windows)]
use crate::{legacy, registered::same_path};

/// Whether a step is done, as far as allot can tell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Done,
    Missing,
    /// The file or command that would tell could not be read.
    Unknown,
}

impl State {
    fn label(self) -> &'static str {
        match self {
            Self::Done => "[done]",
            Self::Missing => "[todo]",
            Self::Unknown => "[check]",
        }
    }
}

/// One line of the setup report, with what to do by hand when it is not done.
struct Step {
    state: State,
    title: String,
    /// What this run changed, or why it could not.
    note: Option<String>,
    manual: Vec<String>,
}

impl Step {
    fn done(title: String) -> Self {
        Self {
            state: State::Done,
            title,
            note: None,
            manual: Vec::new(),
        }
    }

    fn changed(title: String, note: String) -> Self {
        Self {
            note: Some(note),
            ..Self::done(title)
        }
    }

    fn manual(state: State, title: String, note: Option<String>, manual: Vec<String>) -> Self {
        Self {
            state,
            title,
            note,
            manual,
        }
    }

    fn print(&self, number: usize) {
        println!();
        let note = self
            .note
            .as_ref()
            .map(|note| format!(" ({note})"))
            .unwrap_or_default();
        if self.state == State::Done {
            println!("{number}. {} {}{note}", self.state.label(), self.title);
            return;
        }
        println!("{number}. {} {}{note}:", self.state.label(), self.title);
        for line in &self.manual {
            println!("   {line}");
        }
    }
}

/// One part of the setup as it is now, read without changing anything, for `allot doctor`.
#[derive(Debug)]
pub struct Inspection {
    /// A short name, such as `hooks`.
    pub name: &'static str,
    pub state: State,
    /// What was looked at, and what is wrong when it is not done.
    pub detail: String,
}

/// Reads the plugin, or without it the MCP server, the hooks, the CLAUDE.md rule and the skill
/// copy, then allotd's autostart, in that order.
pub fn inspect(paths: &Paths) -> Vec<Inspection> {
    let mut inspections = match plugin_state(paths) {
        Some(PluginState::Missing) => vec![
            inspect_mcp(paths),
            inspect_hooks(paths),
            inspect_rule(paths),
            inspect_skill(paths),
        ],
        state => vec![inspect_plugin(paths, state)],
    };
    inspections.push(inspect_autostart(paths));
    inspections
}

/// What this install has set up, as `allot update` keeps it: Claude Code when the plugin is
/// enabled or any step of the setup without it is in place, and the autostart when it starts
/// this install's allotd. A step that cannot be read counts as absent, which only means the
/// update does not set it up again.
pub fn current_setup(paths: &Paths) -> Setup {
    let claude = match plugin_state(paths) {
        Some(PluginState::Ready | PluginState::OtherBin(_)) => true,
        Some(PluginState::Missing) => [
            inspect_mcp(paths),
            inspect_hooks(paths),
            inspect_rule(paths),
        ]
        .iter()
        .any(|step| step.state == State::Done),
        Some(PluginState::Disabled) | None => false,
    };
    Setup {
        claude,
        autostart: inspect_autostart(paths).state == State::Done,
    }
}

/// The plugin as `settings.json` has it; `None` when the file cannot be read.
fn plugin_state(paths: &Paths) -> Option<PluginState> {
    let settings = read_json(&settings_json(paths))?.unwrap_or_default();
    Some(plugin::state(&settings, &paths.bin_dir()))
}

/// The plugin step for `allot doctor`, from its `state` (`None`: unreadable settings).
fn inspect_plugin(paths: &Paths, state: Option<PluginState>) -> Inspection {
    let file = settings_json(paths);
    let bin = paths.bin_dir();
    let (state, detail) = match state {
        Some(PluginState::Ready) => (
            State::Done,
            format!("plugin {} runs {}", crate::plugin::ID, bin.display()),
        ),
        Some(PluginState::Disabled) => (
            State::Missing,
            format!(
                "plugin {} is turned off (claude plugin enable {})",
                crate::plugin::ID,
                crate::plugin::ID
            ),
        ),
        Some(PluginState::OtherBin(found)) => (
            State::Missing,
            format!(
                "plugin {}'s bin option is {}, not {}",
                crate::plugin::ID,
                found.as_deref().unwrap_or("unset"),
                bin.display()
            ),
        ),
        Some(PluginState::Missing) => (
            State::Missing,
            format!("plugin {} is not installed", crate::plugin::ID),
        ),
        None => (
            State::Unknown,
            format!("{} cannot be read as JSON", file.display()),
        ),
    };
    Inspection {
        name: "plugin",
        state,
        detail,
    }
}

fn inspect_mcp(paths: &Paths) -> Inspection {
    let file = claude_json(paths);
    let exe = allot_mcp_exe(paths);
    let (state, detail) = match read_json(&file) {
        Some(Some(config)) if mcp_registered(&config, &exe) => (
            State::Done,
            format!("MCP server \"{MCP_NAME}\" in {}", file.display()),
        ),
        Some(_) => (
            State::Missing,
            format!(
                "{} has no user-scope MCP server \"{MCP_NAME}\" that runs {}",
                file.display(),
                exe.display()
            ),
        ),
        None => (
            State::Unknown,
            format!("{} cannot be read as JSON", file.display()),
        ),
    };
    Inspection {
        name: "mcp",
        state,
        detail,
    }
}

fn inspect_hooks(paths: &Paths) -> Inspection {
    let file = settings_json(paths);
    let missing =
        read_text(&file).and_then(|text| missing_hooks(text.as_deref(), &allot_exe(paths)));
    let (state, detail) = match missing {
        Ok(missing) if missing.is_empty() => (State::Done, format!("hooks in {}", file.display())),
        Ok(missing) => {
            let events: Vec<&str> = missing.iter().map(|hook| hook.event).collect();
            (
                State::Missing,
                format!("{} lacks {}", file.display(), events.join(", ")),
            )
        }
        Err(error) => (State::Unknown, format!("{error:#}")),
    };
    Inspection {
        name: "hooks",
        state,
        detail,
    }
}

fn inspect_rule(paths: &Paths) -> Inspection {
    let rule = rule_file(paths);
    let claude_md = claude_md(paths);
    let found = read_text(&rule).and_then(|text| Ok((text, read_text(&claude_md)?)));
    let (state, detail) = match found {
        Ok((Some(text), Some(md))) if text == claude_md::RULE && claude_md::has_import(&md) => {
            (State::Done, format!("rule {} imported", rule.display()))
        }
        Ok((None, _)) => (State::Missing, format!("no rule at {}", rule.display())),
        Ok((Some(text), _)) if text != claude_md::RULE => (
            State::Missing,
            format!("{} is not this version's rule", rule.display()),
        ),
        Ok(_) => (
            State::Missing,
            format!(
                "{} lacks the line @{}",
                claude_md.display(),
                claude_md::FILE_NAME
            ),
        ),
        Err(error) => (State::Unknown, format!("{error:#}")),
    };
    Inspection {
        name: "rule",
        state,
        detail,
    }
}

fn inspect_skill(paths: &Paths) -> Inspection {
    let file = skill_dir(paths).join(SKILL_FILE);
    let (state, detail) = match read_text(&file) {
        Ok(Some(text)) if text == crate::plugin::SKILL => {
            (State::Done, format!("skill {}", file.display()))
        }
        Ok(Some(_)) => (
            State::Missing,
            format!("{} is not this version's skill", file.display()),
        ),
        Ok(None) => (State::Missing, format!("no skill at {}", file.display())),
        Err(error) => (State::Unknown, format!("{error:#}")),
    };
    Inspection {
        name: "skill",
        state,
        detail,
    }
}

fn inspect_autostart(paths: &Paths) -> Inspection {
    let allotd = allotd_exe(paths);
    let title = autostart::title(paths);
    let (state, detail) = match autostart::current(paths) {
        found if found.starts(&allotd) => (State::Done, title),
        autostart::Found::Runs(other) => (State::Missing, format!("{title} starts {other}")),
        autostart::Found::Missing => (State::Missing, format!("{title} is not set up")),
        autostart::Found::Unknown => (State::Unknown, format!("{title} could not be read")),
    };
    Inspection {
        name: "autostart",
        state,
        detail,
    }
}

/// The skill copy's file name in [`skill_dir`].
const SKILL_FILE: &str = "SKILL.md";

/// The per-user `resource-guard` skill directory Claude Code loads skills from.
fn skill_dir(paths: &Paths) -> PathBuf {
    claude_dir(paths).join("skills").join("resource-guard")
}

fn claude_dir(paths: &Paths) -> PathBuf {
    paths.home().join(".claude")
}

fn claude_json(paths: &Paths) -> PathBuf {
    paths.home().join(".claude.json")
}

fn settings_json(paths: &Paths) -> PathBuf {
    claude_dir(paths).join("settings.json")
}

fn claude_md(paths: &Paths) -> PathBuf {
    claude_dir(paths).join("CLAUDE.md")
}

fn rule_file(paths: &Paths) -> PathBuf {
    claude_dir(paths).join(claude_md::FILE_NAME)
}

fn allot_exe(paths: &Paths) -> PathBuf {
    paths.bin_dir().join(CLI_EXE)
}

fn allot_mcp_exe(paths: &Paths) -> PathBuf {
    paths.bin_dir().join(MCP_EXE)
}

fn allotd_exe(paths: &Paths) -> PathBuf {
    paths.bin_dir().join(DAEMON_EXE)
}

/// What `allot install` sets up besides its own files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Setup {
    /// The MCP server, the hooks, and the CLAUDE.md rule.
    pub claude: bool,
    /// What starts allotd at login: the scheduled task on Windows, the systemd user unit on
    /// Linux, the LaunchAgent on macOS.
    pub autostart: bool,
}

/// Registers the MCP server, adds the hooks and the CLAUDE.md import, and sets up allotd's
/// autostart where missing, as `setup` asks, then prints every step with what is still left to
/// do by hand. Returns whether the autostart is in place.
pub fn register(paths: &Paths, setup: Setup) -> bool {
    let mut steps = Vec::new();
    if setup.claude {
        steps.extend(register_claude(paths));
        steps.push(register_interrupt(paths));
    }
    let claude_changed = steps
        .iter()
        .any(|step| step.state == State::Done && step.note.is_some());
    let mut autostarted = false;
    if setup.autostart {
        let step = register_autostart(paths);
        autostarted = step.state == State::Done;
        steps.push(step);
    }
    if steps.is_empty() {
        return autostarted;
    }
    println!();
    println!("Setup; [todo] and [check] steps are yours to run:");
    for (index, step) in steps.iter().enumerate() {
        step.print(index + 1);
    }
    if claude_changed {
        println!();
        println!("Open Claude Code sessions load Allot's setup when they start; restart them.");
    }
    autostarted
}

/// Installs the plugin and removes the setup from before it. Where the plugin cannot be
/// installed, sets up the MCP server, the hooks, the CLAUDE.md rule and the skill copy instead.
fn register_claude(paths: &Paths) -> Vec<Step> {
    let bin = paths.bin_dir();
    let title = format!("Claude Code plugin {}", crate::plugin::ID);
    let before = plugin_state(paths);
    let failure = match plugin::install(&bin) {
        Ok(true) => None,
        // Without `claude`, such as under the menu bar app, a plugin in place stays as it is:
        // the setup without it beside the plugin would run every hook twice.
        Ok(false) => {
            return match before {
                Some(PluginState::Missing) | None => setup_without_plugin(paths, None),
                Some(PluginState::Ready) => vec![Step::done(title)],
                Some(PluginState::Disabled) => vec![Step::manual(
                    State::Missing,
                    title,
                    Some("it is turned off".to_owned()),
                    vec![format!("claude plugin enable {}", crate::plugin::ID)],
                )],
                Some(PluginState::OtherBin(_)) => vec![Step::manual(
                    State::Missing,
                    title,
                    Some("claude was not found to point it at this install".to_owned()),
                    plugin::manual_install(&bin),
                )],
            };
        }
        Err(error) => Some(error),
    };
    let after = plugin_state(paths);
    let step = match (&after, failure) {
        (Some(PluginState::Ready), None) if before == after => Step::done(title),
        (Some(PluginState::Ready), None) => {
            Step::changed(title, "installed with claude plugin".to_owned())
        }
        // A later command failed, such as the update without a network; the plugin works.
        (Some(PluginState::Ready), Some(error)) => Step::changed(title, format!("{error:#}")),
        (Some(PluginState::Disabled), _) => Step::manual(
            State::Missing,
            title,
            Some("it is turned off".to_owned()),
            vec![format!("claude plugin enable {}", crate::plugin::ID)],
        ),
        (_, Some(error)) => {
            // No half-set-up plugin is left beside the setup without it.
            if after != Some(PluginState::Missing) {
                let _ = plugin::uninstall();
            }
            return setup_without_plugin(paths, Some(error));
        }
        (_, None) => Step::manual(
            State::Unknown,
            title,
            Some(format!(
                "claude plugin succeeded, but {} does not show it enabled for {}",
                settings_json(paths).display(),
                bin.display()
            )),
            plugin::manual_install(&bin),
        ),
    };
    let ready = step.state == State::Done;
    let mut steps = vec![step];
    if ready {
        steps.extend(remove_setup_without_plugin(paths));
    }
    steps
}

/// The MCP server, the hooks, the CLAUDE.md rule and the skill copy, for a Claude Code without
/// `claude plugin`; `error` says why the plugin failed when `claude` was found.
fn setup_without_plugin(paths: &Paths, error: Option<anyhow::Error>) -> Vec<Step> {
    let mut steps = Vec::new();
    if let Some(error) = error {
        steps.push(Step::changed(
            "Claude Code setup without the plugin".to_owned(),
            format!("the plugin could not be installed: {error:#}"),
        ));
    }
    steps.extend([
        register_mcp(paths),
        add_hooks(paths),
        import_rule(paths),
        copy_skill(paths),
    ]);
    steps
}

/// Removes the setup without the plugin, which the plugin replaces; `None` when there was none.
fn remove_setup_without_plugin(paths: &Paths) -> Option<Step> {
    let mut undone = Undone::default();
    undone.setup_without_plugin(paths, false);
    let title = "Setup from before the plugin".to_owned();
    let done = (!undone.done.is_empty()).then(|| undone.done.join("; "));
    match (done, undone.manual.is_empty()) {
        (None, true) => None,
        (Some(done), true) => Some(Step::changed(title, done)),
        (done, false) => Some(Step::manual(State::Missing, title, done, undone.manual)),
    }
}

/// Writes this version's skill to the skill copy.
fn copy_skill(paths: &Paths) -> Step {
    let file = skill_dir(paths).join(SKILL_FILE);
    let title = format!("Skill {}", file.display());
    match write_if_changed(&file, crate::plugin::SKILL) {
        Ok(true) => Step::changed(title, "copied the resource-guard skill".to_owned()),
        Ok(false) => Step::done(title),
        Err(error) => Step::manual(
            State::Missing,
            title,
            Some(format!("{error:#}")),
            vec![format!(
                "Run allot install again once {} can be written.",
                file.display()
            )],
        ),
    }
}

fn register_mcp(paths: &Paths) -> Step {
    let exe = allot_mcp_exe(paths);
    let title = "MCP server, user scope".to_owned();
    let config = read_json(&claude_json(paths));
    if let Some(Some(config)) = &config
        && mcp_registered(config, &exe)
    {
        return Step::done(title);
    }
    // An entry of this name that runs another exe, such as a development build.
    let replace =
        matches!(&config, Some(Some(config)) if !config["mcpServers"][MCP_NAME].is_null());
    match mcp::add(&exe, replace) {
        Ok(true) => Step::changed(title, "registered with claude mcp add".to_owned()),
        Ok(false) => write_mcp_entry(paths, title),
        Err(error) => {
            let mut manual = Vec::new();
            if replace {
                manual.push(format!("claude mcp remove --scope user {MCP_NAME}"));
            }
            manual.push(format!(
                "claude mcp add --scope user {MCP_NAME} -- \"{}\"",
                exe.display()
            ));
            manual.push("Sessions load it when they start; restart open sessions.".to_owned());
            Step::manual(State::Missing, title, Some(format!("{error:#}")), manual)
        }
    }
}

/// Without the `claude` command, the entry goes into `~/.claude.json` directly.
fn write_mcp_entry(paths: &Paths, title: String) -> Step {
    let path = claude_json(paths);
    let exe = allot_mcp_exe(paths);
    let written = read_text(&path).and_then(|text| {
        let new = claude_json::set_server(text.as_deref().unwrap_or_default(), &exe)?;
        rewrite(&path, text.as_deref(), &new)
    });
    match written {
        Ok(backup) => Step::changed(
            title,
            format!(
                "claude was not found, so it was written to {}{}",
                path.display(),
                backup_note(backup)
            ),
        ),
        Err(error) => Step::manual(
            State::Missing,
            title,
            Some(format!("{error:#}")),
            vec![
                format!(
                    "claude mcp add --scope user {MCP_NAME} -- \"{}\"",
                    exe.display()
                ),
                format!(
                    "The claude command was not found; set {} to its path, or run this where \
                     it is on PATH.",
                    mcp::CLAUDE_VAR
                ),
            ],
        ),
    }
}

fn add_hooks(paths: &Paths) -> Step {
    let path = settings_json(paths);
    let title = format!("Hooks in {}", path.display());
    let exe = allot_exe(paths);
    let unreadable = |error: anyhow::Error| {
        Step::manual(
            State::Unknown,
            title.clone(),
            Some(format!("{error:#}")),
            manual_hooks(paths, &HOOKS),
        )
    };
    let text = match read_text(&path) {
        Ok(text) => text,
        Err(error) => return unreadable(error),
    };
    let missing = match missing_hooks(text.as_deref(), &exe) {
        Ok(missing) => missing,
        Err(error) => return unreadable(error),
    };
    if missing.is_empty() {
        return Step::done(title);
    }
    let old = text.as_deref().unwrap_or_default();
    match settings::add_hooks(old, &missing, &hook_command(paths))
        .and_then(|new| rewrite(&path, text.as_deref(), &new))
    {
        Ok(backup) => {
            let events = missing
                .iter()
                .map(|hook| hook.event)
                .collect::<Vec<_>>()
                .join(", ");
            Step::changed(title, format!("added {events}{}", backup_note(backup)))
        }
        Err(error) => Step::manual(
            State::Missing,
            title.clone(),
            Some(format!("{error:#}")),
            manual_hooks(paths, &missing),
        ),
    }
}

/// How to add the `missing` hook entries by hand.
fn manual_hooks(paths: &Paths, missing: &[HookSpec]) -> Vec<String> {
    let mut lines =
        vec!["Add each entry to the array of its event under \"hooks\" (they load live):".into()];
    for hook in missing {
        lines.push(format!("\"{}\":", hook.event));
        lines.extend(
            settings::hook_entry_text(hook, &hook_command(paths))
                .lines()
                .map(|line| format!("  {line}")),
        );
    }
    lines
}

/// The Claude Code version, read with `claude --version`.
fn claude_version() -> Option<ClaudeVersion> {
    mcp::claude_version().and_then(|text| ClaudeVersion::parse(&text))
}

/// Adds the Interrupt hook to `settings.json` when Claude Code knows the event, with or without
/// the plugin (which does not provide it): a settings file that names an event an older Claude
/// Code does not know opens a dialog there. Left out when the version cannot be read.
fn register_interrupt(paths: &Paths) -> Step {
    let path = settings_json(paths);
    let title = format!("Interrupt hook in {}", path.display());
    if let Some(reason) = InterruptSupport::of(claude_version()).left_out() {
        return Step::done(format!("{title}: left out, {reason}"));
    }
    let exe = allot_exe(paths);
    let wanted = [INTERRUPT];
    let unreadable = |error: anyhow::Error| {
        Step::manual(
            State::Unknown,
            title.clone(),
            Some(format!("{error:#}")),
            manual_hooks(paths, &wanted),
        )
    };
    let text = match read_text(&path) {
        Ok(text) => text,
        Err(error) => return unreadable(error),
    };
    let missing = match missing_of(text.as_deref(), &exe, &wanted) {
        Ok(missing) => missing,
        Err(error) => return unreadable(error),
    };
    if missing.is_empty() {
        return Step::done(title);
    }
    let old = text.as_deref().unwrap_or_default();
    match settings::add_hooks(old, &missing, &hook_command(paths))
        .and_then(|new| rewrite(&path, text.as_deref(), &new))
    {
        Ok(backup) => Step::changed(title, format!("added{}", backup_note(backup))),
        Err(error) => Step::manual(
            State::Missing,
            title.clone(),
            Some(format!("{error:#}")),
            manual_hooks(paths, &missing),
        ),
    }
}

/// How the lease-check hook is registered, for `allot doctor`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreToolHook {
    /// The plugin provides it, as this build ships it.
    Plugin(PreTool),
    /// An entry of `settings.json`, from the setup without the plugin.
    Entry(PreTool),
    /// `settings.json` has no entry.
    Missing,
}

/// The lease-check hook as Claude Code runs it; `None` when the plugin is turned off or set up for
/// another folder, or `settings.json` cannot be read, which the plugin and hooks checks report.
pub fn pre_tool_hook(paths: &Paths) -> Option<PreToolHook> {
    let settings = read_json(&settings_json(paths))?.unwrap_or_default();
    match plugin::state(&settings, &paths.bin_dir()) {
        PluginState::Ready => Some(PreToolHook::Plugin(PreTool::shipped())),
        PluginState::Missing => Some(
            pre_tool_registered(&settings, &allot_exe(paths))
                .map_or(PreToolHook::Missing, PreToolHook::Entry),
        ),
        PluginState::Disabled | PluginState::OtherBin(_) => None,
    }
}

/// One end-signal event of automatic leases, as `allot doctor` sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Signal {
    Registered,
    Missing,
    /// The plugin's hooks file provides it, which doctor does not read.
    FromPlugin,
    /// Not registered on purpose, and why.
    LeftOut(String),
    /// Registered, but this Claude Code does not know the event.
    TooOld(ClaudeVersion),
}

/// The events that end an automatic lease whose command never started, besides the end of the
/// command itself, each with how it is registered; `None` when `pre_tool_hook` would be.
pub fn end_signals(paths: &Paths) -> Option<Vec<(&'static str, Signal)>> {
    end_signals_for(paths, claude_version())
}

/// [`end_signals`] for the Claude Code `version`.
fn end_signals_for(
    paths: &Paths,
    version: Option<ClaudeVersion>,
) -> Option<Vec<(&'static str, Signal)>> {
    let settings = read_json(&settings_json(paths))?.unwrap_or_default();
    let exe = allot_exe(paths);
    let state = plugin::state(&settings, &paths.bin_dir());
    let mut signals: Vec<(&'static str, Signal)> = match state {
        PluginState::Ready => END_SIGNAL_EVENTS
            .map(|event| (event, Signal::FromPlugin))
            .into(),
        PluginState::Missing => END_SIGNAL_EVENTS
            .into_iter()
            .map(|event| {
                let spec = HOOKS.iter().find(|hook| hook.event == event);
                let found =
                    spec.is_some_and(|hook| hook_registered(&settings, event, hook.args, &exe));
                (
                    event,
                    if found {
                        Signal::Registered
                    } else {
                        Signal::Missing
                    },
                )
            })
            .collect(),
        PluginState::Disabled | PluginState::OtherBin(_) => return None,
    };
    let found = hook_registered(&settings, INTERRUPT_EVENT, INTERRUPT.args, &exe);
    let interrupt = match (InterruptSupport::of(version), found) {
        (InterruptSupport::TooOld(version), true) => Signal::TooOld(version),
        (support, false) => support.left_out().map_or(Signal::Missing, Signal::LeftOut),
        (_, true) => Signal::Registered,
    };
    signals.push((INTERRUPT_EVENT, interrupt));
    Some(signals)
}

fn import_rule(paths: &Paths) -> Step {
    let rule = rule_file(paths);
    let path = claude_md(paths);
    let title = format!("CLAUDE.md rule in {}", rule.display());
    let failed = |error: anyhow::Error| {
        Step::manual(
            State::Missing,
            title.clone(),
            Some(format!("{error:#}")),
            vec![format!(
                "Write the allot rule to {} and add the line @{} to {} between \
                 sessions.",
                rule.display(),
                claude_md::FILE_NAME,
                path.display()
            )],
        )
    };
    // Rewritten every time: an upgrade may change the rule.
    let rule_changed = match write_if_changed(&rule, claude_md::RULE) {
        Ok(changed) => changed,
        Err(error) => return failed(error),
    };
    let text = match read_text(&path) {
        Ok(text) => text,
        Err(error) => return failed(error),
    };
    let old = text.as_deref().unwrap_or_default();
    let mut notes = Vec::new();
    let imported = match claude_md::add_import(old) {
        None => old.to_owned(),
        Some((new, added)) => {
            let backup = match rewrite(&path, text.as_deref(), &new) {
                Ok(backup) => backup,
                Err(error) => return failed(error),
            };
            notes.push(match added {
                Added::ReplacedCopy => format!(
                    "replaced the pasted rule in CLAUDE.md with an import{}",
                    backup_note(backup)
                ),
                Added::ReplacedOldImport => format!(
                    "replaced the Resources Helper import in CLAUDE.md{}",
                    backup_note(backup)
                ),
                Added::Appended => format!("added the import to CLAUDE.md{}", backup_note(backup)),
            });
            new
        }
    };
    if notes.is_empty() && rule_changed {
        notes.push("updated the rule".to_owned());
    }
    if claude_md::has_other_copy(&imported) {
        notes.push(format!(
            "{} also has its own copy of the rule; remove it",
            path.display()
        ));
    }
    if notes.is_empty() {
        Step::done(title)
    } else {
        Step::changed(title, notes.join("; "))
    }
}

/// Sets up what starts this install's allotd at login, unless it is in place already.
fn register_autostart(paths: &Paths) -> Step {
    let title = autostart::title(paths);
    let allotd = allotd_exe(paths);
    match autostart::set_up(paths, &allotd) {
        Ok(None) => Step::done(title),
        Ok(Some(note)) => Step::changed(title, note),
        Err(error) => Step::manual(
            State::Missing,
            title,
            Some(format!("{error:#}")),
            autostart::manual_set_up(paths, &allotd),
        ),
    }
}

/// Uninstalls the plugin, removes the MCP server, the hooks, the CLAUDE.md import, the skill
/// copy and allotd's autostart, prints what it removed, and returns what is left to undo by
/// hand, for [`print_manual_steps`].
pub fn unregister(paths: &Paths) -> Vec<String> {
    let mut undone = Undone::default();
    undone.plugin(paths);
    undone.setup_without_plugin(paths, true);
    match autostart::remove(paths, &allotd_exe(paths)) {
        Ok(Some(line)) => undone.done.push(line),
        Ok(None) => {}
        Err(error) => undone
            .manual
            .push(format!("{} ({error:#})", autostart::manual_remove(paths))),
    }
    for line in &undone.done {
        println!("{line}");
    }
    undone.manual
}

/// What a removal did, and what it left to do by hand.
#[derive(Debug, Default)]
struct Undone {
    done: Vec<String>,
    manual: Vec<String>,
}

impl Undone {
    /// Uninstalls the plugin and its marketplace, when the settings show the plugin.
    fn plugin(&mut self, paths: &Paths) {
        if matches!(plugin_state(paths), Some(PluginState::Missing) | None) {
            return;
        }
        let manual = format!("claude plugin uninstall {}", crate::plugin::ID);
        match plugin::uninstall() {
            Ok(true) => self
                .done
                .push(format!("uninstalled the plugin {}", crate::plugin::ID)),
            Ok(false) => self
                .manual
                .push(format!("{manual} (the claude command was not found)")),
            Err(error) => self.manual.push(format!("{manual} ({error:#})")),
        }
    }

    /// Removes the MCP server, the hooks, the CLAUDE.md import with its rule file, and the
    /// skill copy. The Interrupt hook goes only with `interrupt`: an install with the plugin
    /// keeps it, since the plugin does not provide it.
    fn setup_without_plugin(&mut self, paths: &Paths, interrupt: bool) {
        self.mcp_server(paths);
        let mut hooks = HOOKS.clone();
        if interrupt {
            hooks.push(INTERRUPT);
        }
        self.hooks(paths, &hooks);
        self.rule(paths);
        self.skill(paths);
    }

    fn skill(&mut self, paths: &Paths) {
        let dir = skill_dir(paths);
        let file = dir.join(SKILL_FILE);
        match fs::remove_file(&file) {
            Ok(()) => self
                .done
                .push(format!("removed the skill copy {}", file.display())),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => self
                .manual
                .push(format!("Delete {} ({error})", file.display())),
        }
        // Only an empty directory is removed: anything else in it is not ours.
        let _ = fs::remove_dir(&dir);
    }

    fn mcp_server(&mut self, paths: &Paths) {
        match read_json(&claude_json(paths)) {
            Some(Some(config)) if config["mcpServers"][MCP_NAME].is_null() => {}
            Some(None) => {}
            _ => match mcp::remove(MCP_NAME) {
                Ok(true) => self.done.push("removed the MCP server".to_owned()),
                Ok(false) => {
                    let path = claude_json(paths);
                    let removed = read_text(&path).and_then(|text| {
                        let text = text.unwrap_or_default();
                        match claude_json::remove_server(&text, MCP_NAME)? {
                            Some(new) => rewrite(&path, Some(&text), &new).map(|_| true),
                            None => Ok(false),
                        }
                    });
                    match removed {
                        Ok(true) => self
                            .done
                            .push(format!("removed the MCP server from {}", path.display())),
                        Ok(false) => {}
                        Err(error) => self.manual.push(format!(
                            "claude mcp remove --scope user {MCP_NAME} ({error:#})"
                        )),
                    }
                }
                Err(error) => self.manual.push(format!(
                    "claude mcp remove --scope user {MCP_NAME} ({error:#})"
                )),
            },
        }
    }

    /// Removes the hook entries in `remove`.
    fn hooks(&mut self, paths: &Paths, remove: &[HookSpec]) {
        let path = settings_json(paths);
        let removed = read_text(&path).and_then(|text| {
            let Some(text) = text else {
                return Ok(false);
            };
            let Some(new) = settings::remove_hooks(&text, &allot_exe(paths), remove)? else {
                return Ok(false);
            };
            rewrite(&path, Some(&text), &new).map(|_| true)
        });
        match removed {
            Ok(true) => self
                .done
                .push(format!("removed the hooks from {}", path.display())),
            Ok(false) => {}
            Err(error) => self.manual.push(format!(
                "Remove the hook entries that run {} from {} ({error:#})",
                hook_command(paths),
                path.display()
            )),
        }
    }

    fn rule(&mut self, paths: &Paths) {
        let path = claude_md(paths);
        let removed = read_text(&path).and_then(|text| {
            let text = text.unwrap_or_default();
            match claude_md::remove_import(&text) {
                Some(new) => rewrite(&path, Some(&text), &new).map(|_| (true, new)),
                None => Ok((false, text)),
            }
        });
        match removed {
            Ok((removed, text)) => {
                if removed {
                    self.done
                        .push(format!("removed the rule import from {}", path.display()));
                }
                if claude_md::has_pasted_rule(&text) {
                    self.manual.push(format!(
                        "Remove the allot rule (the \"Shared Machine Resources\" \
                     section) from {}",
                        path.display()
                    ));
                }
            }
            Err(error) => self.manual.push(format!(
                "Remove the line @{} from {} ({error:#})",
                claude_md::FILE_NAME,
                path.display()
            )),
        }
        let rule = rule_file(paths);
        if let Err(error) = fs::remove_file(&rule)
            && error.kind() != io::ErrorKind::NotFound
        {
            self.manual
                .push(format!("Delete {} ({error})", rule.display()));
        }
    }
}

/// Removes what Claude Code and Task Scheduler have of the install from before the rename,
/// where it runs the old binaries: the MCP server, the hooks, the CLAUDE.md import and its
/// rule file, and the logon task. Prints what it removed and returns what is left to undo by
/// hand, for [`print_manual_steps`].
#[cfg(windows)]
pub fn unregister_legacy(paths: &Paths) -> Vec<String> {
    let mut done = Vec::new();
    let mut manual = Vec::new();
    let bin = legacy::bin_dir(paths);

    let path = claude_json(paths);
    let old_mcp = bin.join(legacy::MCP_EXE);
    if let Some(Some(config)) = read_json(&path)
        && config["mcpServers"][legacy::MCP_NAME]["command"]
            .as_str()
            .is_some_and(|command| same_path(command, &old_mcp))
    {
        let removed = match mcp::remove(legacy::MCP_NAME) {
            Ok(true) => Ok(true),
            Ok(false) => read_text(&path).and_then(|text| {
                let text = text.unwrap_or_default();
                match claude_json::remove_server(&text, legacy::MCP_NAME)? {
                    Some(new) => rewrite(&path, Some(&text), &new).map(|_| true),
                    None => Ok(false),
                }
            }),
            Err(error) => Err(error),
        };
        match removed {
            Ok(true) => done.push(format!("removed the MCP server \"{}\"", legacy::MCP_NAME)),
            Ok(false) => {}
            Err(error) => manual.push(format!(
                "claude mcp remove --scope user {} ({error:#})",
                legacy::MCP_NAME
            )),
        }
    }

    let path = settings_json(paths);
    let old_cli = bin.join(legacy::CLI_EXE);
    let removed = read_text(&path).and_then(|text| {
        let Some(text) = text else {
            return Ok(false);
        };
        let Some(new) = settings::remove_hooks(&text, &old_cli, &HOOKS)? else {
            return Ok(false);
        };
        rewrite(&path, Some(&text), &new).map(|_| true)
    });
    match removed {
        Ok(true) => done.push(format!(
            "removed the hooks that ran {} from {}",
            old_cli.display(),
            path.display()
        )),
        Ok(false) => {}
        Err(error) => manual.push(format!(
            "Remove the hook entries that run {} from {} ({error:#})",
            old_cli.display(),
            path.display()
        )),
    }

    let path = claude_md(paths);
    let removed = read_text(&path).and_then(|text| {
        let Some(text) = text else {
            return Ok(false);
        };
        match claude_md::remove_old_import(&text) {
            Some(new) => rewrite(&path, Some(&text), &new).map(|_| true),
            None => Ok(false),
        }
    });
    match removed {
        Ok(true) => done.push(format!(
            "removed the line @{} from {}",
            claude_md::OLD_FILE_NAME,
            path.display()
        )),
        Ok(false) => {}
        Err(error) => manual.push(format!(
            "Remove the line @{} from {} ({error:#})",
            claude_md::OLD_FILE_NAME,
            path.display()
        )),
    }
    let rule = claude_dir(paths).join(claude_md::OLD_FILE_NAME);
    match fs::remove_file(&rule) {
        Ok(()) => done.push(format!("removed {}", rule.display())),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => manual.push(format!("Delete {} ({error})", rule.display())),
    }

    if task::find(legacy::TASK_NAME).starts(&bin.join(legacy::DAEMON_EXE)) {
        delete_task(legacy::TASK_NAME, &mut done, &mut manual);
    }

    for line in &done {
        println!("{line}");
    }
    manual
}

#[cfg(windows)]
fn delete_task(name: &str, done: &mut Vec<String>, manual: &mut Vec<String>) {
    match task::delete(name) {
        Ok(()) => done.push(format!("removed the scheduled task \"{name}\"")),
        Err(error) => manual.push(format!("{} ({error:#})", task::manual_delete(name))),
    }
}

/// Prints the steps [`unregister`] left to do by hand, if any.
pub fn print_manual_steps(manual: &[String]) {
    if manual.is_empty() {
        return;
    }
    println!();
    println!("Remaining steps. Run them yourself:");
    for (number, step) in manual.iter().enumerate() {
        println!("{}. {step}", number + 1);
    }
}

/// The file's text, `None` when it does not exist.
fn read_text(path: &Path) -> anyhow::Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).with_context(|| format!("reading {}", path.display())),
    }
}

/// The parsed file, `Ok(None)` when it does not exist, and `None` when it cannot be read or
/// parsed.
fn read_json(path: &Path) -> Option<Option<Value>> {
    match fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(&text).ok().map(Some),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Some(None),
        Err(_) => None,
    }
}

/// Replaces the file at `path`, whose text was `old` (`None` when it did not exist), with `new`.
/// The old file is kept as `<name>.allot-backup`, whose path is returned. The new text goes to a
/// temporary file first, so a failed write leaves the old file whole.
fn rewrite(path: &Path, old: Option<&str>, new: &str) -> anyhow::Result<Option<PathBuf>> {
    let backup = match old {
        Some(_) => {
            let backup = sibling(path, "allot-backup");
            fs::copy(path, &backup).with_context(|| format!("backing up {}", path.display()))?;
            Some(backup)
        }
        None => None,
    };
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    }
    let old = old.map(str::as_bytes);
    let replaced = atomic_file::replace_if(path, new.as_bytes(), |current| current == old)
        .with_context(|| format!("replacing {}", path.display()))?;
    if !replaced {
        bail!(
            "{} changed while allot was updating it; nothing was written, run the command again",
            path.display()
        );
    }
    Ok(backup)
}

/// Writes `contents` to `path` unless it already holds them; returns whether it wrote.
fn write_if_changed(path: &Path, contents: &str) -> anyhow::Result<bool> {
    if read_text(path)?.as_deref() == Some(contents) {
        return Ok(false);
    }
    write_atomic(path, contents)?;
    Ok(true)
}

/// Writes `contents` to `path` at once, creating its folder: a reader never sees half of it,
/// and a failed write leaves the old file whole.
fn write_atomic(path: &Path, contents: &str) -> anyhow::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    }
    atomic_file::replace(path, contents.as_bytes())
        .with_context(|| format!("writing {}", path.display()))
}

/// `<name>.<extension>` beside `path`.
fn sibling(path: &Path, extension: &str) -> PathBuf {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    path.with_file_name(format!("{name}.{extension}"))
}

fn backup_note(backup: Option<PathBuf>) -> String {
    backup
        .map(|backup| format!("; the old file is {}", backup.display()))
        .unwrap_or_default()
}

/// The hook command: on Windows with forward slashes, the form Claude Code's settings examples
/// use; elsewhere as it is, since `\` is a file name character there.
fn hook_command(paths: &Paths) -> String {
    let exe = allot_exe(paths).to_string_lossy().into_owned();
    if cfg!(windows) {
        exe.replace('\\', "/")
    } else {
        exe
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::registered::hook_registered;

    fn paths() -> Paths {
        Paths::under(r"C:\Users\someone")
    }

    #[test]
    fn test_current_setup_of_an_install_with_nothing_registered_has_neither_choice() {
        let home = crate::test_support::TempDir::new();

        let setup = current_setup(&Paths::under(home.path()));

        assert_eq!(
            setup,
            Setup {
                claude: false,
                autostart: false
            }
        );
    }

    #[test]
    fn test_current_setup_keeps_claude_when_the_mcp_server_is_registered() {
        let home = crate::test_support::TempDir::new();
        let paths = Paths::under(home.path());
        let config = json!({
            "mcpServers": { "allot": { "command": allot_mcp_exe(&paths) } },
        });
        fs::write(claude_json(&paths), config.to_string()).unwrap();

        assert!(current_setup(&paths).claude);
    }

    /// A home whose settings.json is `settings`, and its paths.
    fn home_with_settings(settings: &Value) -> (crate::test_support::TempDir, Paths) {
        let home = crate::test_support::TempDir::new();
        let paths = Paths::under(home.path());
        fs::create_dir_all(claude_dir(&paths)).unwrap();
        fs::write(settings_json(&paths), settings.to_string()).unwrap();
        (home, paths)
    }

    fn allot_entry(paths: &Paths, args: &[&str], timeout: u64) -> Value {
        json!({ "hooks": [{
            "type": "command", "command": allot_exe(paths), "args": args, "timeout": timeout,
        }] })
    }

    fn plugin_settings(paths: &Paths) -> Value {
        json!({
            "enabledPlugins": { crate::plugin::ID: true },
            "pluginConfigs": { crate::plugin::ID: { "options": { "bin": paths.bin_dir() } } },
        })
    }

    #[test]
    fn test_end_signals_without_the_plugin_list_each_event_as_registered_or_missing() {
        let (_home, paths) = home_with_settings(&json!({}));
        let settings = json!({ "hooks": {
            "Stop": [allot_entry(&paths, &["hook", "prompt"], 10)],
            "Interrupt": [allot_entry(&paths, &["hook", "prompt"], 10)],
        } });
        fs::write(settings_json(&paths), settings.to_string()).unwrap();
        let version = Some(ClaudeVersion(2, 1, 353));

        let signals = end_signals_for(&paths, version).unwrap();

        assert_eq!(
            signals,
            [
                ("PostToolBatch", Signal::Missing),
                ("PermissionDenied", Signal::Missing),
                ("Stop", Signal::Registered),
                ("SubagentStop", Signal::Missing),
                ("Interrupt", Signal::Registered),
            ]
        );
    }

    #[test]
    fn test_end_signals_say_why_interrupt_is_left_out() {
        let (_home, paths) = home_with_settings(&json!({}));
        let interrupt = |version| {
            end_signals_for(&paths, version)
                .unwrap()
                .pop()
                .expect("Interrupt comes last")
        };

        assert_eq!(
            interrupt(Some(ClaudeVersion(2, 1, 335))),
            ("Interrupt", Signal::Missing)
        );
        let (_, old) = interrupt(Some(ClaudeVersion(2, 1, 331)));
        assert!(
            matches!(&old, Signal::LeftOut(why) if why.contains("2.1.331")),
            "{old:?}"
        );
        let (_, unknown) = interrupt(None);
        assert!(
            matches!(&unknown, Signal::LeftOut(why) if why.contains("could not be read")),
            "{unknown:?}"
        );
    }

    #[test]
    fn test_end_signals_flag_an_interrupt_entry_that_claude_code_does_not_know() {
        let (_home, paths) = home_with_settings(&json!({}));
        let settings =
            json!({ "hooks": { "Interrupt": [allot_entry(&paths, &["hook", "prompt"], 10)] } });
        fs::write(settings_json(&paths), settings.to_string()).unwrap();

        let signals = end_signals_for(&paths, Some(ClaudeVersion(2, 1, 331))).unwrap();

        assert_eq!(
            signals.last().unwrap(),
            &("Interrupt", Signal::TooOld(ClaudeVersion(2, 1, 331)))
        );
        // An unreadable version keeps what is there.
        let signals = end_signals_for(&paths, None).unwrap();
        assert_eq!(signals.last().unwrap(), &("Interrupt", Signal::Registered));
    }

    #[test]
    fn test_end_signals_with_the_plugin_leave_the_four_to_it_and_read_interrupt() {
        let (_home, paths) = home_with_settings(&json!({}));
        let mut settings = plugin_settings(&paths);
        fs::write(settings_json(&paths), settings.to_string()).unwrap();

        let signals = end_signals_for(&paths, Some(ClaudeVersion(2, 1, 353))).unwrap();

        assert!(
            signals[..4]
                .iter()
                .all(|(_, signal)| *signal == Signal::FromPlugin)
        );
        assert_eq!(signals[4], ("Interrupt", Signal::Missing));

        settings["hooks"] = json!({ "Interrupt": [allot_entry(&paths, &["hook", "prompt"], 10)] });
        fs::write(settings_json(&paths), settings.to_string()).unwrap();
        let signals = end_signals_for(&paths, Some(ClaudeVersion(2, 1, 353))).unwrap();
        assert_eq!(signals[4], ("Interrupt", Signal::Registered));
    }

    #[test]
    fn test_end_signals_and_pre_tool_hook_say_nothing_for_a_plugin_that_is_not_set_up() {
        let (_home, paths) = home_with_settings(&json!({
            "enabledPlugins": { crate::plugin::ID: false },
        }));
        assert_eq!(end_signals_for(&paths, None), None);
        assert_eq!(pre_tool_hook(&paths), None);
    }

    #[test]
    fn test_pre_tool_hook_reads_the_entry_or_what_the_plugin_ships() {
        let (_home, paths) = home_with_settings(&json!({}));
        assert_eq!(pre_tool_hook(&paths), Some(PreToolHook::Missing));

        let older =
            json!({ "hooks": { "PreToolUse": [allot_entry(&paths, &["hook", "pre-tool"], 10)] } });
        fs::write(settings_json(&paths), older.to_string()).unwrap();
        assert_eq!(
            pre_tool_hook(&paths),
            Some(PreToolHook::Entry(PreTool {
                timeout: 10,
                timeout_arg: None
            }))
        );

        let newer = json!({ "hooks": { "PreToolUse": [allot_entry(
            &paths, &["hook", "pre-tool", "--timeout", "330"], 330
        )] } });
        fs::write(settings_json(&paths), newer.to_string()).unwrap();
        assert_eq!(
            pre_tool_hook(&paths),
            Some(PreToolHook::Entry(PreTool {
                timeout: 330,
                timeout_arg: Some(330)
            }))
        );

        fs::write(settings_json(&paths), plugin_settings(&paths).to_string()).unwrap();
        assert_eq!(
            pre_tool_hook(&paths),
            Some(PreToolHook::Plugin(PreTool::shipped()))
        );
    }

    #[cfg(windows)]
    #[test]
    fn test_mcp_registered_matches_path_without_case_or_separator() {
        let config = json!({
            "mcpServers": {
                "allot": {
                    "type": "stdio",
                    "command": "c:/users/SOMEONE/.allot/bin/allot-mcp.exe",
                    "args": [],
                },
            },
        });
        assert!(mcp_registered(&config, &allot_mcp_exe(&paths())));
    }

    #[test]
    fn test_mcp_registered_other_path_or_project_scope_is_missing() {
        let elsewhere = json!({
            "mcpServers": { "allot": { "command": "E:/target/debug/allot-mcp.exe" } },
        });
        let project_only = json!({
            "projects": {
                "E:/repo": {
                    "mcpServers": {
                        "allot": {
                            "command": r"C:\Users\someone\.allot\bin\allot-mcp.exe",
                        },
                    },
                },
            },
        });
        for config in [elsewhere, project_only, json!({})] {
            assert!(
                !mcp_registered(&config, &allot_mcp_exe(&paths())),
                "{config}"
            );
        }
    }

    const PRE_TOOL: [&str; 2] = ["hook", "pre-tool"];
    const POST_TOOL: [&str; 2] = ["hook", "post-tool"];

    fn entry(event: &str, args: [&'static str; 2]) -> Value {
        let hook = HOOKS
            .iter()
            .find(|hook| hook.event == event)
            .expect("an event of the plugin");
        let hook = HookSpec { args, ..*hook };
        serde_json::from_str(&settings::hook_entry_text(&hook, &hook_command(&paths()))).unwrap()
    }

    #[test]
    fn test_hook_registered_finds_the_entry_beside_other_hooks() {
        let settings = json!({
            "hooks": {
                "PreToolUse": [
                    { "matcher": "Bash", "hooks": [{ "type": "command", "command": "rtk hook" }] },
                    entry("PreToolUse", PRE_TOOL),
                ],
            },
        });
        let exe = allot_exe(&paths());
        assert!(hook_registered(&settings, "PreToolUse", PRE_TOOL, &exe));
        assert!(!hook_registered(&settings, "PostToolUse", POST_TOOL, &exe));
    }

    #[test]
    fn test_hook_registered_needs_the_args_under_their_event() {
        let exe = allot_exe(&paths());
        let settings = json!({
            "hooks": {
                "PreToolUse": [{
                    "matcher": "Bash",
                    "hooks": [{ "command": hook_command(&paths()), "args": ["probe"] }],
                }],
                "PostToolUse": [entry("PostToolUse", PRE_TOOL)],
            },
        });
        assert!(!hook_registered(&settings, "PreToolUse", PRE_TOOL, &exe));
        assert!(!hook_registered(&settings, "PostToolUse", POST_TOOL, &exe));
        assert!(!hook_registered(
            &json!({ "hooks": {} }),
            "PreToolUse",
            PRE_TOOL,
            &exe
        ));
    }

    #[cfg(windows)]
    #[test]
    fn test_hook_entry_uses_forward_slashes_and_exec_form() {
        let entry = entry("PostToolUse", POST_TOOL);
        let hook = &entry["hooks"][0];
        assert_eq!(hook["command"], "C:/Users/someone/.allot/bin/allot.exe");
        assert_eq!(hook["args"], json!(["hook", "post-tool"]));
        assert_eq!(entry["matcher"], "Bash|PowerShell");
    }

    #[test]
    fn test_hooks_cover_both_post_tool_events_the_prompt_and_the_end_signals() {
        let events: Vec<_> = HOOKS
            .iter()
            .map(|hook| (hook.event, hook.args[1]))
            .collect();
        assert_eq!(
            events,
            [
                ("PreToolUse", "pre-tool"),
                ("PostToolUse", "post-tool"),
                ("PostToolUseFailure", "post-tool"),
                ("UserPromptSubmit", "prompt"),
                ("PostToolBatch", "prompt"),
                ("PermissionDenied", "prompt"),
                ("Stop", "prompt"),
                ("SubagentStop", "prompt"),
            ]
        );
    }

    #[test]
    fn test_missing_hooks_of_a_missing_file_is_every_hook() {
        let exe = allot_exe(&paths());
        assert_eq!(missing_hooks(None, &exe).unwrap(), *HOOKS);
        assert_eq!(missing_hooks(Some(""), &exe).unwrap(), *HOOKS);
        assert!(missing_hooks(Some("{"), &exe).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn test_hook_command_on_unix_keeps_backslashes() {
        let paths = Paths::under(r"/home/a\b");
        assert_eq!(hook_command(&paths), r"/home/a\b/.allot/bin/allot");
        let manual = manual_hooks(&paths, &HOOKS);
        assert!(
            manual
                .iter()
                .any(|line| line.contains(r#""/home/a\\b/.allot/bin/allot""#)),
            "{manual:?}"
        );
    }
}
