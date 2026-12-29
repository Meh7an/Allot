# Allot plugin for Claude Code

Allot lets the Claude Code sessions on one machine take turns with heavy jobs. Before a build, a
test suite or a training run, a session takes a lease from `allotd`, a small daemon on your
machine, and runs the command only once the lease is active. With the `hook.automatic_leases`
setting on, Allot's hook takes the lease itself for a command it recognizes and ends it with the
command. This plugin connects Claude Code to
an Allot you have installed. It carries no binaries of its own.

## What it adds

- The `resource-guard` skill, which tells Claude when and how to lease. It has Claude lease
  first, as always, and run recognized heavy commands with no lease of its own only when the MCP
  server's instructions say that automatic leases are on.
- The `allot` MCP server (`allot-mcp`), with the lease tools.
- Hooks for the Bash and PowerShell tools: `allot hook pre-tool` stops a heavy command that has no
  lease (or takes one, with automatic leases on), `allot hook post-tool` and `allot hook prompt`
  pass on notices, such as a job you stopped from the panel, and tell allotd when a command ended
  or never started.
- A SessionStart hook, `allot hook session-start`, which prints Allot's rule into the session.

Every hook and the MCP server run the programs in the folder the `bin` option names. They talk
only to `allotd` on `127.0.0.1`.

## Install

Install Allot 0.11.0 or newer first (see the
[main README](https://github.com/meh7an/allot#install)). With an older one the lease check is
skipped with a warning. Its `allot install` installs this plugin and sets `bin` for you. By hand:

```bash
claude plugin install allot@allot --marketplace meh7an/allot --config bin=$HOME/.allot/bin
```

On Windows, `bin` is `%USERPROFILE%\.allot\bin`. `allot uninstall` removes the plugin again.

## License

MIT OR Apache-2.0.
