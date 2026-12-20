//! Whether Claude Code's own configuration runs this install: the MCP server in
//! `~/.claude.json` and the hooks in `~/.claude/settings.json`. Paths in those files are
//! compared the way the OS compares them.

use std::{fmt, marker::PhantomData, path::Path, sync::LazyLock};

use allot_shared::platform::{PATH_STYLE, PathStyle};
use anyhow::Context;
use serde::{
    Deserialize, Deserializer,
    de::{MapAccess, Visitor},
};
use serde_json::Value;

use crate::plugin;

/// The name the MCP server is registered under.
pub const MCP_NAME: &str = "allot";

/// The event the plugin prints the rule from. The setup without the plugin imports the rule
/// into CLAUDE.md instead, so it leaves this hook out.
const SESSION_START: &str = "SessionStart";

/// A hook entry `settings.json` needs: the event, the tools it matches, the `allot` arguments
/// it runs, its timeout in seconds and the text Claude Code shows while it runs.
///
/// `args` (`hook`, and the event's name) says which hook an entry is. `extra_args` follow them
/// and tell the hook how it was registered: an entry an older allot wrote has none, and still
/// counts as this hook.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HookSpec {
    pub event: &'static str,
    pub matcher: Option<&'static str>,
    pub args: [&'static str; 2],
    pub extra_args: &'static [&'static str],
    pub timeout: u64,
    pub status_message: Option<&'static str>,
}

/// Every hook entry of the setup without the plugin, in the plugin's order: the lease check
/// before a call, the notices after one, and the notices before a turn.
pub static HOOKS: LazyLock<Vec<HookSpec>> = LazyLock::new(|| {
    plugin_hooks(plugin::HOOKS)
        .expect("a test checks cli/plugin/hooks/hooks.json")
        .into_iter()
        .filter(|hook| hook.event != SESSION_START)
        .collect()
});

/// The plugin's hooks file, in its shape.
#[derive(Deserialize)]
struct HooksFile<'a> {
    #[serde(borrow, deserialize_with = "in_file_order")]
    hooks: Vec<(&'a str, Vec<HookGroup<'a>>)>,
}

#[derive(Deserialize)]
struct HookGroup<'a> {
    #[serde(borrow)]
    matcher: Option<&'a str>,
    #[serde(borrow)]
    hooks: Vec<Handler<'a>>,
}

#[derive(Deserialize)]
struct Handler<'a> {
    #[serde(borrow)]
    command: &'a str,
    #[serde(borrow)]
    args: Vec<&'a str>,
    timeout: u64,
    #[serde(borrow, default, rename = "statusMessage")]
    status_message: Option<&'a str>,
}

/// Every hook of a hooks file in the file's order, each checked to run the plugin's command.
fn plugin_hooks(text: &'static str) -> anyhow::Result<Vec<HookSpec>> {
    let file: HooksFile<'static> = serde_json::from_str(text).context("parsing hooks.json")?;
    let mut hooks = Vec::new();
    for (event, groups) in file.hooks {
        for group in groups {
            for handler in group.hooks {
                anyhow::ensure!(
                    handler.command == plugin::HOOK_COMMAND,
                    "the {event} hook runs {}, not {}",
                    handler.command,
                    plugin::HOOK_COMMAND
                );
                let [hook, name, extra @ ..] = handler.args.as_slice() else {
                    anyhow::bail!("the {event} hook needs `hook` and its name as arguments");
                };
                // Built once for the process, from a file compiled into it.
                let extra_args: &'static [&'static str] = Box::leak(extra.into());
                hooks.push(HookSpec {
                    event,
                    matcher: group.matcher,
                    args: [hook, name],
                    extra_args,
                    timeout: handler.timeout,
                    status_message: handler.status_message,
                });
            }
        }
    }
    Ok(hooks)
}

