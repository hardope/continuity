import SwiftUI

/// The whole window: paired and nearby devices in the sidebar, the selected
/// one's settings beside it — or, while Continuity isn't running, a way to
/// start it. Details, on the Settings page, opens `InfoView`.
public struct RootView: View {
    @EnvironmentObject private var model: SettingsModel
    @Environment(\.legacyLayout) private var legacyLayout

    public init() {}

    public var body: some View {
        Group {
            if let status = model.status, model.connection == .connected {
                split(status)
                    .toolbar {
                        ToolbarItemGroup(placement: .primaryAction) {
                            Button {
                                model.setPaused(!status.paused)
                            } label: {
                                Label(status.paused ? "Resume Syncing" : "Pause Syncing", systemImage: status.paused ? "play.fill" : "pause.fill")
                            }
                            .help(status.paused ? "Resume syncing with your devices" : "Pause syncing with your devices")
                        }
                    }
                    .sheet(isPresented: $model.showingInfo) {
                        InfoView(status: status)
                            .environmentObject(model)
                            .environment(\.legacyLayout, legacyLayout)
                    }
                    .background(
                        // A view of its own: macOS 12 shows only one sheet
                        // per view.
                        Color.clear.sheet(isPresented: $model.showingGlideSetup) {
                            GlideSetupView(status: status)
                                .environmentObject(model)
                        }
                    )
            } else {
                NotRunningView()
            }
        }
        .alert(
            "Continuity",
            isPresented: Binding(get: { model.problem != nil }, set: { if !$0 { model.problem = nil } }),
            presenting: model.problem
        ) { _ in
            Button("OK", role: .cancel) {}
        } message: { problem in
            Text(problem.message)
        }
    }

    @ViewBuilder
    private func split(_ status: Status) -> some View {
        if #available(macOS 13.0, *), !legacyLayout {
            NavigationSplitView {
                Sidebar(status: status)
                    .navigationSplitViewColumnWidth(min: 210, ideal: 240, max: 320)
            } detail: {
                Detail(status: status)
            }
        } else {
            NavigationView {
                Sidebar(status: status)
                    .frame(minWidth: 210, idealWidth: 240, maxWidth: 320)
                Detail(status: status)
            }
        }
    }
}

struct Sidebar: View {
    @EnvironmentObject private var model: SettingsModel
    let status: Status

    var body: some View {
        List(selection: $model.selection) {
            Section {
                Label("Home", systemImage: "house")
                    .tag(SidebarItem.home)
                // Missing from a continuityd older than this window.
                if status.transfers != nil {
                    Label("Transfers", systemImage: "arrow.up.arrow.down")
                        .tag(SidebarItem.transfers)
                }
                if status.canShareInput == true {
                    Label("Glide", systemImage: "cursorarrow.motionlines")
                        .tag(SidebarItem.glide)
                }
            }
            Section("Paired Devices") {
                if status.devices.isEmpty {
                    Text("None yet")
                        .foregroundStyle(.secondary)
                }
                ForEach(status.devices) { device in
                    DeviceRow(
                        name: device.name,
                        symbol: (device.platform ?? .unknown).symbol,
                        detail: device.connected ? "Connected" : "Not connected",
                        online: device.connected
                    )
                    .takesFiles(for: device)
                    .tag(SidebarItem.device(device.id))
                }
            }
            // Always shown, with a way to look again: it's where pairing
            // starts.
            Section {
                if status.nearby.isEmpty {
                    Text("None found")
                        .foregroundStyle(.secondary)
                }
                ForEach(status.nearby) { device in
                    DeviceRow(name: device.name, symbol: device.platform.symbol, detail: "Not paired", online: nil)
                        .tag(SidebarItem.nearby(device.id))
                }
            } header: {
                HStack {
                    Text("Nearby")
                    Spacer()
                    Button {
                        model.refreshNearby()
                    } label: {
                        Image(systemName: "arrow.clockwise")
                    }
                    .buttonStyle(.borderless)
                    .help("Look for nearby devices again")
                    .accessibilityLabel("Look for nearby devices again")
                }
            }
            Section {
                Label("Settings", systemImage: "gearshape")
                    .tag(SidebarItem.settings)
            }
        }
        .listStyle(.sidebar)
    }
}

struct DeviceRow: View {
    let name: String
    let symbol: String
    let detail: String
    /// `nil` hides the status dot (an unpaired device).
    let online: Bool?

