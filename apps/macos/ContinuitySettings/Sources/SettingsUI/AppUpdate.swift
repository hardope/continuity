import AppKit

/// Notices that this app was replaced on disk — Continuity updated — while
/// its window was open.
///
/// **Real bug fixed here**: a window left open through an update kept running
/// the old version, without what the new one added. macOS also refused it
/// file dialogs from then on: the system service that draws them checks the
/// signature of the app asking, and the file on disk was no longer the one
/// running. The dialog closed at once with nothing shown, so Send Files… did
/// nothing.
struct AppUpdate {
    private let executable: URL?
    private let atLaunch: FileIdentity?

    /// Call at launch, before anything can have replaced the app.
    init(executable: URL? = Bundle.main.bundleURL.pathExtension == "app" ? Bundle.main.executableURL : nil) {
        self.executable = executable
        atLaunch = executable.flatMap(FileIdentity.init)
    }

    /// Another file is where this app's program was when it started. False
    /// while there's none at all, as halfway through an update.
    var replaced: Bool {
        guard let atLaunch, let now = executable.flatMap(FileIdentity.init) else { return false }
        return now != atLaunch
    }

    /// The version of the app on disk now, read past `Bundle`'s cache.
    static func versionOnDisk(_ bundle: URL = Bundle.main.bundleURL) -> String? {
        guard let data = try? Data(contentsOf: bundle.appendingPathComponent("Contents/Info.plist")),
              let plist = try? PropertyListSerialization.propertyList(from: data, format: nil) as? [String: Any]
        else { return nil }
        return plist["CFBundleShortVersionString"] as? String
    }

    /// Opens the new version, then quits this one — or only quits, if macOS
    /// has opened the new one beside it already.
    @MainActor
    static func relaunch() {
        let me = NSRunningApplication.current
        let others = NSRunningApplication.runningApplications(withBundleIdentifier: Bundle.main.bundleIdentifier ?? "")
        guard !others.contains(where: { $0 != me && !$0.isTerminated }) else {
            NSApp.terminate(nil)
            return
        }
        let configuration = NSWorkspace.OpenConfiguration()
        configuration.createsNewApplicationInstance = true
        configuration.arguments = Array(CommandLine.arguments.dropFirst())
        NSWorkspace.shared.openApplication(at: Bundle.main.bundleURL, configuration: configuration) { app, _ in
            guard app != nil else { return }
            DispatchQueue.main.async { NSApp.terminate(nil) }
        }
    }
}

private struct FileIdentity: Equatable {
    let file: UInt64
    let modified: Date

    init?(_ url: URL) {
        guard let attributes = try? FileManager.default.attributesOfItem(atPath: url.path),
              let file = (attributes[.systemFileNumber] as? NSNumber)?.uint64Value,
              let modified = attributes[.modificationDate] as? Date
        else { return nil }
        self.file = file
        self.modified = modified
    }
}
