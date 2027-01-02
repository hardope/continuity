import SwiftUI
import UniformTypeIdentifiers

// Home: a card for each device, or, before there is one, how to add it. And
// what it shares with a device's own page: the buttons, and taking files
// dropped on a device.

struct HomeView: View {
    @EnvironmentObject private var model: SettingsModel
    let status: Status

    var body: some View {
        ScrollView {
            Group {
                if status.devices.isEmpty {
                    FirstDeviceView(status: status)
                } else {
                    cards
                }
            }
            .padding(24)
            .frame(maxWidth: 900, alignment: .leading)
            .frame(maxWidth: .infinity)
        }
        .background(Color(nsColor: .windowBackgroundColor))
        .navigationTitle("Continuity")
        .navigationSubtitle(status.device.name)
    }

    private var summary: String {
        if status.paused { return "Syncing is paused" }
        switch status.devices.filter(\.connected).count {
        case 0: return "No device is connected"
        case 1: return "Clipboard syncing with 1 device"
        case let count: return "Clipboard syncing with \(count) devices"
        }
    }

    private var cards: some View {
        VStack(alignment: .leading, spacing: 18) {
            VStack(alignment: .leading, spacing: 2) {
                Text(status.device.name).font(.title.weight(.semibold)).lineLimit(1)
                Text(summary).foregroundStyle(.secondary)
            }
            if !status.missingPermissions.isEmpty {
                PermissionNotice(missing: status.missingPermissions)
                    .padding(12)
                    .cardBackground()
            }
            LazyVGrid(columns: [GridItem(.adaptive(minimum: 250), spacing: 14, alignment: .top)], spacing: 14) {
                ForEach(status.devices) { DeviceCard(device: $0, status: status) }
                ForEach(status.nearby) { NearbyCard(device: $0) }
            }
            HStack(spacing: 8) {
                Image(systemName: "folder")
                Text("Files arrive in \(abbreviatingHome(status.receivedFilesDir))")
                    .lineLimit(1)
                    .truncationMode(.middle)
                Spacer(minLength: 8)
                Button("Open Folder") { model.openReceivedFilesDir() }
            }
            .font(.callout)
            .foregroundStyle(.secondary)
        }
    }
}

extension View {
    func cardBackground(dashed: Bool = false) -> some View {
        background(RoundedRectangle(cornerRadius: 11).fill(Color(nsColor: .controlBackgroundColor).opacity(dashed ? 0 : 1)))
            .overlay(RoundedRectangle(cornerRadius: 11).strokeBorder(
                dashed ? Color.secondary.opacity(0.6) : Color(nsColor: .separatorColor),
                style: StrokeStyle(lineWidth: 1, dash: dashed ? [5, 4] : [])
            ))
    }
}

/// The layout both kinds of card have.
private struct Card<Middle: View, Buttons: View>: View {
    let symbol: String
    let tint: Color
    let name: String
    let detail: String
    var dashed = false
    let open: () -> Void
    @ViewBuilder var middle: Middle
    @ViewBuilder var buttons: Buttons

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Button(action: open) {
                HStack(spacing: 11) {
                    Image(systemName: symbol)
                        .font(.system(size: 18))
                        .foregroundStyle(tint)
                        .frame(width: 40, height: 40)
                        .iconBadge(tint: tint)
                    VStack(alignment: .leading, spacing: 1) {
                        Text(name).font(.headline).lineLimit(1)
                        Text(detail).font(.callout).foregroundStyle(.secondary).lineLimit(1)
                    }
                    Spacer(minLength: 0)
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .help("Open \(name)'s page")
            VStack(alignment: .leading, spacing: 9) { middle }
                .font(.callout)
                .frame(maxWidth: .infinity, minHeight: 50, alignment: .leading)
            Spacer(minLength: 0)
            HStack(spacing: 8) { buttons }
        }
        .padding(15)
        .frame(minHeight: 176)
        .cardBackground(dashed: dashed)
    }
}

struct DeviceCard: View {
    @EnvironmentObject private var model: SettingsModel
    let device: PairedDevice
    let status: Status