    var body: some View {
        HStack(spacing: 10) {
            Image(systemName: symbol)
                .frame(width: 20)
                .foregroundStyle(.secondary)
            VStack(alignment: .leading, spacing: 1) {
                Text(name)
                    .lineLimit(1)
                Text(detail)
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
            Spacer(minLength: 4)
            if let online {
                Circle()
                    .fill(online ? Color.green : Color.secondary.opacity(0.35))
                    .frame(width: 7, height: 7)
                    .accessibilityLabel(online ? "Connected" : "Not connected")
            }
        }
    }
}

struct Detail: View {
    @EnvironmentObject private var model: SettingsModel
    let status: Status

    var body: some View {
        switch model.selection {
        case .device(let id):
            if let device = model.device(id) {
                DeviceView(device: device, status: status)
                    // Another device's page starts folded, like this one did.
                    .id(device.id)
            } else {
                HomeView(status: status)
            }
        case .nearby(let id):
            if let device = model.nearbyDevice(id) {
                NearbyView(device: device)
            } else {
                HomeView(status: status)
            }
        case .glide where status.canShareInput == true:
            GlideView(status: status)
        case .transfers:
            TransfersView(transfers: status.transfers ?? [])
        case .settings:
            SettingsView(status: status)
        case .home, .glide, nil:
            HomeView(status: status)
        }
    }
}

/// A page's first row: the device's icon on a disc, its name, a line about it.
struct Header: View {
    let symbol: String
    let tint: Color
    let title: String
    let subtitle: String

    var body: some View {
        HStack(spacing: 14) {
            Image(systemName: symbol)
                .font(.system(size: 24))
                .foregroundStyle(tint)
                .frame(width: 54, height: 54)
                .iconBadge(tint: tint)
            VStack(alignment: .leading, spacing: 3) {
                Text(title)
                    .font(.title2.weight(.semibold))
                    .lineLimit(1)
                Text(subtitle)
                    .foregroundStyle(.secondary)
            }
            Spacer(minLength: 0)
        }
        .padding(.vertical, 4)
    }
}

/// Shown wherever remote control of this Mac is set up while macOS still
/// withholds a permission it needs; the info panel explains the rest.
struct PermissionNotice: View {
    @EnvironmentObject private var model: SettingsModel
    let missing: [Permission]

    var body: some View {
        HStack(spacing: 10) {
            Image(systemName: "exclamationmark.triangle.fill")
                .foregroundStyle(.orange)
            Text("Glide and screen control need \(ListFormatter.localizedString(byJoining: missing.map(\.title))) permission on this Mac.")
                .fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 8)
            Button("Show How…") { model.showingInfo = true }
        }
    }
}

struct TransfersView: View {
    let transfers: [Transfer]

    var body: some View {
        Page {
            TransfersSection(transfers: transfers)
        }
        .navigationTitle("Continuity")
        .navigationSubtitle("Transfers")
    }
}

/// Everything about this Mac rather than one device.
struct SettingsView: View {
    @EnvironmentObject private var model: SettingsModel
    let status: Status
    @State private var confirmingForgetAll = false

    var body: some View {
        Page {
            if !status.missingPermissions.isEmpty {
                PageSection {
                    PermissionNotice(missing: status.missingPermissions)
                }
            }
            PageSection(title: "Syncing") {
                ToggleRow(
                    title: "Pause syncing",
                    detail: "Stops clipboard sync and new connections until you resume. Devices that are already connected stay connected.",
                    isOn: Binding(get: { status.paused }, set: { model.setPaused($0) })
                )
            }
            PageSection(title: "Received Files") {
                ReceivedFilesRow(path: status.receivedFilesDir)
            }
            PageSection(title: "About") {
                HStack(spacing: 12) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Continuity \(status.device.version)")
                        Text("How to use it, what it has done, the permissions it needs, and this Mac's ID.")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    Spacer(minLength: 8)
                    Button("Details") { model.showingInfo = true }
                }
                if status.about?.logFile != nil {
                    HStack(spacing: 12) {
                        VStack(alignment: .leading, spacing: 2) {
                            Text("Something wrong?")
                            Text("Attach the log when you report it.")
                                .font(.caption)
                                .foregroundStyle(.secondary)
                        }
                        Spacer(minLength: 8)
                        Button("Show Log") { model.showLogFile() }
                        Button("Report a Problem") { model.openPage("issues/new") }
                    }
                }
            }
            PageSection {
                Button("Forget All Devices…", role: .destructive) { confirmingForgetAll = true }
                    .disabled(status.devices.isEmpty)
            } footer: {
                Text("Every device will need to be paired again, on both sides.")
            }
        }
        .navigationTitle("Continuity")
        .navigationSubtitle("Settings")
        .confirmationDialog(
            "Forget all \(status.devices.count) paired devices?",
            isPresented: $confirmingForgetAll,
            titleVisibility: .visible
        ) {
            Button("Forget All", role: .destructive) { model.forgetAll() }
        } message: {
            Text("They disconnect now, and each one will need to be paired again from scratch.")
        }
    }
}

