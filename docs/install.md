# Installing Allot

Every way to install, update, and remove Allot. The [README](../README.md) has the short version.

- [The install script](#the-install-script)
- [npm](#npm)
- [Windows](#windows)
- [Linux](#linux)
- [macOS](#macos)
- [Updating](#updating)
- [Uninstall](#uninstall)

## The install script

One line on each OS. It downloads the release package for your machine, checks it against the
`.sha256` published beside it, and runs `allot install` from it, which does everything listed
under your OS below. The package is downloaded to a temporary folder, deleted afterwards.

```bash
curl -fsSL https://raw.githubusercontent.com/meh7an/allot/main/install.sh | sh
```

```powershell
irm https://raw.githubusercontent.com/meh7an/allot/main/install.ps1 | iex
```

On Windows the script runs `allot-<version>-setup.exe` silently, so Allot is in Apps & features
for uninstalling; on Linux and macOS it runs the tarball's `allot install`. It stops with a message,
before downloading anything, on a platform there is no package for: an Intel Mac, macOS before 14,
Linux other than x86_64 or aarch64, a Linux without glibc 2.35 or newer (such as Alpine's musl),
and Windows on ARM.

The latest release is the default. To pin one (0.3.0 or later), and to pass options:

```bash
curl -fsSL https://raw.githubusercontent.com/meh7an/allot/main/install.sh | sh -s -- --version 0.3.0 --no-claude
```

```powershell
$env:ALLOT_VERSION = '0.3.0'; irm https://raw.githubusercontent.com/meh7an/allot/main/install.ps1 | iex
& ([scriptblock]::Create((irm https://raw.githubusercontent.com/meh7an/allot/main/install.ps1))) -Version 0.3.0 -NoClaude
```

`install.sh` passes every option other than `--version` to `allot install`, such as `--no-claude`
and `--no-autostart`. `install.ps1` takes `-Version`, `-NoClaude` (leave Claude Code alone) and
`-NoLaunchAtLogon` (do not start the tray app at sign-in), the two choices the setup offers; a
later run without them keeps the choices of the last install. `ALLOT_DOWNLOAD_BASE` replaces
`https://github.com/meh7an/allot/releases` for both, for a mirror.

Neither script changes your shell profile. `allot install` links `allot` into `~/.local/bin`
when that folder exists, the Windows setup after 0.3.0 puts `%USERPROFILE%\.allot\bin` on your
user `PATH`, and the scripts say what to add when `allot` would not be found.

## npm

Allot is on npm as `@meh7an/allot`, for any machine the install script supports. npm installs
only the binaries for your machine, from one of its four platform packages, and runs nothing at
install time. Then `allot install` sets up the rest, as under your OS below:

```bash
npm install -g @meh7an/allot
allot install
```

npm's `allot` is a small Node launcher that runs the binary from the package, so it also works
with pnpm, yarn, bun and `--ignore-scripts`. The binary is left out with `--omit=optional`, and
on a Linux without glibc. allotd and Claude Code run the copy in `~/.allot/bin`, which
`allot install` writes; until it matches the npm package, `allot` prints a reminder in a
terminal. `allot doctor` counts the launcher as a good `allot` on `PATH`.

## cargo

With a Rust toolchain, `allot`, `allotd` and `allot-mcp` come from crates.io as three crates.
`allot install` needs all three side by side, then sets up the rest as under your OS below:

```bash
cargo install --locked allot-cli allotd allot-mcp
allot install
```

`cargo binstall allot-cli allotd allot-mcp` fetches the same binaries from the GitHub release
instead of compiling them. Neither route brings the Windows tray app, so `allot install` skips
it there; use the setup below for the tray.

allotd and Claude Code run the copies in `~/.allot/bin`, so run `allot install` again after each
cargo upgrade. `allot doctor` counts an identical copy on `PATH` as good and warns about one that
differs.

## Windows

Needs Windows 10 or 11 (x64) and Claude Code. No admin rights: everything is installed for
your user only.

1. Run the [install script](#the-install-script), or download `allot-<version>-setup.exe` from the
   [latest release](https://github.com/meh7an/allot/releases/latest) and run
   it. Close the Claude sessions you have open first if you can: the setup edits their
   settings and CLAUDE.md. The setup is not code-signed, so SmartScreen may ask you to confirm
   (More info, Run anyway).
2. Keep both choices on the Select Additional Tasks page, unless you want to set up Claude
   Code yourself or start the tray app by hand.
3. Start a new Claude session (sessions load MCP servers and CLAUDE.md only when they start).

The setup:

- puts `allot.exe`, `allotd.exe`, and `allot-mcp.exe` in `%USERPROFILE%\.allot\bin`,
  restarts allotd on them when it is running, and registers the `allot` scheduled task
  that starts allotd when you sign in (no time limit, also on battery, at normal priority:
  Task Scheduler's default priority is below normal, where allotd gets no CPU time while other
  work keeps every core busy, and stops answering). A task from an earlier install that starts
  allotd at another priority is registered again at normal priority;
- puts the tray app in `bin\tray`, starts it, sets its Launch at logon, and adds it to the
  Start menu;
- installs the [Claude Code plugin](#the-claude-code-plugin) `allot@allot` at user scope with
  `claude plugin`, or updates it, with its `bin` option set to `%USERPROFILE%\.allot\bin`. It
  brings the `resource-guard` skill, the MCP server, the hooks, and the rule. The hooks, MCP
  server, skill copy and CLAUDE.md import that earlier installs wrote are removed;
- where `claude plugin` is missing or fails (no `claude` on `PATH`, or one too old), writes that
  setup instead: copies the skill to `~/.claude/skills/resource-guard/`, registers the MCP
  server at user scope (with `claude mcp add`, or in `~/.claude.json` directly), adds the
  PreToolUse, PostToolUse, PostToolUseFailure, UserPromptSubmit, PostToolBatch,
  PermissionDenied, Stop, and SubagentStop hooks (and Interrupt, when `claude --version` is
  2.1.335 or newer) to `~/.claude/settings.json`, and writes the rule to `~/.claude/allot.md`, imported into
  `~/.claude/CLAUDE.md` with the line `@allot.md` (a copy of the rule pasted by hand before is
  replaced by that line);
- puts `%USERPROFILE%\.allot\bin` on your user `PATH` (setups after 0.3.0), so `allot` runs in
  any terminal opened afterwards; uninstalling takes it off again;
- adds Allot to Apps & features, for uninstalling.

A file is only rewritten when something in it changes, and the old one is kept beside it as
`<name>.allot-backup`. What the setup did is in `%LOCALAPPDATA%\Programs\Allot\install.log`.

Check it with:

```powershell
~\.allot\bin\allot.exe status
~\.allot\bin\allot.exe doctor
```

The 0.3.0 setup leaves `PATH` alone: to type `allot` anywhere with it, add
`%USERPROFILE%\.allot\bin` to your user `PATH` (optional).

### Without the setup

The release also has `allot-<version>-x86_64-pc-windows-msvc.zip`. Extract it and
run `allot.exe install` from that folder: it does everything the setup does except the Start
menu and Apps & features entries, and prints `[done]` for each step, or `[todo]` with what to
do by hand when a step could not be done. `allot install --help` lists its options
(`--no-claude`, `--no-logon-task`, `--launch-at-logon on|off`).

### From source

You need Rust (stable, MSVC toolchain, 1.99 or newer), and for the tray app the .NET 10 SDK and
Visual Studio's C++ build tools (the Native AOT linker). Inside a Claude session each build is a
`cpu_heavy` lease like any other.

```powershell
cargo build --release
dotnet publish tray\src\Allot.Tray -c Release -o target\release\tray
target\release\allot.exe install
```

The publish finds the linker through `vswhere.exe`; if it cannot, add
`C:\Program Files (x86)\Microsoft Visual Studio\Installer` to `PATH`. The setup itself is
built from `installer\allot.iss` with Inno Setup 7 (see the script's header).

## Linux

Needs x86_64 or aarch64, glibc 2.35 or newer (Ubuntu 22.04, Debian 12, Fedora 36 and later), and
Claude Code. systemd starts allotd at login and gives each job a cgroup of its own; without a
user manager the install says what it could not do, and leases follow the job's process tree.
No root needed. Linux packages are published from v0.3.0 on.

The [install script](#the-install-script) does this for you. By hand:

```bash
version=0.11.0
target=x86_64-unknown-linux-gnu    # or aarch64-unknown-linux-gnu
base=https://github.com/meh7an/allot/releases/download/v$version
curl -fLO "$base/allot-$version-$target.tar.gz"
curl -fLO "$base/allot-$version-$target.tar.gz.sha256"
sha256sum -c "allot-$version-$target.tar.gz.sha256"
tar -xzf "allot-$version-$target.tar.gz"
"allot-$version-$target/allot" install
```

Then start a new Claude session. The folder can be deleted afterwards. The install:

- puts `allot`, `allotd`, and `allot-mcp` in `~/.allot/bin`, and links `allot` into
  `~/.local/bin` when that folder exists and has no other `allot`;
- sets up the systemd user unit `allotd.service`, which starts allotd when you log in;
- installs the `allot` icon into `~/.local/share/icons/hicolor`;
- sets up Claude Code the way the Windows setup does (the plugin, or without `claude plugin`
  the skill, MCP server, hooks, and rule).

`allot install --help` lists its options (`--no-claude`, `--no-autostart`), and it prints `[done]`
for each step, or `[todo]` with what to do by hand. Run a newer package's `allot install` the same
way to upgrade.

### The panel

The desktop part is a separate package, because a desktop only loads it from its own folders.
Both are in the release, with a `.sha256` each, and work on either architecture.

On GNOME Shell (48 to 51; tested on 50):

```bash
gnome-extensions install --force "allot-$version-gnome-extension.zip"
```

Log out and in, since the shell only finds a new extension when it starts, and then:

```bash
gnome-extensions enable allot@mehran.tech
```

On KDE Plasma 6 (tested on 6.8), then add Allot to a panel with Add Widgets:

```bash
kpackagetool6 -t Plasma/Applet -i "allot-$version-kde-widget.plasmoid"
```

To upgrade the widget, use `-u` in place of `-i`, and to upgrade the extension, repeat the
`install --force` above. Neither shell loads a replaced panel until your next login. Restarting
Plasma with `systemctl --user restart plasma-plasmashell` loads the widget sooner, but on one
machine with an NVIDIA driver that restart hung the panel until the next login, so logging out and
in is the safe way. Other desktops have no panel yet; `allot status` shows the same jobs and
`allot kill ID` stops one.

The GNOME extension reaches allotd over the session bus, so it needs the allotd of the same
release (0.6.0 or newer); upgrade both together. `allot update` does. The KDE widget reaches it over HTTP on
127.0.0.1. Both have a Settings window (⋯ > Settings on GNOME, ⋯ > Configure Allot… on KDE);
`gnome-extensions prefs allot@mehran.tech` opens GNOME's too.

### From source

You need Rust (stable, 1.99 or newer) and a C compiler for the bundled SQLite. Inside a Claude
session each build is a `cpu_heavy` lease like any other.

```bash
cargo build --release
target/release/allot install
```

`gnome-extensions install` wants a zip, so zip `apps/gnome/allot@mehran.tech` from inside the
folder first; `kpackagetool6 -i apps/kde/tech.mehran.allot` takes the folder as it is.

## macOS

Needs Apple Silicon, macOS 14 or newer, and Claude Code. No admin rights. macOS packages are
published from v0.3.0 on, and the DMG from v0.7.0 on. The menu bar app shows Liquid Glass on
macOS 26 and newer, and a standard look on macOS 14 and 15.

### The DMG

Download `allot-<version>.dmg` from the
[latest release](https://github.com/meh7an/allot/releases/latest), open it, and drag Allot onto
Applications. Then open Allot from Applications; from any other folder macOS runs a copy it
moved aside, which cannot launch at login.

From 0.11.0 on, the DMG and the app are signed with an Apple Developer ID and notarized by Apple,
so macOS asks once whether to open an app from the internet, and Open starts it. 0.10.0 and older
are signed ad hoc, so macOS stops them: it says Apple could not verify Allot, and System Settings >
Privacy & Security then offers Open Anyway. A new version from a DMG asks again; an update that
Allot.app installs itself does not (see [Updating](#updating)).

Allot.app carries `allot`, `allotd`, and `allot-mcp`. The first time a version of the app runs,
it installs them when `~/.allot/bin` holds older ones or none, by running the `allot install`
inside the app, and a notification says "Service updated to \<version\>". Then start a new
Claude session. The install:

- copies `allot`, `allotd`, and `allot-mcp` to `~/.allot/bin`, and links `allot` into
  `~/.local/bin` when that folder exists and has no other `allot`;
- sets up the LaunchAgent `tech.mehran.allotd`, which starts allotd when you log in, and
  restarts allotd on the new build;
- sets up Claude Code the way the Windows setup does (the plugin, or without `claude plugin`
  the skill, MCP server, hooks, and rule).

Its output is in `~/.allot/logs/app-update.log`. The app never replaces a newer allotd. When a
later start finds an older one, such as after an `allot install` from an older release, the
panel and Settings > Service offer Update Service instead of installing by themselves.

### Homebrew

The [install script](#the-install-script) needs nothing else; Homebrew works too:

```bash
brew tap meh7an/allot
brew trust --tap meh7an/allot
brew install allot
allot install
brew install --cask allot-app    # the menu bar app
open /Applications/Allot.app
```

Homebrew only loads a third-party tap you have trusted. `allot install` does what the app's first
run does; `allot install --help` lists its options (`--no-claude`, `--no-autostart`). The app
from the cask carries the binaries too, and updates `~/.allot/bin` the same way.

### Without Homebrew or the DMG

The release also has `allot-<version>-aarch64-apple-darwin.tar.gz` and
`allot-<version>-macos-app.zip`, with a `.sha256` each, as does the DMG. Check them with
`shasum -a 256 -c`, run `./allot install` from the unpacked tarball, and move `Allot.app` to
Applications. `allot install` clears the quarantine flag macOS sets on a download from the
binaries it copies, so Gatekeeper does not stop allotd.

From 0.11.0 on, the tarball's binaries are signed and notarized too, the same files the app
carries. A bare binary cannot hold Apple's ticket the way the app and the DMG do, so macOS looks
it up online the first time you run one a browser downloaded.

### From source

You need Rust (stable, 1.99 or newer) and Xcode's command line tools. The app also needs Xcode 26
or newer and [XcodeGen](https://github.com/yonaskolb/XcodeGen).

```bash
cargo build --release
target/release/allot install
cd apps/macos && xcodegen generate
xcodebuild -project Allot.xcodeproj -scheme Allot -configuration Release -derivedDataPath build build
```

## Links on a job card

In every panel, a job card has two links:

- **The command** of a running job brings the app that runs it to the front: the terminal, the
  Claude desktop app or the editor.
- **The project name** opens the job's folder.

Right-click the card for both, and to copy the command or the folder path. From the keyboard, Tab
reaches the links, Enter or Space follows one, and Shift+F10 or the menu key opens the card's menu
(on macOS, Control-click, or VO+Shift+M in VoiceOver).

- A link brings the app forward, not the exact terminal tab or chat.
- With several windows open, the one whose title names the project's folder comes forward, or else
  the most recent one. On Windows, a job in a terminal brings that terminal's own window.
- macOS brings the app forward as a whole, not one of its windows.
- When the app has ended or has no window, as for a job started over SSH, the card says so and the
  panel stays open.

## The Claude Code plugin

Claude Code gets Allot through the plugin `allot@allot`, from the marketplace in this repository.
It carries the `resource-guard` skill, the `allot` MCP server, the hooks for the Bash and
PowerShell tools, and a SessionStart hook that prints the rule into each session. It carries no
binaries: its hooks and MCP server run the programs in the folder its `bin` option names, so
Allot has to be installed first. The rule it prints comes from the installed `allot`, so it always
matches that version; the skill comes from the repository and works with any Allot: it tells
Claude to take a lease before a heavy command unless the MCP server says that automatic leases are on. `allot install` installs the plugin and sets `bin`; to do it
by hand:

```bash
claude plugin install allot@allot --marketplace meh7an/allot --config bin=$HOME/.allot/bin
```

On Windows, `bin` is `%USERPROFILE%\.allot\bin`. `allot install` and `allot update` also run
`claude plugin update allot@allot`, since Claude Code does not update plugins from other
marketplaces by itself. The plugin's MCP tools are named `mcp__plugin_allot_allot__*`, so a
permission rule for them reads `mcp__plugin_allot_allot__*`. It runs only on a machine with
Allot installed, so it is not listed in Anthropic's plugin directory, and claude.ai and Cowork
cannot use it.

The official MCP Registry lists the server as `io.github.Meh7an/allot`. The listing names no
package to install: it points to this guide, because the server needs `allotd` and the rest of
the install, which `allot install` sets up, plugin included.

## Shell completions and the man page

`allot install` writes the bash and fish completions to where those shells load them by
themselves: `~/.local/share/bash-completion/completions/allot` (or under
`$BASH_COMPLETION_USER_DIR`) and `~/.config/fish/completions/allot.fish`. It never edits a shell
profile. A file there that it did not write is left alone, and `allot uninstall` removes only
its own.

zsh and PowerShell load completions only from what a profile names, so add them yourself:

```bash
mkdir -p ~/.zfunc && allot completions zsh > ~/.zfunc/_allot
# in ~/.zshrc, before compinit:
fpath+=~/.zfunc
```

```powershell
# in $PROFILE:
allot completions powershell | Out-String | Invoke-Expression
```

Release packages carry the same scripts in `completions/` (`allot.bash`, `_allot`,
`allot.fish`, and `allot.ps1` on Windows) and the man page as `allot.1`, for package managers
to install. `allot man` prints the man page; `allot man | man -l -` reads it on Linux.

## Updating

From 0.7.0 on, an install updates itself from GitHub releases. Once a day allotd asks github.com
whether a newer release exists. When one does, the tray app, the menu bar app, the GNOME
extension and the KDE widget show "Allot \<version\> is available" with an Update button, each
raises one notification for that version (the Update available switch on the Panel page of its
Settings window turns it off), and `allot status` and `allot doctor` name the release. Nothing
installs until you press Update or run `allot update`. Running jobs are not interrupted: allotd
restarts on the new build and restores its active and queued leases.

Every file is checked against the `.sha256` published beside it before it is used, and a file
that does not match is deleted. The tray app, the GNOME extension and the KDE widget download
nothing themselves: Update asks allotd to run `allot update`, whose output is in
`~/.allot/logs/update.log`. The menu bar app updates itself (see
[Updating on macOS](#updating-on-macos)).

### The update command

```bash
allot update --check          # say whether a newer release exists; installs nothing
allot update --check --json   # the same as JSON: the `update` object of `allot status --json`
allot update                  # install the latest release
allot update --beta           # the same, counting beta releases
allot update --version <version>
allot update --version 0.7.0 --allow-downgrade
```

`--version` installs that release instead of the latest, with or without a leading `v`; one
older than what is installed needs `--allow-downgrade` (see [Going back](#going-back)).
`allot update` reads the version of `~/.allot/bin/allot` and has nothing to update when there is
none: run the [install script](#the-install-script) first. It downloads into
`~/.allot/updates/<version>/`, deletes that folder after a good update, and runs one at a time.
It exits 0 when it updated, found nothing newer, or the Mac app took the update over, and
`--check` exits 0 whatever it finds; any failure exits 1 with an `Error:` line.

### Updating on Windows

Press Update in the tray app, or run `allot update`. Either downloads
`allot-<version>-setup.exe`, checks it, and runs it silently, as the install script does. The
tray app quits for a few seconds and starts again, allotd restarts on the new build, and Apps &
features shows the new version. The setup keeps your choices: Claude Code stays set up or left
out as it was, and Launch at logon stays as you set it.

### Updating on Linux

Press Update in the GNOME extension or the KDE widget, or run `allot update`. It downloads the
tarball for your machine, checks it, and runs the release's own `allot install` from it, which
restarts allotd on the new build and keeps what the install had set up: the Claude Code
integration and the systemd user unit.

It also replaces a panel that came from a release, from that release's own file: the GNOME
extension with `gnome-extensions install --force`, the KDE widget with
`kpackagetool6 -t Plasma/Applet -u`. Neither desktop loads the replaced files before your next
login, and Allot never restarts the desktop for you, so until then the old panel keeps running.
`allot update` ends with "it loads at your next login" for each panel it replaced, and the panel
shows the same line until it runs the new version. A panel that came from a store
(extensions.gnome.org or the KDE Store) is left to it, and `allot update` says so. Where
`gnome-extensions` or `kpackagetool6` is not installed, it says to install the file by hand.

Re-running the one-line install replaces only the binaries: the release keeps the panel files
apart. `allot install` then names a panel from a release that is older than the new allot, and
`allot update` brings it to the installed version even when allot itself is up to date.

### Updating on macOS

Press Update in the menu bar app, in its banner or in Settings > Service, or run `allot update`.
The app updates itself and then the service: it downloads `allot-<version>-macos-app.zip`, checks
it against its `.sha256`, checks the new app's signature, bundle id and version, swaps it in for
the running app, and opens the new one a moment later. The new app's first run installs the
service it carries, as in [The DMG](#the-dmg). The app clears the quarantine flag from the new
copy, so macOS does not ask about it again.

An app signed with the Developer ID also refuses an update that the same Apple developer team did
not sign. An ad hoc app (0.10.0 and older, or one you built) takes any release whose signature is
intact, so it updates to a signed one like to any other.

If macOS refuses the swap, for example because the app belongs to another user, the app asks once
for an administrator password and does the swap as root. If you cancel, or that fails too, the old
app keeps running and says why, with Show in Finder (the checked new app), Release Page and, when
the refusal was App Management, a button for System Settings > Privacy & Security. Quit Allot and
drag the new app into Applications to finish by hand.

`allot update` on a Mac with Allot.app in `/Applications` or `~/Applications` hands the update to
the app by opening `tech.mehran.allot://update?version=<version>`, then waits up to 180 seconds
for `~/.allot/bin` to reach that version. The app starts the update without a click only while an
`allot update` run for that version is recorded in `~/.allot/update-install.json`; the link opened
at any other time only opens the app. An Allot.app before 0.7.0 cannot take the link, so
`allot update` then updates `~/.allot/bin` alone, leaves the app as it is, and says to update it
from the DMG or with `brew upgrade --cask allot-app`. Without the app, `allot update` does what
it does on Linux, without the panels.

### Homebrew, npm and cargo

`~/.allot/bin` is what Claude Code, allotd and the panels run, and it updates itself whichever
way you installed Allot. The `allot` that Homebrew, npm, cargo or the AUR put on your `PATH` is
another copy, and it changes only when its package manager upgrades it. When it is the `allot`
your shell runs and it is older than `~/.allot/bin`, `allot update` ends with a note and
`allot doctor` warns, each naming the command:

| Installed with | Upgrade command |
|----------------|-----------------|
| Homebrew | `brew upgrade allot` |
| npm | `npm install -g @meh7an/allot@latest` |
| cargo | `cargo install --locked allot-cli allotd allot-mcp` |
| AUR (`allot-bin`) | `yay -S allot-bin`, or the same package with another AUR helper |

The cask `allot-app` says `auto_updates true` from 0.7.0, so a plain `brew upgrade` leaves
Allot.app to update itself.

### Versions before 0.7.0

0.6.0 and older have no `allot update`, no banner and no daily check, and a 0.6.x app cannot
update itself. Update them once the old way, as [By hand](#by-hand) describes: the install
script, the new setup or DMG, or `brew upgrade --cask allot-app` for the app from the cask,
which a plain `brew upgrade` skips from 0.7.0 on. From then on they update themselves.

### Beta releases

Betas are test versions published before a release is finished, such as `0.11.0-beta.2`. They are
not offered unless you ask for them, also when you installed one by hand. To be offered them, turn
on "Include beta releases" in Settings > Service > Updates of any panel, or put this in
`config.toml`:

```toml
[update]
beta = true
```

You then get the newest version of either kind: each beta, then the stable release it leads to.
`allot update --beta` does it once without the setting. Turning the setting off keeps the beta you
have until a newer stable release is out; it never installs an older version. The setting needs
0.11.0-beta.1 or newer, and an older Allot refuses a `config.toml` that has it, so turn it off
before [going back](#going-back).

### Turning the check off

Turn off "Check for a newer release once a day" in Settings > Service > Updates of any panel, or
put this in `config.toml`:

```toml
[update]
check = false
```

Then allotd never contacts github.com and the panels show no update banner. `allot update` and
`allot update --check` still work from a terminal. What the check sends is in the
[runbook](runbook.md#updates).

### Going back

From 0.7.0 on, `allot install` refuses to replace a newer `~/.allot/bin` with an older release,
whichever way it runs: from the setup, from the Mac app, from the install script, or from an
older 0.7.x copy of `allot` that Homebrew, npm or cargo left on `PATH`. A 0.6.x `allot install`
has no such check. Its error names what to run instead:
`allot update` to reach the latest release, or `--allow-downgrade` on `allot install` or
`allot update`, or `ALLOT_ALLOW_DOWNGRADE=1` in the environment, which also reaches the Windows
setup, to install the older one anyway. Installing the same version again is fine. A
`config.toml` that the newer version saved can hold settings the older one rejects, so check it
after a downgrade.

### Keeping your choices

Over an install that is already there, `allot install --keep-setup` sets up only what that install
had: the Claude Code integration (the plugin, or the skill, MCP server, hooks and rule) and
allotd's autostart (the
systemd unit, the LaunchAgent, or the logon task). A first install sets up both, unless you pass
`--no-claude` or `--no-autostart`, which still win. The menu bar app passes `--keep-setup` for
every update, and `allot update` does the same job its own way, so an update never brings back
what you left out.

### By hand

Updating by hand is installing the new release over the old one. Run the
[install script](#the-install-script) again: it installs the latest release over the old
one, the same way as below. With npm, update the package and install from it:

```bash
npm update -g @meh7an/allot
allot install
```

On Windows, run the new setup over the old install (or `allot.exe install` from a new zip or
build). Binaries that running sessions hold open cannot be overwritten, so the old file is renamed
aside (`allot-mcp.old-<millis>.exe`) and the new one copied in. Old copies that are still in use
are deleted by the next install. allotd restarts on the new build and restores its active and
queued leases. Open sessions keep their old `allot-mcp` until they restart. The hook picks up the
new `allot.exe` at once.

The tray app is asked to quit, replaced, and started again. The setup remembers your choices
from the last time; `allot install` without `--launch-at-logon` keeps Launch at logon as you set
it. The rule in `~/.claude/allot.md` is rewritten, and CLAUDE.md keeps its import.

Allot used to be called Resources Helper. Its setup, or `allot install`, takes over a
Resources Helper install: it copies the database, token, config, tray settings, and logs from
`%USERPROFILE%\.resources-helper\` into `%USERPROFILE%\.allot\`, replaces the logon task, the
tray app's Launch at logon, the Start menu entry, the MCP server (now `allot`), the hooks, and
the CLAUDE.md import (now `@allot.md`), and removes the old binaries. allotd keeps the old port
and token, so sessions that were open keep their old MCP server working until they restart.
The old folder is deleted by a later install once nothing runs from it.

On Linux, run the newer package's `allot install`, as above, and upgrade the panel package from
the same release (see [The panel](#the-panel)): from 0.6.0 the GNOME extension reaches allotd
over D-Bus, which older allotd builds do not serve.

On macOS, open the new DMG, drag Allot onto Applications, and replace the old app. Its first run
updates `~/.allot/bin` and restarts allotd (see [The DMG](#the-dmg)). Homebrew updates its own
copies only; the new app's first run updates `~/.allot/bin` too, and `allot install` does it
without the app:

```bash
brew upgrade allot
allot install
brew upgrade --cask allot-app
open /Applications/Allot.app
```

From 0.7.0 on the cask is marked `auto_updates true`, so a plain `brew upgrade` skips it; naming
it, as above, upgrades it.

## Uninstall

On Windows, uninstall Allot in Settings > Apps > Installed apps. It asks whether to delete your
data too, then quits and removes the tray app with its Launch at logon entry and Start menu
shortcut, uninstalls the plugin and its marketplace, removes the MCP server, the hooks, the
CLAUDE.md import, the skill copy and the scheduled task, stops allotd, and removes the
binaries. A copy of the rule pasted into
CLAUDE.md by hand is left for you to delete.

Without the setup, run `allot.exe uninstall` from the extracted release or the build output, not
from the bin directory (a running exe cannot delete itself). It does the same and prints what
it could not do. The database, token, config, tray settings, and logs stay unless you choose
to delete them, or pass `--purge`.

On Linux, remove the panel package first, since the KDE widget restores its notifications file
when it starts, and then run `allot uninstall`. It takes away the unit, the binaries, the link,
the skill copy, the icon, and that file, and keeps the data unless you pass `--purge`.

```bash
gnome-extensions uninstall allot@mehran.tech
kpackagetool6 -t Plasma/Applet -r tech.mehran.allot
allot uninstall
```

On macOS, run `allot uninstall` before Homebrew takes the `allot` command away. It removes the
LaunchAgent, the binaries, the link, and the skill copy, and keeps the data unless you pass
`--purge`.

```bash
allot uninstall
brew uninstall --cask allot-app
brew uninstall allot
```

With npm, the same applies: `allot uninstall` first, while npm still provides the command.

```bash
allot uninstall
npm uninstall -g @meh7an/allot
```
