import AppKit
import Foundation

public enum SidebarItem: Hashable {
    case home
    case transfers
    case glide
    case settings
    case device(String)
    case nearby(String)
}

/// A refused or failed change, shown as an alert.
public struct Problem: Identifiable {
    public let id = UUID()
    public let message: String
}

/// The window's state: the latest status from `continuityd` (kept current
/// by a `watch` connection, which reconnects if Continuity restarts) and
/// every change the window can make.
@MainActor
public final class SettingsModel: ObservableObject {
    public enum Connection: Equatable {
        case connecting
        case connected
        case unavailable(String)
    }

    @Published public private(set) var status: Status?
    @Published public private(set) var connection: Connection = .connecting
    @Published public var selection: SidebarItem? = .home
    @Published public var problem: Problem?
    /// The ⓘ panel: about Continuity, what it's done, the permissions remote
    /// control needs.
    @Published public var showingInfo = false

    @Published public var showingGlideSetup = false
    /// The device chosen on the Glide page.
    @Published public var glideDevice: String?
    /// Nearby devices asked to pair since the window opened.
    @Published public private(set) var pairing: Set<String> = []

    private let client: ControlClient?
    private var watcher: LineConnection?
    private var retry: Task<Void, Never>?
    private let appUpdate = AppUpdate()
    private var relaunching = false

    public init(profile: String) {
        client = ControlClient(profile: profile)
        startWatching()
        // Open Continuity either brings this window forward or, once it's
        // been updated, may open the new version's beside it.
        let check: @Sendable (Notification) -> Void = { [weak self] _ in
            Task { @MainActor in
                guard let self, self.connection == .connected, let status = self.status else { return }
                self.relaunchIfUpdated(status.device.version)
            }
        }
        NotificationCenter.default.addObserver(forName: NSApplication.didBecomeActiveNotification, object: nil, queue: .main, using: check)
        NSWorkspace.shared.notificationCenter.addObserver(
            forName: NSWorkspace.didLaunchApplicationNotification, object: nil, queue: .main, using: check
        )
    }

    /// Shows fixed sample data, for previews — talks to nothing.
    public init(preview status: Status, selection: SidebarItem?) {
        client = nil
        self.status = status
        self.selection = selection
        connection = .connected
    }

    /// Sends its changes to a `continuityd` somewhere else, without
    /// watching it — for tests.
    init(client: ControlClient) {
        self.client = client
    }

    public func device(_ id: String) -> PairedDevice? {
        status?.devices.first { $0.id == id }
    }

    public func nearbyDevice(_ id: String) -> NearbyDevice? {
        status?.nearby.first { $0.id == id }
    }

    // MARK: Changes

    public func setPaused(_ paused: Bool) {
        status?.paused = paused
        perform(["op": "set_paused", "paused": paused])
    }

    public func setRemoteControlAllowed(_ device: PairedDevice, _ allowed: Bool) {
        update(device.id) { $0.remoteControlAllowed = allowed }
        perform(["op": "set_remote_control_allowed", "device": device.id, "allowed": allowed])
    }

    public func setUnlockAllowed(_ device: PairedDevice, _ allowed: Bool) {
        update(device.id) { $0.unlockAllowed = allowed }
        perform(["op": "set_unlock_allowed", "device": device.id, "allowed": allowed])
    }

    public func setShowNotifications(_ device: PairedDevice, _ show: Bool) {
        update(device.id) { $0.showNotifications = show }
        perform(["op": "set_show_notifications", "device": device.id, "show": show])
    }

    public func setNotificationApp(_ device: PairedDevice, _ app: NotificationApp, muted: Bool) {
        update(device.id) { device in
            guard let index = device.notificationApps?.firstIndex(where: { $0.id == app.id }) else { return }
            device.notificationApps?[index].muted = muted
        }
        perform(["op": "set_notification_app_muted", "device": device.id, "app": app.id, "muted": muted])
    }

    /// Places a computer at an edge of this screen for keyboard-and-mouse
    /// sharing, or takes it away (`nil`). One device per edge: one already
    /// there trades places with it.
    public func setSharedEdge(_ device: PairedDevice, _ edge: ScreenEdge?) {
        let before = self.device(device.id)?.sharedEdge
        if let edge, let other = status?.devices.first(where: { $0.sharedEdge == edge && $0.id != device.id }) {
            update(other.id) { $0.sharedEdge = before }
        }
        update(device.id) { $0.sharedEdge = edge }
        perform(["op": "set_shared_edge", "device": device.id, "edge": edge?.rawValue as Any? ?? NSNull()])
    }