    var body: some View {
        let platform = device.platform ?? .unknown
        Card(
            symbol: platform.symbol,
            tint: device.connected ? .green : .secondary,
            name: device.name,
            detail: "\(platform.displayName) · \(device.connected ? "connected" : "not connected")",
            open: { model.selection = .device(device.id) }
        ) {
            if device.connected {
                doing
            } else {
                Text("Files can be sent when it's back.").foregroundStyle(.secondary)
            }
        } buttons: {
            if device.connected {
                Button("Send Files…") { model.sendFiles(to: device) }
                    .primaryActionStyle()
                    .fixedSize()
                if status.canControl(device) {
                    Button("See Its Screen") { model.requestRemoteControl(device) }
                        .secondaryActionStyle()
                        .fixedSize()
                }
            } else {
                Button { model.connect(device.id) } label: { Label("Try Again", systemImage: "arrow.clockwise") }
                    .secondaryActionStyle()
            }
        }
        .takesFiles(for: device)
    }

    @ViewBuilder
    private var doing: some View {
        if let playing = device.nowPlaying {
            HStack(spacing: 8) {
                Image(systemName: "music.note").foregroundStyle(.secondary).frame(width: 16)
                Text([playing.title, playing.artist].compactMap { $0 }.joined(separator: " · ")).lineLimit(1)
                Spacer(minLength: 4)
                MediaButton(device: device, action: .playPause, symbol: playing.isPlaying ? "pause.fill" : "play.fill", label: "\(playing.isPlaying ? "Pause" : "Play") \(playing.title)")
            }
        }
        let moving = (status.transfers ?? []).filter { $0.peerName == device.name && $0.canBeCancelled }
        if let transfer = moving.first {
            VStack(alignment: .leading, spacing: 4) {
                HStack(spacing: 8) {
                    Text("\(transfer.direction == .sending ? "Sending" : "Receiving") \(transfer.fileName)")
                        .lineLimit(1)
                        .truncationMode(.middle)
                    Spacer(minLength: 0)
                    Text(transfer.state == .stalled ? "waiting" : "\(Int(transfer.fraction * 100))%")
                        .monospacedDigit()
                        .foregroundStyle(.secondary)
                        .fixedSize()
                }
                ProgressView(value: transfer.fraction)
                    .controlSize(.small)
                    .opacity(transfer.state == .stalled ? 0.5 : 1)
            }
            if moving.count > 1 {
                Button("\(moving.count - 1) more on the way") { model.selection = .transfers }
                    .buttonStyle(.link)
            }
        }
        if let glide = status.glideBrief(device) {
            HStack(spacing: 8) {
                Image(systemName: "cursorarrow.motionlines").foregroundStyle(.secondary).frame(width: 16)
                Text("Glide: \(glide.prefix(1).lowercased() + glide.dropFirst())").lineLimit(1)
            }
        }
    }
}

private struct NearbyCard: View {
    @EnvironmentObject private var model: SettingsModel
    let device: NearbyDevice

    var body: some View {
        Card(
            symbol: device.platform.symbol, tint: .accentColor, name: device.name, detail: "Nearby · not paired", dashed: true,
            open: { model.selection = .nearby(device.id) }
        ) {
            Text(model.pairing.contains(device.id) ? "Compare the codes on both devices." : "Pair it to share the clipboard and files.")
                .foregroundStyle(.secondary)
        } buttons: {
            Button { model.pair(device) } label: { Label("Pair…", systemImage: "link") }
                .secondaryActionStyle()
        }
    }
}

struct MediaButton: View {
    @EnvironmentObject private var model: SettingsModel
    let device: PairedDevice
    let action: SettingsModel.MediaAction
    let symbol: String
    let label: String

    var body: some View {
        Button { model.media(action, on: device) } label: {
            Image(systemName: symbol)
                .font(.system(size: 11))
                .frame(width: 27, height: 27)
                .background(Circle().fill(Color.primary.opacity(0.1)))
                .contentShape(Circle())
        }
        .buttonStyle(.plain)
        .help(label)
        .accessibilityLabel(label)
    }
}

extension Status {
    /// Where a placed device is and how Glide is doing with it: "On the
    /// left, ready".
    func glideBrief(_ device: PairedDevice) -> String? {
        guard canShareInput == true, let edge = device.sharedEdge else { return nil }
        let place = switch edge {
        case .left: "On the left"
        case .right: "On the right"
        case .top: "Above"
        case .bottom: "Below"
        }
        if glideEnabled == false { return "\(place), Glide is off" }
        guard let label = device.glideState?.label, !label.isEmpty else { return place }
        return "\(place), \(label.lowercased())"
    }