/// A JSON object as its entries in file order (a map type would sort them).
fn in_file_order<'de, D, V>(deserializer: D) -> Result<Vec<(&'de str, V)>, D::Error>
where
    D: Deserializer<'de>,
    V: Deserialize<'de>,
{
    struct Entries<V>(PhantomData<V>);

    impl<'de, V: Deserialize<'de>> Visitor<'de> for Entries<V> {
        type Value = Vec<(&'de str, V)>;

        fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
            formatter.write_str("an object")
        }

        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut entries = Vec::new();
            while let Some(entry) = map.next_entry()? {
                entries.push(entry);
            }
            Ok(entries)
        }
    }

    deserializer.deserialize_map(Entries(PhantomData))
}

/// Whether `~/.claude.json` registers the MCP server, at user scope, to run `exe`.
pub fn mcp_registered(config: &Value, exe: &Path) -> bool {
    config["mcpServers"][MCP_NAME]["command"]
        .as_str()
        .is_some_and(|command| same_path(command, exe))
}

/// Whether `settings.json` has an `event` hook that runs `exe` with `args`.
pub fn hook_registered(settings: &Value, event: &str, args: [&str; 2], exe: &Path) -> bool {
    let Some(entries) = settings["hooks"][event].as_array() else {
        return false;
    };
    entries
        .iter()
        .filter_map(|entry| entry["hooks"].as_array())
        .flatten()
        .any(|hook| is_allot_hook(hook, exe, args))
}

/// Whether one hook of an entry runs `exe` with `args` first. Arguments after them are how a newer
/// allot registered the hook, and do not make it another hook.
pub fn is_allot_hook(hook: &Value, exe: &Path, args: [&str; 2]) -> bool {
    hook["command"]
        .as_str()
        .is_some_and(|command| same_path(command, exe))
        && hook["args"].as_array().is_some_and(|found| {
            found.iter().map(Value::as_str).take(2).eq(args.map(Some)) && found.len() >= 2
        })
}

/// The hook entries `settings` (the file's text, `None` when it does not exist) lacks, in
/// [`HOOKS`] order.
///
/// # Errors
///
/// Fails when the text is not JSON.
pub fn missing_hooks(settings: Option<&str>, exe: &Path) -> anyhow::Result<Vec<HookSpec>> {
    let settings: Value = match settings {
        Some(text) if !text.trim().is_empty() => {
            serde_json::from_str(text).context("the file is not valid JSON")?
        }
        _ => Value::Null,
    };
    Ok(HOOKS
        .iter()
        .filter(|hook| !hook_registered(&settings, hook.event, hook.args, exe))
        .copied()
        .collect())
}

/// Whether the path in `text`, quoted or not, names `path` on this OS.
pub fn same_path(text: &str, path: &Path) -> bool {
    same_path_in(PATH_STYLE, text, &path.to_string_lossy())
}

