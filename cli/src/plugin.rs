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

#[cfg(test)]
mod tests {
    use super::*;

    /// `text` on one line, so a phrase wrapped in the file still matches.
    fn flat(text: &str) -> String {
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn test_rule_and_skill_say_when_a_recognised_command_needs_no_lease() {
        // The MCP server's instructions say "Automatic leases are on" only while the setting is on
        // (a test in mcp/src/server.rs holds those words); the rule and the skill key on them.
        // Without them Claude leases first, as an Allot without the feature needs.
        let (rule, skill) = (flat(RULE), flat(SKILL));
        assert!(
            rule.contains("MCP instructions say automatic leases are on"),
            "{rule}"
        );
        assert!(skill.contains("MCP instructions say \"Automatic leases are on\""));
        for text in [rule, skill] {
            for needle in ["benchmark", "custom size", "preset", "pin", "`lease_id`"] {
                assert!(text.contains(needle), "{needle}");
            }
            assert!(text.contains("do not call `release_lease`"), "{text}");
            assert!(text.contains("the same command again"), "{text}");
        }
    }

    #[test]
    fn test_skill_keeps_the_memory_resize_sections() {
        for heading in [
            "### Starting with fewer cores or less RAM",
            "## When Allot resizes a running lease",
            "**`pin`** is the user's setting",
        ] {
            assert!(SKILL.contains(heading), "{heading}");
        }
    }
}