    /// What a device is allowed to do on this computer without asking.
    func allowedSummary(_ device: PairedDevice, here: String) -> String {
        var can: [String] = []
        if canShareInput(with: device), device.platform != .android, device.glideAllowed == true || device.remoteControlAllowed {
            can.append("use its mouse here")
        }
        if canBeControlled, device.remoteControlAllowed { can.append("see and control this screen") }
        if canBeUnlocked, device.unlockAllowed { can.append("unlock this \(here)") }
        return can.isEmpty ? "Nothing without asking you first" : "It can \(ListFormatter.localizedString(byJoining: can)) without asking"
    }
}

/// What to do with a device, big, at the top of its page.
struct DeviceActions: View {
    @EnvironmentObject private var model: SettingsModel
    let device: PairedDevice
    let status: Status

    var body: some View {
        HStack(spacing: 10) {
            ActionTile(title: "Send Files…", detail: device.connected ? "Or drop them on this page" : "When it's connected", symbol: "paperplane", prominent: true) {
                model.sendFiles(to: device)
            }
            .disabled(!device.connected)
            if status.canEverControl(device) {
                ActionTile(title: "See Its Screen", detail: screenDetail, symbol: "rectangle.inset.filled.and.cursorarrow") {
                    model.requestRemoteControl(device)
                }
                .disabled(!status.canControl(device))
            }
            if status.glideDevices.contains(where: { $0.id == device.id }) {
                ActionTile(title: "Glide", detail: status.glideBrief(device) ?? "Choose where it sits", symbol: "cursorarrow.motionlines") {
                    model.openGlide(for: device)
                }
            }
        }
        .padding(.vertical, 2)
    }

    private var screenDetail: String {
        if status.controllingDevice == device.id { return "Open now" }
        if status.controllingDevice != nil { return "Close the other screen first" }
        return device.connected ? "Opens in a window here" : "When it's connected"
    }
}

private struct ActionTile: View {
    @Environment(\.isEnabled) private var isEnabled
    let title: String
    let detail: String
    let symbol: String
    var prominent = false
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            VStack(spacing: 4) {
                Image(systemName: symbol)
                    .font(.system(size: 20))
                    .foregroundStyle(prominent ? Color.white : .accentColor)
                    .frame(height: 26)
                Text(title).font(.headline)
                Text(detail).font(.caption).opacity(0.8).multilineTextAlignment(.center)
            }
            .foregroundStyle(prominent ? Color.white : .primary)
            .padding(.horizontal, 6)
            .frame(height: 96)
            .frame(maxWidth: .infinity)
            .background(RoundedRectangle(cornerRadius: 10).fill(prominent ? Color.accentColor : Color.primary.opacity(0.06)))
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .opacity(isEnabled ? 1 : 0.45)
    }
}

// MARK: Dropping files

extension View {
    /// Files dropped here are sent to `device`.
    func takesFiles(for device: PairedDevice) -> some View {
        modifier(FileDrop(device: device))
    }
}

private struct FileDrop: ViewModifier {
    @EnvironmentObject private var model: SettingsModel
    let device: PairedDevice
    @State private var targeted = false

    func body(content: Content) -> some View {
        content
            .overlay {
                if targeted {
                    RoundedRectangle(cornerRadius: 11)
                        .strokeBorder(device.connected ? Color.accentColor : .orange, style: StrokeStyle(lineWidth: 2.5, dash: device.connected ? [] : [6, 4]))
                        .background(RoundedRectangle(cornerRadius: 11).fill(Color.accentColor.opacity(device.connected ? 0.14 : 0)))
                        .allowsHitTesting(false)
                }
            }
            .onDrop(of: [.fileURL], isTargeted: $targeted) { providers in
                guard device.connected else {
                    model.problem = Problem(message: "\(device.name) isn't connected right now.")
                    return false
                }
                Task { @MainActor in
                    var files: [URL] = []
                    for provider in providers {
                        if let file = await provider.fileURL() { files.append(file) }
                    }
                    if !files.isEmpty { model.send(files, to: device) }
                }
                return true
            }
    }
}