/// Which of a phone's apps show their notifications here. It grows with
/// every app that ever sends one, so it's closed until asked for.
private struct NotificationAppRows: View {
    @EnvironmentObject private var model: SettingsModel
    let device: PairedDevice
    let here: String
    @State private var isOpen = false

    var body: some View {
        let apps = device.notificationApps ?? []
        if !apps.isEmpty {
            FoldRow(title: "Apps", detail: notificationAppsSummary(apps), isOpen: $isOpen)
            if isOpen {
                ForEach(apps) { app in
                    ToggleRow(
                        title: app.name,
                        detail: app.muted ? "Not shown on this \(here)" : "Shown",
                        isOn: Binding(
                            get: { !app.muted },
                            set: { model.setNotificationApp(device, app, muted: !$0) }
                        )
                    )
                }
            }
        }
    }
}

struct DeviceView: View {
    @EnvironmentObject private var model: SettingsModel
    let device: PairedDevice
    let status: Status
    @State private var confirmingForget = false
    @State private var confirmingRemoteControl = false
    @State private var confirmingUnlock = false
    @State private var showingAllowed = false

    private var platform: Platform { device.platform ?? .unknown }

    /// "Mac", "PC" or "computer" — what this computer is called in the copy.
    private var here: String {
        switch status.device.platform {
        case .macOS: "Mac"
        case .windows: "PC"
        default: "computer"
        }
    }