/// Windows ignores case and takes either separator, macOS ignores case, and Linux compares
/// paths as they are spelled.
fn same_path_in(style: PathStyle, text: &str, path: &str) -> bool {
    let normalize = |text: &str| {
        let text = text.trim_matches('"');
        match style {
            PathStyle::Windows => text.replace('/', "\\").to_lowercase(),
            PathStyle::Macos => text.to_lowercase(),
            PathStyle::Linux => text.to_owned(),
        }
    };
    normalize(text) == normalize(path)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use allot_shared::platform::{CLI_EXE, MCP_EXE};
    use serde_json::json;

    use super::*;

    fn bin() -> PathBuf {
        let home = if cfg!(windows) {
            r"C:\Users\someone"
        } else {
            "/home/someone"
        };
        PathBuf::from(home).join(".allot").join("bin")
    }

    #[test]
    fn test_same_path_in_windows_ignores_case_and_separator() {
        let path = r"C:\Users\someone\.allot\bin\allot.exe";
        assert!(same_path_in(
            PathStyle::Windows,
            "\"c:/users/SOMEONE/.allot/bin/allot.exe\"",
            path
        ));
        assert!(!same_path_in(
            PathStyle::Windows,
            r"C:\other\allot.exe",
            path
        ));
    }

    #[test]
    fn test_same_path_in_macos_ignores_case_only() {
        let path = "/Users/someone/.allot/bin/allot";
        assert!(same_path_in(
            PathStyle::Macos,
            "/users/SOMEONE/.allot/bin/allot",
            path
        ));
        assert!(!same_path_in(
            PathStyle::Macos,
            r"\Users\someone\.allot\bin\allot",
            path
        ));
    }

    #[test]
    fn test_same_path_in_linux_is_case_sensitive() {
        let path = "/home/someone/.allot/bin/allot";
        assert!(same_path_in(
            PathStyle::Linux,
            "\"/home/someone/.allot/bin/allot\"",
            path
        ));
        assert!(!same_path_in(
            PathStyle::Linux,
            "/home/Someone/.allot/bin/allot",
            path
        ));
        assert!(!same_path_in(
            PathStyle::Linux,
            r"\home\someone\.allot\bin\allot",
            path
        ));
    }

    #[test]
    fn test_mcp_registered_finds_this_install_at_user_scope() {
        let exe = bin().join(MCP_EXE);
        let user = json!({ "mcpServers": { "allot": { "command": exe } } });
        let project_only = json!({
            "projects": { "/repo": { "mcpServers": { "allot": { "command": exe } } } },
        });
        assert!(mcp_registered(&user, &exe));
        assert!(!mcp_registered(&project_only, &exe));
        assert!(!mcp_registered(&user, &bin().join("other")));
    }

    #[test]
    fn test_missing_hooks_lists_the_events_without_this_install() {
        let exe = bin().join(CLI_EXE);
        let settings = json!({
            "hooks": {
                "PreToolUse": [{
                    "matcher": "Bash|PowerShell",
                    "hooks": [{ "type": "command", "command": exe, "args": ["hook", "pre-tool"] }],
                }],
                "PostToolUse": [{
                    "hooks": [{ "command": "/elsewhere/allot", "args": ["hook", "post-tool"] }],
                }],
            },
        });
        let missing = missing_hooks(Some(&settings.to_string()), &exe).unwrap();
        assert_eq!(missing, HOOKS[1..]);
        assert_eq!(missing_hooks(None, &exe).unwrap(), *HOOKS);
        assert!(missing_hooks(Some("{"), &exe).is_err());
    }

    #[test]
    fn test_plugin_hooks_file_parses_in_order_and_runs_the_plugin_command() {
        let events: Vec<_> = plugin_hooks(plugin::HOOKS)
            .unwrap()
            .iter()
            .map(|hook| (hook.event, hook.matcher, hook.args[1]))
            .collect();
        let tools = Some("Bash|PowerShell");
        assert_eq!(
            events,
            [
                ("SessionStart", None, "session-start"),
                ("PreToolUse", tools, "pre-tool"),
                ("PostToolUse", tools, "post-tool"),
                ("PostToolUseFailure", tools, "post-tool"),
                ("UserPromptSubmit", None, "prompt"),
                ("PostToolBatch", None, "prompt"),
                ("PermissionDenied", tools, "prompt"),
                ("Stop", None, "prompt"),
                ("SubagentStop", None, "prompt"),
            ]
        );
    }

    #[test]
    fn test_the_end_signal_events_run_only_what_a_released_allot_ignores() {
        // A plugin install takes this file from main next to a released `allot`, which warns on
        // every event whose subcommand or argument it does not know. Released builds answer
        // `hook prompt` with nothing for any event but UserPromptSubmit (the v0.10.0 and
        // v0.11.0-beta.1 source says so), so the end signals must stay under it, with no
        // extra argument, until a release knows `hook` subcommands of their own.
        let signals = ["PostToolBatch", "PermissionDenied", "Stop", "SubagentStop"];
        for event in signals {
            let hook = HOOKS.iter().find(|hook| hook.event == event).unwrap();
            assert_eq!(hook.args, ["hook", "prompt"], "{event}");
            assert!(hook.extra_args.is_empty(), "{event}");
            assert_eq!(hook.timeout, 10, "{event}");
        }
    }

    #[test]
    fn test_interrupt_is_not_registered_for_a_claude_code_that_may_not_know_it() {
        // Claude Code has the event since 2.1.335, and 2.1.331 and older open a dialog at start
        // over a settings file that names an event they do not know. The hook answers it, but the
        // file cannot ask for a version, so it must not name the event.
        let hooks = plugin_hooks(plugin::HOOKS).unwrap();
        assert!(hooks.iter().all(|hook| hook.event != "Interrupt"));
    }

    #[test]
    fn test_pre_tool_passes_no_timeout_until_released_allots_know_it() {
        // A plugin install takes this file from main next to a released `allot`. 0.11.0-beta.1 and
        // older refuse `--timeout` and then skip every lease check, so the file must not pass it
        // before a release that knows it is out. Until then the hook assumes 10 s.
        let pre_tool = HOOKS
            .iter()
            .find(|hook| hook.event == "PreToolUse")
            .unwrap();
        assert_eq!(pre_tool.args, ["hook", "pre-tool"]);
        assert_eq!(pre_tool.timeout, 330);
        assert!(pre_tool.extra_args.is_empty());
        assert_eq!(
            pre_tool.status_message,
            Some("Allot: checking this command (may wait for room)")
        );
        for hook in HOOKS.iter().filter(|hook| hook.event != "PreToolUse") {
            assert!(hook.extra_args.is_empty(), "{}", hook.event);
            assert_eq!(hook.timeout, 10, "{}", hook.event);
            assert_eq!(hook.status_message, None, "{}", hook.event);
        }
    }

    #[test]
    fn test_an_entry_an_older_allot_wrote_still_counts_as_registered() {
        let exe = bin().join(CLI_EXE);
        let settings = json!({
            "hooks": { "PreToolUse": [{
                "matcher": "Bash|PowerShell",
                "hooks": [{
                    "type": "command", "command": exe,
                    "args": ["hook", "pre-tool"], "timeout": 10,
                }],
            }] },
        });
        assert!(hook_registered(
            &settings,
            "PreToolUse",
            ["hook", "pre-tool"],
            &exe
        ));
        let missing = missing_hooks(Some(&settings.to_string()), &exe).unwrap();
        assert!(missing.iter().all(|hook| hook.event != "PreToolUse"));
        // The same with the arguments a newer allot adds.
        let newer = json!({
            "hooks": { "PreToolUse": [{
                "hooks": [{ "command": exe, "args": ["hook", "pre-tool", "--timeout", "330"] }],
            }] },
        });
        assert!(hook_registered(
            &newer,
            "PreToolUse",
            ["hook", "pre-tool"],
            &exe
        ));
        // Another hook, and the hook command alone, are not it.
        let other = json!({
            "hooks": { "PreToolUse": [{ "hooks": [{ "command": exe, "args": ["hook"] }] }] },
        });
        assert!(!hook_registered(
            &other,
            "PreToolUse",
            ["hook", "pre-tool"],
            &exe
        ));
    }

    #[test]
    fn test_setup_without_the_plugin_leaves_out_session_start() {
        assert_eq!(HOOKS.len(), 8);
        assert!(HOOKS.iter().all(|hook| hook.event != SESSION_START));
    }

    #[test]
    fn test_plugin_hooks_refuses_another_command() {
        let text = r#"{ "hooks": { "PreToolUse": [ { "hooks": [
            { "type": "command", "command": "/usr/bin/allot", "args": ["hook", "pre-tool"],
              "timeout": 10 } ] } ] } }"#;
        assert!(plugin_hooks(text).is_err());
    }

    #[test]
    fn test_plugin_hooks_refuses_a_hook_without_its_name() {
        let text = format!(
            r#"{{ "hooks": {{ "PreToolUse": [ {{ "hooks": [
            {{ "type": "command", "command": "{}", "args": ["hook"], "timeout": 10 }} ] }} ] }} }}"#,
            plugin::HOOK_COMMAND
        );
        assert!(plugin_hooks(Box::leak(text.into_boxed_str())).is_err());
    }
}