extension NSItemProvider {
    func fileURL() async -> URL? {
        await withCheckedContinuation { done in
            _ = loadObject(ofClass: URL.self) { url, _ in done.resume(returning: url) }
        }
    }
}

// MARK: The first device

private struct FirstDeviceView: View {
    @EnvironmentObject private var model: SettingsModel
    let status: Status
    @State private var kind = Kind.android

    private enum Kind: String, CaseIterable {
        case android = "Android", mac = "Mac", windows = "Windows", linux = "Linux"

        var file: String {
            switch self {
            case .android: "continuity-android.apk"
            case .mac: "continuity-macos.dmg"
            case .windows: "continuity-windows-setup.exe"
            case .linux: "continuity-linux.deb"
            }
        }
    }

    private static let releases = "github.com/hardope/continuity/releases/latest"

    var body: some View {
        VStack(alignment: .leading, spacing: 18) {
            HStack(spacing: 14) {
                Image(nsImage: NSApplication.shared.applicationIconImage).resizable().frame(width: 56, height: 56)
                VStack(alignment: .leading, spacing: 2) {
                    Text("Add your first device").font(.title.weight(.semibold))
                    Text("Copy on one, paste on the other. Send files between them. No account needed.")
                        .foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            VStack(spacing: 0) {
                Step(number: 1, title: "Install Continuity on your other device", detail: "What is it?") {
                    Picker("Your other device", selection: $kind) {
                        ForEach(Kind.allCases, id: \.self) { Text($0.rawValue) }
                    }
                    .pickerStyle(.segmented)
                    .labelsHidden()
                    .fixedSize()
                    HStack(spacing: 10) {
                        VStack(alignment: .leading, spacing: 2) {
                            Text("Get \(kind.file)")
                            Text(Self.releases).font(.caption).foregroundStyle(.secondary).textSelection(.enabled)
                        }
                        Spacer(minLength: 8)
                        Button("Copy Link") { model.copyToPasteboard("https://\(Self.releases)") }
                        Button("Open") { model.openPage("releases/latest") }
                    }
                }
                Divider()
                Step(number: 2, title: "Put both on the same Wi-Fi", detail: "Nothing goes through the internet, so they have to share a network.") {}
                Divider()
                Step(number: 3, title: "Pair them", detail: "Both show the same 6-digit code. Say yes on each.") {
                    ForEach(status.nearby) { device in
                        HStack(spacing: 10) {
                            Image(systemName: device.platform.symbol).font(.title2).foregroundStyle(Color.accentColor).frame(width: 28)
                            VStack(alignment: .leading, spacing: 2) {
                                Text(device.name).fontWeight(.semibold)
                                Text(model.pairing.contains(device.id) ? "Compare the codes, and say yes on both if they match." : "\(device.platform.displayName), found nearby")
                                    .font(.caption)
                                    .foregroundStyle(.secondary)
                            }
                            Spacer(minLength: 8)
                            Button { model.pair(device) } label: { Label("Pair…", systemImage: "link") }
                                .primaryActionStyle()
                        }
                    }
                    if status.nearby.isEmpty {
                        HStack(spacing: 10) {
                            Text("Looking for it. It appears here once Continuity is open on it.")
                                .foregroundStyle(.secondary)
                                .fixedSize(horizontal: false, vertical: true)
                            Spacer(minLength: 8)
                            Button("Look Again") { model.refreshNearby() }
                        }
                    }
                }
            }
            .cardBackground()
            if ProcessInfo.processInfo.operatingSystemVersion.majorVersion >= 15 {
                Label("Not showing up? Allow Continuity under System Settings → Privacy & Security → Local Network.", systemImage: "exclamationmark.triangle")
                    .font(.callout)
                    .foregroundStyle(.secondary)
            }
        }
    }
}

private struct Step<Content: View>: View {
    let number: Int
    let title: String
    let detail: String
    @ViewBuilder var content: Content

    var body: some View {
        HStack(alignment: .top, spacing: 14) {
            Text("\(number)")
                .fontWeight(.bold)
                .foregroundStyle(.white)
                .frame(width: 28, height: 28)
                .background(Circle().fill(Color.accentColor))
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 10) {
                VStack(alignment: .leading, spacing: 2) {
                    Text(title).font(.headline)
                    Text(detail).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
                }
                content
            }
            Spacer(minLength: 0)
        }
        .padding(16)
    }
}
