import Foundation

/// The replacement macOS refused, tried once more as an administrator. Root takes nothing in
/// the user's folders on trust: it copies the downloaded zip into a folder only root can write,
/// checks it against the release's hash again, unpacks it there and only then moves it into
/// place, with the owner the old app had. Only Apple's own tools run as root.
enum AdminSwap {
    static let program = "/usr/bin/osascript"

    /// What `/bin/sh` runs as root, with the zip, its hash and the installed app as `$1` to
    /// `$3`. The old app is deleted only once the new one is in its place.
    static let script = """
        set -eu
        zip=$1
        hash=$2
        installed=$3
        work=$(/usr/bin/mktemp -d /private/var/tmp/allot-update.XXXXXX)
        trap '/bin/rm -rf "$work"' EXIT
        /bin/cp "$zip" "$work/app.zip"
        printf '%s  %s\\n' "$hash" "$work/app.zip" | /usr/bin/shasum -a 256 -c - >/dev/null
        /usr/bin/ditto -x -k "$work/app.zip" "$work/new"
        /usr/bin/xattr -dr com.apple.quarantine "$work/new/Allot.app" 2>/dev/null || true
        owner=$(/usr/bin/stat -f %u:%g "$installed")
        /usr/sbin/chown -R "$owner" "$work/new/Allot.app"
        /bin/mv "$installed" "$work/old.app"
        if ! /bin/mv "$work/new/Allot.app" "$installed"; then
            /bin/mv "$work/old.app" "$installed" || trap - EXIT
            exit 1
        fi
        """

    /// The AppleScript that asks for an administrator and runs ``script``; every argument is
    /// quoted by AppleScript, never pasted into the command by the app.
    static let appleScript = [
        "on run argv",
        "set theCommand to \"/bin/sh -c \" & quoted form of (item 1 of argv) & \" allot-update\"",
        "repeat with theArgument in rest of argv",
        "set theCommand to theCommand & \" \" & quoted form of (theArgument as text)",
        "end repeat",
        "do shell script theCommand with prompt "
            + "\"Allot needs an administrator to replace the app.\" with administrator privileges",
        "end run",
    ]

    static func arguments(zip: URL, hash: String, installed: URL) -> [String] {
        appleScript.flatMap { ["-e", $0] } + [script, zip.path, hash, installed.path]
    }

    /// Why it did not work, from what `osascript` said.
    static func reason(_ result: ToolResult) -> String {
        // AppleScript's number for a dialog the user dismissed.
        if result.output.contains("(-128)") {
            return "the administrator prompt was cancelled"
        }
        let line = result.lastLine
        let said = line.range(of: "execution error: ").map { String(line[$0.upperBound...]) }
        return "replacing the app as an administrator failed: \(said ?? line)"
    }
}
