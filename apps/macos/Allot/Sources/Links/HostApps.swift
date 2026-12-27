import AllotContract
import AllotKit
import AppKit

/// Brings a job's host app forward and opens its folder. The app comes forward through
/// `NSWorkspace.openApplication(at:)`, which needs no Accessibility or Automation permission
/// and also restores a minimized window and switches to the Space of a full-screen one, which
/// `NSRunningApplication.activate` does not.
@MainActor
final class HostApps: JobLinker {
    func appName(chain: [HostProcess]) -> String? {
        app(for: chain)?.localizedName
    }

    func bring(chain: [HostProcess]) async -> BringOutcome {
        guard let holder = chain.first,
            Processes.isRunning(pid: holder.pid, startTime: holder.startTime)
        else {
            return .gone
        }
        guard let url = app(for: chain)?.bundleURL else {
            return .noWindow
        }
        let configuration = NSWorkspace.OpenConfiguration()
        configuration.activates = true
        let opened = await withCheckedContinuation { continuation in
            NSWorkspace.shared.openApplication(at: url, configuration: configuration) { app, _ in
                continuation.resume(returning: app != nil)
            }
        }
        return opened ? .shown : .noWindow
    }

    func openFolder(_ path: String) -> FolderOutcome {
        var isDirectory: ObjCBool = false
        guard FileManager.default.fileExists(atPath: path, isDirectory: &isDirectory),
            isDirectory.boolValue
        else {
            return .missing
        }
        let url = URL(fileURLWithPath: path, isDirectory: true)
        return NSWorkspace.shared.open(url) ? .opened : .failed
    }

    private func app(for chain: [HostProcess]) -> NSRunningApplication? {
        let running = NSWorkspace.shared.runningApplications
        let candidates = running.map { app in
            HostAppCandidate(
                pid: UInt32(bitPattern: app.processIdentifier),
                regular: app.activationPolicy == .regular, bundle: app.bundleURL != nil)
        }
        guard let pid = HostApp.pick(chain: chain, apps: candidates) else {
            return nil
        }
        return running.first { UInt32(bitPattern: $0.processIdentifier) == pid }
    }
}