    public func setGlideEnabled(_ enabled: Bool) {
        status?.glideEnabled = enabled
        perform(["op": "set_glide_enabled", "enabled": enabled])
    }

    /// Whether `device` may come here with its keyboard and mouse without
    /// asking. Never this screen: that's `setRemoteControlAllowed`.
    public func setGlideAllowed(_ device: PairedDevice, _ allowed: Bool) {
        update(device.id) { $0.glideAllowed = allowed }
        perform(["op": "set_glide_allowed", "device": device.id, "allowed": allowed])
    }

    public func setGlideCue(_ cue: GlideCue) {
        status?.glideCue = cue
        perform(["op": "set_glide_cue", "cue": cue.rawValue])
    }

    /// The Glide page, with `device` chosen on it.
    public func openGlide(for device: PairedDevice) {
        glideDevice = device.id
        selection = .glide
    }

    public enum MediaAction: String {
        case playPause = "play_pause"
        case next, previous
    }

    /// Plays, pauses or skips what's playing on a device.
    public func media(_ action: MediaAction, on device: PairedDevice) {
        if action == .playPause {
            update(device.id) { $0.nowPlaying?.isPlaying.toggle() }
        }
        perform(["op": "media", "device": device.id, "action": action.rawValue])
    }

    /// Asks a placed device again that said no, or couldn't.
    public func askForGlide(_ device: PairedDevice) {
        perform(["op": "ask_for_glide", "device": device.id])
    }

    /// The introduction was seen, or waved away: not shown by itself again.
    public func glideSetupSeen() {
        guard status?.glideSetupSeen != true else { return }
        status?.glideSetupSeen = true
        perform(["op": "glide_setup_seen"])
    }

    /// Pairs with a nearby device (both sides then show a code to compare),
    /// or reconnects a paired one.
    public func connect(_ id: String) {
        perform(["op": "connect", "device": id])
    }

    public func pair(_ device: NearbyDevice) {
        pairing.insert(device.id)
        connect(device.id)
    }

    public func disconnect(_ id: String) {
        perform(["op": "disconnect", "device": id])
    }

    /// Looks for nearby devices again, and redials paired ones that aren't
    /// connected — what the tray's Refresh used to do.
    public func refreshNearby() {
        perform(["op": "refresh_nearby"])
    }

    public func forget(_ device: PairedDevice) {
        if selection == .device(device.id) {
            selection = .home
        }
        perform(["op": "forget", "device": device.id])
    }

    public func forgetAll() {
        selection = .home
        perform(["op": "reset"])
    }

    public func sendFiles(to device: PairedDevice) {
        guard canShowFileDialog() else { return }
        let panel = NSOpenPanel()
        panel.title = "Send to \(device.name)"
        panel.prompt = "Send"
        panel.allowsMultipleSelection = true
        panel.canChooseDirectories = false
        guard panel.runModal() == .OK, !panel.urls.isEmpty else { return }
        send(panel.urls, to: device)
    }

    /// Sends files dropped on a device, or chosen for it. continuityd
    /// leaves folders out.
    public func send(_ files: [URL], to device: PairedDevice) {
        perform(["op": "send_files", "device": device.id, "paths": files.map(\.path)])
    }

    /// Asks a connected computer to let this Mac control it. It asks
    /// whoever's at it first, unless it already allows this Mac; once it
    /// agrees, its screen opens in a window of its own here.
    public func requestRemoteControl(_ device: PairedDevice) {
        perform(["op": "request_remote_control", "device": device.id])
    }

    /// Shows the received-files folder in Finder. continuityd opens it —
    /// creating it first if nothing has arrived yet.
    public func openReceivedFilesDir() {
        perform(["op": "open_received_files_dir"])
    }

    /// Picks a new folder for received files. continuityd checks it can
    /// write there before taking it, and the next status shows it.
    public func chooseReceivedFilesDir() {
        guard canShowFileDialog() else { return }
        let panel = NSOpenPanel()
        panel.title = "Received Files"
        panel.message = "Choose where files sent to this Mac are saved."
        panel.prompt = "Choose"
        panel.canChooseFiles = false
        panel.canChooseDirectories = true
        panel.canCreateDirectories = true
        panel.allowsMultipleSelection = false
        if let dir = status?.receivedFilesDir {
            panel.directoryURL = URL(fileURLWithPath: dir, isDirectory: true)
        }
        guard panel.runModal() == .OK, let url = panel.url else { return }
        setReceivedFilesDir(url.path)
    }

    /// Received files go to `path` from now on; ones already saved stay
    /// where they are. Refused (and shown as a problem) if continuityd
    /// can't use it.
    public func setReceivedFilesDir(_ path: String) {
        perform(["op": "set_received_files_dir", "path": path])
    }

