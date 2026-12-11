# Allot plugin for Claude Code

Allot lets the Claude Code sessions on one machine take turns with heavy jobs. Before a build, a
test suite or a training run, a session takes a lease from `allotd`, a small daemon on your
machine, and runs the command only once the lease is active. This plugin connects Claude Code to
an Allot you have installed. It carries no binaries of its own.

## What it adds

- The `resource-guard` skill, which tells Claude when and how to lease.
- The `allot` MCP server (`allot-mcp`), with the lease tools.
- Hooks for the Bash and PowerShell tools: `allot hook pre-tool` stops a heavy command that has no
  lease, `allot hook post-tool` and `allot hook prompt` pass on notices, such as a job you stopped
  from the panel.
- A SessionStart hook, `allot hook session-start`, which prints Allot's rule into the session.

Every hook and the MCP server run the programs in the folder the `bin` option names. They talk
only to `allotd` on `127.0.0.1`.

## Install

Install Allot first (see the [main README](https://github.com/meh7an/allot#install)). Its
`allot install` installs this plugin and sets `bin` for you. By hand:

```bash
claude plugin install allot@allot --marketplace meh7an/allot --config bin=$HOME/.allot/bin
```

On Windows, `bin` is `%USERPROFILE%\.allot\bin`. `allot uninstall` removes the plugin again.

## License

MIT OR Apache-2.0.
