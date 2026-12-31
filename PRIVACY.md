# Privacy policy

Effective: 31 December 2026. This covers Allot 0.11.1: the `allot` command, the `allotd` service, the
`allot-mcp` server, the Claude Code plugin, and the Windows, macOS, GNOME and KDE panels.

## In short

- Allot runs on your computer. It has no accounts, no ads and no analytics of its own, and its
  developer receives none of the data described here.
- It keeps a local history of the commands it coordinates. That history can contain whatever is on
  a command line, so keep passwords and keys off command lines.
- The service contacts one website by itself: github.com, once a day, to see whether a newer
  release exists. You can turn that off.
- What Allot tells a Claude Code session becomes part of that session, which Claude Code sends to
  the AI provider you use with it.

## What Allot stores on your computer

Everything is in `.allot` in your home folder (`%USERPROFILE%\.allot` on Windows), unless stated
otherwise.

| What | Contents | Kept |
| --- | --- | --- |
| `allot.db` | For each job: its command (up to 512 characters), working folder, Claude Code session ID, tool call and process IDs, times, and CPU, memory and GPU use. For heavy work outside a job: the name and path of the busiest process | Jobs' reservations: 30 days after they end. Run history: 90 days, but the newest 20 runs of each job stay longer, up to 5,000 runs in all |
| `logs` | What the service and the panels did, including commands (up to 512 characters), folders of Allot's own files, session IDs and errors | By size, not age: the service's log keeps up to five files of 10 MB |
| `config.toml`, `tray.json` | Your settings. A job whose size you pin is saved with its command and folder | Until you change or delete them |
| `token` | A random key that lets Allot's own programs talk to the service | Until you delete it |
| `update-check.json`, `update-install.json`, `updates` | The result of the last update check and the last update, and downloaded updates | Replaced by the next check or update; downloads are deleted after a good update |

Allot measures the load of the whole computer and reads the names, paths and start times of running
processes to do so. Desktop notifications can show a job's command; your system may keep them in
its notification history.

When you let Allot set up Claude Code, it can add its entries to Claude Code's configuration files
(`.claude.json`, and `settings.json` and `CLAUDE.md` in the `.claude` folder). It keeps a full copy
of a file it edits beside it, named `<name>.allot-backup`, which holds whatever the original held,
keys included. The macOS app downloads its updates to your Caches folder.

Allot does not encrypt these files. On macOS and Linux only your user account can open the `.allot`
folder; on Windows it has the protection of your user profile. Other programs running as you can
read them.

## What Allot reads from Claude Code

Claude Code hands Allot's hooks a message when you send a prompt, when it runs a Bash or PowerShell
command, and when a turn ends. The message can include your prompt and a command's output. Allot
uses only the session ID, the command, the working folder, and the IDs of tool calls, subagents and
background tasks. It does not store or pass on your prompts, Claude's replies or the output of
commands.

## What leaves your computer

**GitHub.** These requests go to github.com and the GitHub servers it redirects to. Like any web
request, they show GitHub your IP address.

- The daily update check asks for Allot's latest release (or, with beta releases on, for the list
  of releases from api.github.com). It sends Allot's version and nothing about you, your computer's
  contents or your jobs.
- An update you start downloads the release files.
- Setting up Claude Code asks Claude Code to install Allot's plugin, which it fetches from GitHub.

GitHub handles these requests under the
[GitHub Privacy Statement](https://docs.github.com/site-policy/privacy-policies/github-general-privacy-statement).
The developer sees only download counts there.

**Your AI provider, through Claude Code.** Allot answers Claude Code on your computer and does not
contact an AI provider itself. Its answers can include machine load, GPU names, session IDs, the
name of a busy process, and the commands and folders of jobs, including those of your other Claude
Code sessions when a session asks for all of them. Claude Code sends its conversation to the
provider you set it up with, such as Anthropic, under your agreement with that provider.

**Microsoft, on Windows.** The tray app contains Microsoft's Windows App SDK, which can record
diagnostic events of its own, such as that an app showed a notification. Allot does not use or
receive them. See the [Microsoft Privacy Statement](https://privacy.microsoft.com) and Windows
Settings > Privacy & security > Diagnostics & feedback.

Allot sends your data to no one else, and does not sell or share it.

## Passwords and keys

Allot asks for no account, password or API key. When it edits Claude Code's configuration files it
reads them whole, but uses only its own entries and sends nothing from them anywhere. The service
accepts connections only from your own computer (127.0.0.1) and requires the key in `token`; that
key is never sent over the network. On Linux, the desktop panels can also reach the service over
your login session's D-Bus. Allot does not look for or remove secrets in commands: a password typed
on a command line is stored and shown like the rest of it.

## Your choices

- **Update check:** turn off "Check for a newer release once a day" in the panel's Settings, or set
  `check = false` under `[update]` in `config.toml`. The service then never contacts GitHub.
  `allot update` still does when you run it.
- **Claude Code:** clear "Set up Claude Code" in the Windows setup, or run
  `allot install --no-claude`. To stop it later, disable or uninstall the plugin in Claude Code.
- **How long history is kept:** change the values under `[retention]` in `config.toml`.
- **Delete the history:** stop the service with `allot daemon stop`, then delete `allot.db`,
  `allot.db-wal` and `allot.db-shm`, and the `logs` folder.
- **Delete everything:** answer Yes when the Windows uninstaller asks about your data, or run
  `allot uninstall --purge`. A silent uninstall, including one that a package manager runs
  silently, keeps the data; delete the `.allot` folder yourself. The `.allot-backup` copies of
  Claude Code's files stay until you delete them.

The developer holds no copy of this data, so there is nothing to request or delete on their side.

## Changes and contact

Changes to this policy are published on this page, and its history is public in the repository.
Questions: open an issue at [github.com/meh7an/allot/issues](https://github.com/meh7an/allot/issues).
Issues are public, so leave private details out.