    /// Opens a file that finished arriving — or, with `reveal`, selects it
    /// in Finder. continuityd only opens files in its transfers list.
    public func openTransfer(_ transfer: Transfer, reveal: Bool) {
        perform(["op": "open_transfer", "id": transfer.id, "reveal": reveal])
    }

    /// Stops a transfer that's still moving, either way. The other device
    /// stops too when it can; the next status shows it failed, as
    /// cancelled.
    public func cancelTransfer(_ transfer: Transfer) {
        perform(["op": "cancel_transfer", "id": transfer.id])
    }

    /// A page of the project on GitHub, in the browser.
    public func openPage(_ page: String) {
        NSWorkspace.shared.open(URL(string: "https://github.com/hardope/continuity/\(page)")!)
    }

    /// Selects the log in Finder — what to attach to a bug report.
    public func showLogFile() {
        guard let log = status?.about?.logFile else { return }
        NSWorkspace.shared.activateFileViewerSelecting([URL(fileURLWithPath: log)])
    }

    /// Asks continuityd — the process that needs it — for a permission: the
    /// system prompt the first time, System Settings at the right page after.
    public func requestPermission(_ permission: Permission) {
        perform(["op": "request_permission", "permission": permission.rawValue])
    }

    public func copyToPasteboard(_ text: String) {
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(text, forType: .string)
    }

    /// Starts Continuity itself, when this window finds it isn't running.
    public func openContinuity() {
        // Inside Continuity.app/Contents/Helpers/ when bundled.
        let helpers = Bundle.main.bundleURL.deletingLastPathComponent()
        let mainApp = helpers.deletingLastPathComponent().deletingLastPathComponent()
        let url = mainApp.pathExtension == "app"
            ? mainApp
            : NSWorkspace.shared.urlForApplication(withBundleIdentifier: "app.continuity.desktop")
        guard let url else {
            problem = Problem(message: "Couldn't find Continuity. Open it from your Applications folder.")
            return
        }
        NSWorkspace.shared.openApplication(at: url, configuration: NSWorkspace.OpenConfiguration())
    }

    // MARK: Plumbing

    /// macOS shows no file dialog for an app replaced since it started (see
    /// `AppUpdate`): says so, rather than doing nothing.
    private func canShowFileDialog() -> Bool {
        guard appUpdate.replaced else { return true }
        problem = Problem(message: "Continuity was updated while this window was open. Quit Continuity from its menu bar icon, close this window, then open Continuity again.")
        return false
    }

    /// Swaps this window for the updated version's, once the updated
    /// Continuity is the one running — so not halfway through the update.
    private func relaunchIfUpdated(_ running: String) {
        guard !relaunching, appUpdate.replaced, AppUpdate.versionOnDisk() == running, NSApp?.modalWindow == nil else { return }
        relaunching = true
        AppUpdate.relaunch()
    }

    private func update(_ id: String, _ change: (inout PairedDevice) -> Void) {
        guard let index = status?.devices.firstIndex(where: { $0.id == id }) else { return }
        change(&status!.devices[index])
    }

    /// Sends one change. The window shows it straight away; the next status
    /// from the watch confirms it — or puts it back, if it was refused.
    private func perform(_ fields: [String: Any]) {
        guard let client else { return }
        Task {
            do {
                let response = try await client.send(fields)
                if !response.ok {
                    problem = Problem(message: response.message ?? "Continuity didn't accept that change.")
                }
            } catch {
                problem = Problem(message: error.localizedDescription)
            }
        }
    }

    private func startWatching() {
        guard let client else { return }
        watcher?.close()
        watcher = client.watch(
            onStatus: { [weak self] status in
                Task { @MainActor in self?.received(status) }
            },
            onEnd: { [weak self] _ in
                Task { @MainActor in self?.lostConnection() }
            }
        )
        if watcher == nil {
            lostConnection()
        }
    }

    private func received(_ status: Status) {
        self.status = status
        connection = .connected
        relaunchIfUpdated(status.device.version)
        // The selected device may have just been forgotten, or paired.
        switch selection {
        case .device(let id) where device(id) == nil:
            selection = .home
        case .nearby(let id) where nearbyDevice(id) == nil:
            selection = status.devices.contains { $0.id == id } ? .device(id) : .home
        default:
            break
        }
    }

    private func lostConnection() {
        watcher = nil
        connection = .unavailable(ControlError.notRunning.localizedDescription)
        retry?.cancel()
        retry = Task { [weak self] in
            try? await Task.sleep(nanoseconds: 2_000_000_000)
            guard !Task.isCancelled else { return }
            self?.startWatching()
        }
    }
}
