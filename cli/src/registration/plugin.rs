//! Installs and removes the Claude Code plugin through Claude Code's own `claude plugin`
//! commands, and reads from `~/.claude/settings.json` whether it is enabled and pointed at this
//! install's bin folder.

use std::{env, ffi::OsString, path::Path};

use serde_json::Value;

use super::mcp::claude;
use crate::{
    plugin::{BIN_OPTION, ID, MARKETPLACE},
    registered::same_path,
};

/// Overrides where the marketplace comes from (any source `claude plugin marketplace add`
/// takes), for a trial of a plugin that is not on GitHub yet.
pub(super) const MARKETPLACE_VAR: &str = "ALLOT_PLUGIN_MARKETPLACE";
/// The repository whose `.claude-plugin/marketplace.json` lists the plugin.
const MARKETPLACE_SOURCE: &str = "meh7an/allot";

/// The plugin as the user's settings have it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum PluginState {
    /// Not installed at user scope.
    Missing,
    /// Installed and turned off.
    Disabled,
    /// Enabled, with its `bin` option unset or naming another folder (the value found).
    OtherBin(Option<String>),
    /// Enabled and running this install's binaries.
    Ready,
}

/// The plugin's state in the user's `settings.json`, for the bin folder `bin`.
pub(super) fn state(settings: &Value, bin: &Path) -> PluginState {
    match settings["enabledPlugins"][ID].as_bool() {
        None => PluginState::Missing,
        Some(false) => PluginState::Disabled,
        Some(true) => match settings["pluginConfigs"][ID]["options"][BIN_OPTION].as_str() {
            Some(found) if same_path(found, bin) => PluginState::Ready,
            found => PluginState::OtherBin(found.map(str::to_owned)),
        },
    }
}

/// The marketplace source: [`MARKETPLACE_VAR`] when set, the repository otherwise.
fn marketplace_source() -> OsString {
    env::var_os(MARKETPLACE_VAR).unwrap_or_else(|| MARKETPLACE_SOURCE.into())
}

/// The commands that install the plugin at user scope with its `bin` option set to `bin`, or
/// bring an installed copy up to date and point it at `bin`. Each succeeds when there is
/// nothing to do, so the whole list runs every time.
pub(super) fn install_commands(bin: &Path) -> Vec<(Vec<OsString>, Option<String>)> {
    let config = format!("{BIN_OPTION}={}", bin.display());
    let values = serde_json::json!({ BIN_OPTION: bin.display().to_string() }).to_string();
    let words = |words: &[&str]| words.iter().map(OsString::from).collect::<Vec<_>>();
    let mut add = words(&["plugin", "marketplace", "add"]);
    add.push(marketplace_source());
    vec![
        (add, None),
        (
            words(&[
                "plugin", "install", ID, "--scope", "user", "--config", &config,
            ]),
            None,
        ),
        // Sets the option on a copy that was installed before.
        (
            words(&["plugin", "configure", ID, "--values-stdin"]),
            Some(values),
        ),
        // `marketplace add` leaves a marketplace on disk as it is; this refreshes it.
        (words(&["plugin", "update", ID]), None),
    ]
}

/// Runs [`install_commands`]. Returns false when `claude` cannot be found.
///
/// # Errors
///
/// Fails at the first command that fails.
pub(super) fn install(bin: &Path) -> anyhow::Result<bool> {
    for (args, input) in install_commands(bin) {
        let args: Vec<_> = args.iter().map(OsString::as_os_str).collect();
        if !claude(&args, input.as_deref())? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Uninstalls the plugin and removes its marketplace. Returns false when `claude` cannot be
/// found.
///
/// # Errors
///
/// Fails when a command fails.
pub(super) fn uninstall() -> anyhow::Result<bool> {
    if !claude(
        &["plugin".as_ref(), "uninstall".as_ref(), ID.as_ref()],
        None,
    )? {
        return Ok(false);
    }
    claude(
        &[
            "plugin".as_ref(),
            "marketplace".as_ref(),
            "remove".as_ref(),
            MARKETPLACE.as_ref(),
        ],
        None,
    )
}

/// The commands [`install`] runs, as one line each for the user to run by hand.
pub(super) fn manual_install(bin: &Path) -> Vec<String> {
    install_commands(bin)
        .into_iter()
        .map(|(args, input)| {
            let line = args
                .iter()
                .map(|arg| quote(&arg.to_string_lossy()))
                .collect::<Vec<_>>()
                .join(" ");
            match input {
                Some(input) => format!("claude {line}   (stdin: {input})"),
                None => format!("claude {line}"),
            }
        })
        .collect()
}

/// `word`, in double quotes when it has a space.
fn quote(word: &str) -> String {
    if word.contains(' ') {
        format!("\"{word}\"")
    } else {
        word.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use serde_json::json;

    use super::*;

    fn bin() -> PathBuf {
        if cfg!(windows) {
            PathBuf::from(r"C:\Users\someone\.allot\bin")
        } else {
            PathBuf::from("/home/someone/.allot/bin")
        }
    }

    #[test]
    fn test_state_reads_enabled_plugins_and_the_bin_option() {
        let bin = bin();
        assert_eq!(state(&json!({}), &bin), PluginState::Missing);
        assert_eq!(
            state(&json!({ "enabledPlugins": { ID: false } }), &bin),
            PluginState::Disabled
        );
        assert_eq!(
            state(&json!({ "enabledPlugins": { ID: true } }), &bin),
            PluginState::OtherBin(None)
        );
        let ready = json!({
            "enabledPlugins": { ID: true },
            "pluginConfigs": { ID: { "options": { "bin": bin } } },
        });
        assert_eq!(state(&ready, &bin), PluginState::Ready);
        let other = json!({
            "enabledPlugins": { ID: true },
            "pluginConfigs": { ID: { "options": { "bin": "/elsewhere" } } },
        });
        assert_eq!(
            state(&other, &bin),
            PluginState::OtherBin(Some("/elsewhere".to_owned()))
        );
    }

    #[test]
    fn test_install_commands_add_install_configure_and_update() {
        let commands = install_commands(&bin());
        let lines: Vec<String> = commands
            .iter()
            .map(|(args, _)| {
                args.iter()
                    .map(|arg| arg.to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .collect();
        let bin = bin().display().to_string();
        assert!(lines[0].starts_with("plugin marketplace add "), "{lines:?}");
        assert_eq!(
            lines[1],
            format!("plugin install allot@allot --scope user --config bin={bin}")
        );
        assert_eq!(lines[2], "plugin configure allot@allot --values-stdin");
        assert_eq!(lines[3], "plugin update allot@allot");
        let values: Value = serde_json::from_str(commands[2].1.as_deref().unwrap()).unwrap();
        assert_eq!(values, json!({ "bin": bin }));
    }

    #[test]
    fn test_manual_install_quotes_a_folder_with_a_space() {
        let manual = manual_install(Path::new("/home/some one/.allot/bin"));
        assert!(
            manual[1].contains("\"bin=/home/some one/.allot/bin\""),
            "{manual:?}"
        );
    }
}