    var body: some View {
        Page {
            PageSection {
                HStack(spacing: 10) {
                    Header(
                        symbol: platform.symbol,
                        tint: device.connected ? .green : .secondary,
                        title: device.name,
                        subtitle: device.connected ? "\(platform.displayName) · connected" : "\(platform.displayName) · not connected"
                    )
                    if device.connected {
                        Button("Disconnect") { model.disconnect(device.id) }
                            .secondaryActionStyle()
                    } else {
                        Button("Connect") { model.connect(device.id) }
                            .secondaryActionStyle()
                    }
                }
                DeviceActions(device: device, status: status)
            }
            if let playing = device.nowPlaying {
                PageSection {
                    HStack(spacing: 12) {
                        Image(systemName: "music.note")
                            .font(.title3)
                            .foregroundStyle(Color.accentColor)
                            .frame(width: 26)
                        VStack(alignment: .leading, spacing: 2) {
                            Text(playing.title).lineLimit(1)
                            Text("\(playing.artist.map { "\($0) · " } ?? "")\(playing.isPlaying ? "playing" : "paused") on \(device.name)")
                                .font(.caption)
                                .foregroundStyle(.secondary)
                                .lineLimit(1)
                        }
                        Spacer(minLength: 8)
                        MediaButton(device: device, action: .previous, symbol: "backward.fill", label: "Previous")
                        MediaButton(device: device, action: .playPause, symbol: playing.isPlaying ? "pause.fill" : "play.fill", label: playing.isPlaying ? "Pause" : "Play")
                        MediaButton(device: device, action: .next, symbol: "forward.fill", label: "Next")
                    }
                }
            }
            // Its files on their way, and the last two that finished.
            let theirs = status.transfers(with: device)
            if !theirs.isEmpty {
                PageSection(title: "Transfers") {
                    // One row of the form, not one each: as the page grew, the
                    // form gave looped rows their average height and cut the
                    // taller ones off.
                    VStack(spacing: 10) {
                        ForEach(theirs) { transfer in
                            if transfer.id != theirs.first?.id { Divider() }
                            TransferRow(transfer: transfer)
                        }
                    }
                } footer: {
                    Button("See all transfers") { model.selection = .transfers }
                        .buttonStyle(.link)
                        .foregroundColor(.accentColor)
                }
            }
            if status.canBeControlled || status.canBeUnlocked {
                PageSection {
                    FoldRow(title: "What \(device.name) can do here", detail: status.allowedSummary(device, here: here), isOpen: $showingAllowed)
                    if showingAllowed {
                        if status.canShareInput(with: device), device.platform != .android {
                            ToggleRow(
                                title: "Allow Glide",
                                detail: device.remoteControlAllowed
                                    ? "Included in seeing and controlling this \(here), below."
                                    : "Its mouse and keyboard can come here without asking. It never sees this screen.",
                                isOn: Binding(
                                    get: { device.glideAllowed == true },
                                    set: { model.setGlideAllowed(device, $0) }
                                )
                            )
                            .disabled(device.remoteControlAllowed)
                        }
                        if status.canBeControlled {
                            ToggleRow(
                                title: "See and control this \(here) without asking",
                                detail: device.remoteControlAllowed
                                    ? "\(device.name) can see this screen and use its keyboard and mouse whenever it asks."
                                    : "This \(here) asks you first each time.",
                                isOn: Binding(
                                    get: { device.remoteControlAllowed },
                                    set: { allowed in
                                        if allowed {
                                            confirmingRemoteControl = true
                                        } else {
                                            model.setRemoteControlAllowed(device, false)
                                        }
                                    }
                                )
                            )
                        }
                        if status.canBeUnlocked {
                            ToggleRow(
                                title: "Unlock this \(here)",
                                detail: "You're notified every time it's used. Locking never needs permission.",
                                isOn: Binding(
                                    get: { device.unlockAllowed },
                                    set: { allowed in
                                        if allowed {
                                            confirmingUnlock = true
                                        } else {
                                            model.setUnlockAllowed(device, false)
                                        }
                                    }
                                )
                            )
                        }
                        if status.canBeControlled, !status.missingPermissions.isEmpty {
                            PermissionNotice(missing: status.missingPermissions)
                        }
                    }
                }
            }
            if device.offersNotifications {
                PageSection(title: "Notifications") {
                    ToggleRow(
                        title: "Show \(device.name)'s notifications",
                        detail: device.showNotifications == true
                            ? "For the apps chosen on \(device.name): open Continuity there and choose Notifications."
                            : "Then choose this \(here), and which apps to share, on \(device.name): open Continuity there and choose Notifications.",
                        isOn: Binding(
                            get: { device.showNotifications == true },
                            set: { model.setShowNotifications(device, $0) }
                        )
                    )
                    if device.showNotifications == true {
                        NotificationAppRows(device: device, here: here)
                    }
                }
            }
            PageSection {
                Button("Forget \(device.name)…", role: .destructive) { confirmingForget = true }
            } footer: {
                Text("Paired \(Date(timeIntervalSince1970: TimeInterval(device.pairedAtUnix)).formatted(date: .long, time: .omitted))")
            }
        }
        .takesFiles(for: device)
        .navigationTitle("Continuity")
        .navigationSubtitle(device.name)
        .confirmationDialog("Let \(device.name) control this \(here) without asking?", isPresented: $confirmingRemoteControl, titleVisibility: .visible) {
            Button("Allow") { model.setRemoteControlAllowed(device, true) }
        } message: {
            Text("Whenever it asks, \(device.name) will see this screen and use its keyboard and mouse — no prompt here first. Anyone with \(device.name) unlocked could do the same.")
        }
        .confirmationDialog("Let \(device.name) unlock this \(here)?", isPresented: $confirmingUnlock, titleVisibility: .visible) {
            Button("Allow") { model.setUnlockAllowed(device, true) }
        } message: {
            Text("\(device.name) will be able to unlock this \(here) without its password. Anyone using \(device.name) while it's unlocked could too.")
        }
        .confirmationDialog("Forget \(device.name)?", isPresented: $confirmingForget, titleVisibility: .visible) {
            Button("Forget", role: .destructive) { model.forget(device) }
        } message: {
            Text("It disconnects now and will need to be paired again from scratch.")
        }
    }
}

struct NearbyView: View {
    @EnvironmentObject private var model: SettingsModel
    let device: NearbyDevice

    var body: some View {
        Page {
            PageSection {
                Header(
                    symbol: device.platform.symbol,
                    tint: .accentColor,
                    title: device.name,
                    subtitle: "\(device.platform.displayName) nearby · not paired"
                )
                Button {
                    model.pair(device)
                } label: {
                    Label("Pair…", systemImage: "link")
                }
                .primaryActionStyle()
            } footer: {
                Text(model.pairing.contains(device.id)
                    ? "Compare the codes on both devices, and confirm on each only if they match."
                    : "Pairing shows a code on both devices. Confirm on each only if the codes match.")
            }
        }
        .navigationTitle("Continuity")
        .navigationSubtitle(device.name)
    }
}

/// Files on their way to or from your devices, and the last ones that
/// finished — continuityd keeps every one under way and the 20 most
/// recently finished, newest first.
struct TransfersSection: View {
    let transfers: [Transfer]

