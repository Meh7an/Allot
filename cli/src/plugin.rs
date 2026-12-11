//! The Claude Code plugin in `cli/plugin/`, which the repository's marketplace lists. Its files
//! are the one source of the skill, the rule and the hook entries: the CLI embeds them for the
//! setup it writes when the plugin cannot be installed, and for `allot hook session-start`.

/// The `resource-guard` skill.
pub const SKILL: &str = include_str!("../plugin/skills/resource-guard/SKILL.md");
/// The rule: printed by the plugin's SessionStart hook, imported into CLAUDE.md otherwise.
pub const RULE: &str = include_str!("../plugin/claude-md-rule.md");
/// The plugin's hooks file.
pub const HOOKS: &str = include_str!("../plugin/hooks/hooks.json");
/// The program the plugin's hooks run, before Claude Code substitutes the `bin` option.
pub const HOOK_COMMAND: &str = "${user_config.bin}/allot";
/// The plugin's ID: the plugin `allot` from the marketplace `allot`.
pub const ID: &str = "allot@allot";
/// The marketplace's name.
pub const MARKETPLACE: &str = "allot";
/// The `userConfig` option that holds allot's bin folder.
pub const BIN_OPTION: &str = "bin";