    var body: some View {
        PageSection(title: "Transfers") {
            if transfers.isEmpty {
                Text("Drop files on a device to send them. Files you send or receive show up here.")
                    .foregroundStyle(.secondary)
            }
            ForEach(transfers) { transfer in
                TransferRow(transfer: transfer)
            }
        }
    }
}

/// One transfer: what's moving and where, how far along it is, and — once a
/// received file is in — buttons to open it or show it in Finder.
struct TransferRow: View {
    @EnvironmentObject private var model: SettingsModel
    let transfer: Transfer

    var body: some View {
        HStack(spacing: 12) {
            Image(systemName: symbol)
                .font(.title3)
                .foregroundStyle(tint)
                .frame(width: 26)
            VStack(alignment: .leading, spacing: 3) {
                Text(transfer.fileName)
                    .lineLimit(1)
                    .truncationMode(.middle)
                if transfer.state == .active || transfer.state == .stalled {
                    // Stays where it stopped while it waits to pick up again.
                    ProgressView(value: transfer.fraction)
                        .controlSize(.small)
                        .opacity(transfer.state == .stalled ? 0.5 : 1)
                }
                Text(detail)
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                    .truncationMode(.middle)
                if transfer.state == .failed, let reason = transfer.reason {
                    Text(reason)
                        .font(.caption)
                        .foregroundStyle(.red)
                        .fixedSize(horizontal: false, vertical: true)
                        .textSelection(.enabled)
                }
            }
            Spacer(minLength: 8)
            if transfer.canBeOpened {
                Button("Open") { model.openTransfer(transfer, reveal: false) }
                Button("Show in Finder") { model.openTransfer(transfer, reveal: true) }
            }
            if transfer.canBeCancelled {
                Button("Cancel") { model.cancelTransfer(transfer) }
                    .help("Stop sending or receiving \(transfer.fileName)")
            }
        }
    }

    private var symbol: String {
        switch transfer.state {
        case .active, .done: transfer.direction == .sending ? "arrow.up.circle" : "arrow.down.circle"
        case .stalled: "pause.circle"
        case .failed: "exclamationmark.circle"
        }
    }

    private var tint: Color {
        switch transfer.state {
        case .active: .accentColor
        case .stalled: .orange
        case .done: .green
        case .failed: .red
        }
    }

    private var detail: String {
        let sending = transfer.direction == .sending
        let peer = sending ? "To \(transfer.peerName)" : "From \(transfer.peerName)"
        switch transfer.state {
        case .active:
            return "\(peer) · \(bytes(transfer.bytesDone)) of \(bytes(transfer.sizeBytes))"
        case .stalled:
            return "\(peer) · Waiting to reconnect…"
        case .done:
            return sending
                ? "Sent to \(transfer.peerName) · \(bytes(transfer.sizeBytes))"
                : "Received from \(transfer.peerName) · \(bytes(transfer.sizeBytes))"
        case .failed:
            return sending ? "Couldn't send to \(transfer.peerName)" : "Couldn't receive from \(transfer.peerName)"
        }
    }

    private func bytes(_ count: UInt64) -> String {
        ByteCountFormatter.string(fromByteCount: Int64(clamping: count), countStyle: .file)
    }
}

/// Where received files go, with buttons to pick another folder or show
/// this one in Finder.
struct ReceivedFilesRow: View {
    @EnvironmentObject private var model: SettingsModel
    let path: String

    var body: some View {
        HStack(spacing: 12) {
            VStack(alignment: .leading, spacing: 2) {
                Text("Received files")
                Text(abbreviatingHome(path))
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                    .truncationMode(.middle)
                    .textSelection(.enabled)
            }
            Spacer(minLength: 8)
            Button("Change…") { model.chooseReceivedFilesDir() }
            Button("Open") { model.openReceivedFilesDir() }
        }
    }
}

struct NotRunningView: View {
    @EnvironmentObject private var model: SettingsModel

    var body: some View {
        VStack(spacing: 14) {
            Image(systemName: "bolt.horizontal.circle")
                .font(.system(size: 44))
                .foregroundStyle(.secondary)
            if case .unavailable(let reason) = model.connection {
                Text(reason)
                    .font(.title3.weight(.semibold))
                Text("Your devices appear here once it's running.")
                    .foregroundStyle(.secondary)
                Button("Open Continuity") { model.openContinuity() }
                    .primaryActionStyle()
            } else {
                Text("Connecting to Continuity…")
                    .font(.title3.weight(.semibold))
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .padding(40)
    }
}
