import SwiftUI

// Glide — one mouse and keyboard across the devices on a desk. The page with
// the map of who sits where, the smaller picker on a device's own page, and
// the short introduction shown the first time.

extension ScreenEdge {
    /// "Left", "Right", "Above", "Below": a side as it's labelled on the map.
    var side: String {
        switch self {
        case .left: "Left"
        case .right: "Right"
        case .top: "Above"
        case .bottom: "Below"
        }
    }

    /// "left of this Mac", for VoiceOver.
    func relation(to here: String) -> String {
        switch self {
        case .left: "left of \(here)"
        case .right: "right of \(here)"
        case .top: "above \(here)"
        case .bottom: "below \(here)"
        }
    }

    /// One step this way, in view coordinates.
    var direction: CGVector {
        switch self {
        case .left: CGVector(dx: -1, dy: 0)
        case .right: CGVector(dx: 1, dy: 0)
        case .top: CGVector(dx: 0, dy: -1)
        case .bottom: CGVector(dx: 0, dy: 1)
        }
    }
}

extension GlideState {
    /// What a tile on the map says.
    var label: String {
        switch self {
        case .ready: "Ready"
        case .over: "Mouse is here"
        case .oneWay: "One way"
        case .waiting: "Waiting"
        case .declined: "Said no"
        case .blocked: "Can't yet"
        case .paused: "Screen is open"
        case .notConnected: "Not connected"
        case .unknown: ""
        }
    }

    var tint: Color {
        switch self {
        case .ready, .over: .green
        case .oneWay, .waiting, .declined, .blocked: .orange
        case .paused, .notConnected, .unknown: .secondary
        }
    }

    /// Whether asking again could change it.
    var canAskAgain: Bool { self == .declined || self == .blocked || self == .waiting }
}

/// What to say about one device and Glide, in a sentence or two.
func glideHint(_ device: PairedDevice, in status: Status) -> String {
    let name = device.name
    guard let edge = device.sharedEdge else {
        return "\(name) isn't placed. Drag it next to this Mac, or click the side it's on."
    }
    if status.glideEnabled == false {
        return "Glide is off, so the mouse stays on this Mac. Your layout is kept."
    }
    if let problem = status.glideProblem {
        return "Glide can't start on this Mac: \(problem)"
    }
    let how = "Push the mouse past the \(edge.rawValue) edge of this screen to use \(name). To come back, push the other way or press Control twice."
    switch device.glideState ?? .unknown {
    case .ready: return device.glideDetail.map { "\(how) \($0)" } ?? how
    case .over: return "Your mouse and keyboard are on \(name). Press Control twice to bring them back."
    case .oneWay: return "\(how) \(name)'s own mouse can't come here: another device is already on that side of it."
    case .waiting: return "Waiting for a yes. Look for the question on \(name)."
    case .declined: return "\(name) said no to Glide."
    case .blocked: return device.glideDetail ?? "\(name) can't use Glide right now."
    case .paused: return "\(name)'s screen is open. Glide carries on when you close it."
    case .notConnected: return "\(name) isn't connected. Glide starts by itself when it is."
    case .unknown: return how
    }
}

/// The arrow that shows the way across.
private struct Pointer: View {
    var body: some View {
        Image(systemName: "cursorarrow")
            .font(.system(size: 19, weight: .semibold))
            .foregroundStyle(.white)
            .shadow(color: .black.opacity(0.9), radius: 1.5)
            .accessibilityHidden(true)
    }
}

/// A pointer going from this Mac to the device at `edge` and back, over and
/// over. Still, halfway across, when motion is reduced.
private struct CrossingPointer: View {
    let edge: ScreenEdge
    /// How far apart the two screens' middles are, by axis.
    let distance: CGSize
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        if reduceMotion {
            pointer(at: 0.5)
        } else {
            TimelineView(.animation) { context in
                pointer(at: Self.progress(context.date.timeIntervalSinceReferenceDate))
            }
        }
    }

    private func pointer(at progress: Double) -> some View {
        Pointer()
            .offset(x: edge.direction.dx * distance.width * progress, y: edge.direction.dy * distance.height * progress)
            .allowsHitTesting(false)
    }

    /// 0 here, 1 there: a pause at each end, and an eased move between.
    private static func progress(_ time: TimeInterval) -> Double {
        let t = time.truncatingRemainder(dividingBy: 4.6) / 4.6
        func ease(_ x: Double) -> Double { x * x * (3 - 2 * x) }
        switch t {
        case ..<0.15: return 0
        case ..<0.42: return ease((t - 0.15) / 0.27)
        case ..<0.62: return 1
        case ..<0.9: return 1 - ease((t - 0.62) / 0.28)
        default: return 0
        }
    }
}

/// This Mac, drawn as a screen.
private struct HereTile: View {
    let name: String
    var body: some View {
        VStack(spacing: 1) {
            Text(name).font(.callout.weight(.semibold)).lineLimit(1)
            Text("This Mac").font(.caption)
        }
        .foregroundStyle(.white)
        .padding(.horizontal, 8)
        // Low, so the pointer that starts at the top doesn't cover the name.
        .padding(.bottom, 7)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottom)
        .background(RoundedRectangle(cornerRadius: 9).fill(Color(red: 0.13, green: 0.33, blue: 0.66)))
        .overlay(RoundedRectangle(cornerRadius: 9).strokeBorder(.black.opacity(0.55), lineWidth: 2.5))
        .accessibilityElement(children: .combine)
    }
}

/// An edge a device can go to.
private struct EmptySide: View {
    let title: String
    var highlighted = false
    /// Another device is there, which would trade places.
    var taken = false
    var body: some View {
        Text(title)
            .font(.callout)
            .lineLimit(2)
            .multilineTextAlignment(.center)
            .padding(.horizontal, 6)
            .foregroundStyle(highlighted ? Color.accentColor : .secondary)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(RoundedRectangle(cornerRadius: 9).fill(Color.accentColor.opacity(highlighted ? 0.16 : 0)))
            .overlay(
                RoundedRectangle(cornerRadius: 9)
                    .strokeBorder(highlighted ? Color.accentColor : Color.secondary.opacity(taken ? 0.4 : 0.55), style: StrokeStyle(lineWidth: taken ? 1 : 1.5, dash: taken ? [] : [5, 4]))
            )
            .contentShape(Rectangle())
    }
}

/// A device on the map.
private struct DeviceTile: View {
    let device: PairedDevice
    let selected: Bool
    let glideOn: Bool
    let placed: Bool

    var body: some View {
        HStack(spacing: 6) {
            Image(systemName: (device.platform ?? .unknown).symbol)
            VStack(alignment: .leading, spacing: 1) {
                Text(device.name)
                    .font(.callout.weight(.medium))
                    .lineLimit(placed ? 2 : 1)
                if placed, glideOn, let state = device.glideState, !state.label.isEmpty {
                    HStack(spacing: 4) {
                        Circle().fill(state.tint).frame(width: 6, height: 6)
                        Text(state.label).font(.caption).foregroundStyle(.secondary).lineLimit(1)
                    }
                }
            }
        }
        .padding(.horizontal, 8)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(RoundedRectangle(cornerRadius: 9).fill(Color(nsColor: .controlBackgroundColor)))
        .overlay(
            RoundedRectangle(cornerRadius: 9)
                .strokeBorder(selected ? Color.accentColor : Color.secondary.opacity(0.45), lineWidth: selected ? 2.5 : 1)
        )
        .contentShape(Rectangle())
    }
}

/// Where everything on the map goes, for a given width.
struct GlideMapLayout {
    static let designWidth: CGFloat = 520
    static let perRow = 4
    let width: CGFloat
    let waiting: Int

    private var k: CGFloat { min(1, width / Self.designWidth) }
    private var middle: CGFloat { width / 2 }
    var here: CGRect { rect(CGPoint(x: middle, y: 150 * k), 150, 92) }
    var distance: CGSize { CGSize(width: 143 * k, height: 92 * k) }
    private var trayTop: CGFloat { 300 * k + 24 }
    var trayLabelY: CGFloat { trayTop - 14 }
    var height: CGFloat { trayTop + CGFloat(max(1, (waiting + Self.perRow - 1) / Self.perRow)) * 48 }

    func side(_ edge: ScreenEdge) -> CGRect {
        let d = edge.direction
        return rect(CGPoint(x: middle + d.dx * 143 * k, y: (150 + d.dy * 92) * k), 124, 80)
    }

    func tray(_ index: Int) -> CGRect {
        let cell = width / CGFloat(Self.perRow)
        let row = CGFloat(index / Self.perRow), column = CGFloat(index % Self.perRow)
        return CGRect(x: column * cell + 4, y: trayTop + row * 48 + 4, width: cell - 8, height: 40)
    }

    /// The side a device let go of at `point` lands on, if it's near one.
    func side(near point: CGPoint) -> ScreenEdge? {
        func gap(_ edge: ScreenEdge) -> CGFloat {
            let r = side(edge)
            return hypot(point.x - r.midX, point.y - r.midY)
        }
        guard let nearest = ScreenEdge.allCases.min(by: { gap($0) < gap($1) }), gap(nearest) < 92 * k else { return nil }
        return nearest
    }

    private func rect(_ center: CGPoint, _ w: CGFloat, _ h: CGFloat) -> CGRect {
        CGRect(x: center.x - w * k / 2, y: center.y - h * k / 2, width: w * k, height: h * k)
    }
}

/// The desk: this Mac in the middle, devices at its edges, the rest below.
/// Drag a device to a side or off the desk; or choose one and click a side.
struct GlideMap: View {
    @EnvironmentObject private var model: SettingsModel
    let status: Status
    @Binding var selected: String?
    @State private var drag: (id: String, at: CGPoint)?
    @State private var width: CGFloat = GlideMapLayout.designWidth

    private var devices: [PairedDevice] { status.glideDevices }
    private var waiting: [PairedDevice] { devices.filter { $0.sharedEdge == nil } }
    private var layout: GlideMapLayout { GlideMapLayout(width: width, waiting: waiting.count) }
    private var glideOn: Bool { status.glideEnabled != false }

    var body: some View {
        let layout = layout
        let over = drag.flatMap { layout.side(near: $0.at) }
        ZStack(alignment: .topLeading) {
            ForEach(ScreenEdge.allCases, id: \.self) { edge in
                if over == edge || !devices.contains(where: { $0.sharedEdge == edge && $0.id != drag?.id }) {
                    Button { place(at: edge) } label: {
                        EmptySide(title: over == edge ? "Drop here" : edge.side, highlighted: over == edge)
                    }
                    .buttonStyle(.plain)
                    .disabled(target == nil)
                    .accessibilityLabel(target.map { "Place \($0.name) \(edge.relation(to: "this Mac"))" } ?? edge.side)
                    .frame(at: layout.side(edge))
                }
            }
            HereTile(name: status.device.name).frame(at: layout.here)
            Text(waiting.isEmpty ? "Everything is placed. Drag one here to take it off." : "Not placed yet")
                .font(.caption)
                .foregroundStyle(.secondary)
                .frame(at: CGRect(x: 4, y: layout.trayLabelY, width: layout.width - 8, height: 16), alignment: .leading)
            ForEach(devices) { device in
                tile(device, in: layout)
            }
            if glideOn, drag == nil, let edge = devices.first(where: { $0.id == selected })?.sharedEdge {
                CrossingPointer(edge: edge, distance: layout.distance)
                    .frame(at: layout.here.offsetBy(dx: 0, dy: -layout.here.height * 0.28))
            }
        }
        .frame(maxWidth: .infinity, alignment: .topLeading)
        .frame(height: layout.height, alignment: .topLeading)
        .coordinateSpace(name: "glide-map")
        .background(GeometryReader { proxy in
            Color.clear
                .onAppear { width = proxy.size.width }
                .onChange(of: proxy.size.width) { width = $0 }
        })
        .opacity(glideOn ? 1 : 0.5)
    }

    private func tile(_ device: PairedDevice, in layout: GlideMapLayout) -> some View {
        let home = device.sharedEdge.map { layout.side($0) } ?? layout.tray(waiting.firstIndex(of: device) ?? 0)
        let dragged = drag?.id == device.id ? drag : nil
        let frame = dragged.map { CGRect(x: $0.at.x - home.width / 2, y: $0.at.y - home.height / 2, width: home.width, height: home.height) } ?? home
        return Button { selected = device.id } label: {
            DeviceTile(device: device, selected: selected == device.id, glideOn: glideOn, placed: device.sharedEdge != nil)
        }
        .buttonStyle(.plain)
        .accessibilityLabel(device.name)
        .accessibilityValue(device.sharedEdge.map { "\($0.relation(to: "this Mac")), \(device.glideState?.label ?? "")" } ?? "not placed")
        .accessibilityAddTraits(selected == device.id ? .isSelected : [])
        .frame(at: frame)
        .zIndex(dragged == nil ? 1 : 2)
        .highPriorityGesture(
            DragGesture(minimumDistance: 5, coordinateSpace: .named("glide-map"))
                .onChanged { value in
                    selected = device.id
                    drag = (device.id, value.location)
                }
                .onEnded { value in
                    drag = nil
                    let edge = layout.side(near: value.location)
                    if edge != device.sharedEdge { model.setSharedEdge(device, edge) }
                }
        )
    }

    /// Who a click on an empty side places: the selected device, else the
    /// only one there is to place.
    private var target: PairedDevice? {
        devices.first { $0.id == selected } ?? (waiting.count == 1 ? waiting.first : nil)
    }

    private func place(at edge: ScreenEdge) {
        guard let device = target else { return }
        selected = device.id
        model.setSharedEdge(device, edge)
    }
}

private extension View {
    /// Puts the view exactly at `rect` of a top-leading `ZStack`.
    func frame(at rect: CGRect, alignment: Alignment = .center) -> some View {
        frame(width: rect.width, height: rect.height, alignment: alignment).offset(x: rect.minX, y: rect.minY)
    }
}

/// The Glide page.
struct GlideView: View {
    @EnvironmentObject private var model: SettingsModel
    let status: Status
    private var device: PairedDevice? { status.glideDevices.first { $0.id == model.glideDevice } }

    var body: some View {
        Page {
            PageSection {
                ToggleRow(
                    title: "Glide",
                    detail: "One mouse and keyboard for everything on your desk. Put each device where it really sits, then push the mouse past that edge.",
                    isOn: Binding(get: { status.glideEnabled != false }, set: { model.setGlideEnabled($0) })
                )
            }
            if let problem = status.glideProblem, status.glideEnabled != false {
                PageSection {
                    VStack(alignment: .leading, spacing: 8) {
                        Label("Glide can't start on this Mac: \(problem)", systemImage: "exclamationmark.triangle.fill")
                            .foregroundStyle(.orange)
                            .fixedSize(horizontal: false, vertical: true)
                        if status.missingPermissions.contains(.accessibility) {
                            Button("Open System Settings…") { model.requestPermission(.accessibility) }
                        }
                    }
                }
            }
            PageSection {
                if status.glideDevices.isEmpty {
                    Text("Pair a computer or an Android phone, and it appears here to be placed.")
                        .foregroundStyle(.secondary)
                } else {
                    GlideMap(status: status, selected: $model.glideDevice)
                    if let device {
                        GlideStatusRow(device: device, status: status)
                    }
                }
            } footer: {
                HStack(alignment: .firstTextBaseline) {
                    Text("Placing a computer also lets its own mouse come here the same way. Neither sees the other's screen.")
                        .font(.caption)
                        .multilineTextAlignment(.leading)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                    Spacer(minLength: 12)
                    Button("Show Me How") { model.showingGlideSetup = true }
                        .disabled(status.glideDevices.isEmpty)
                }
            }
            if let cue = status.glideCue {
                PageSection {
                    VStack(alignment: .leading, spacing: 8) {
                        VStack(alignment: .leading, spacing: 2) {
                            Text("Light up the edge when the mouse crosses")
                            Text("A short glow on this screen. The first few times, it also says how to come back.")
                                .font(.caption)
                                .foregroundStyle(.secondary)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                        Picker("Light up the edge when the mouse crosses", selection: Binding(get: { cue }, set: { model.setGlideCue($0) })) {
                            Text("Always").tag(GlideCue.always)
                            Text("First few times").tag(GlideCue.firstFew)
                            Text("Never").tag(GlideCue.never)
                        }
                        .pickerStyle(.segmented)
                        .labelsHidden()
                        .fixedSize()
                    }
                }
            }
        }
        .navigationTitle("Continuity")
        .navigationSubtitle("Glide")
        .onAppear {
            model.glideDevice = device?.id ?? status.firstGlideDevice?.id
            if status.glideSetupSeen == false, !status.glideDevices.isEmpty {
                model.showingGlideSetup = true
            }
        }
    }
}

/// What's going on with one device, and what can be done about it.
struct GlideStatusRow: View {
    @EnvironmentObject private var model: SettingsModel
    let device: PairedDevice
    let status: Status

    var body: some View {
        HStack(alignment: .center, spacing: 12) {
            Text(glideHint(device, in: status))
                .font(.callout)
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading)
            if device.sharedEdge != nil {
                if status.glideEnabled != false, device.glideState?.canAskAgain == true {
                    Button("Ask Again") { model.askForGlide(device) }
                }
                Button("Remove") { model.setSharedEdge(device, nil) }
                    .help("Take \(device.name) off the layout")
            }
        }
    }
}

/// Which side of this Mac one device is on, for its own page.
struct GlidePicker: View {
    @EnvironmentObject private var model: SettingsModel
    let device: PairedDevice
    let status: Status
    /// Chooses a side; by default that places the device.
    var edge: ScreenEdge?
    var choose: ((ScreenEdge) -> Void)?

    private let here = CGSize(width: 112, height: 68)
    private let side = CGSize(width: 104, height: 56)

    var body: some View {
        let distance = CGSize(width: here.width / 2 + side.width / 2 + 8, height: here.height / 2 + side.height / 2 + 8)
        ZStack {
            HereTile(name: status.device.name).frame(width: here.width, height: here.height)
            ForEach(ScreenEdge.allCases, id: \.self) { option in
                let other = status.glideDevices.first { $0.sharedEdge == option && $0.id != device.id }
                Button {
                    if let choose { choose(option) } else { model.setSharedEdge(device, option) }
                } label: {
                    if edge == option {
                        Text(device.name)
                            .font(.callout.weight(.medium))
                            .lineLimit(2)
                            .multilineTextAlignment(.center)
                            .padding(.horizontal, 6)
                            .frame(maxWidth: .infinity, maxHeight: .infinity)
                            .background(RoundedRectangle(cornerRadius: 9).fill(Color(nsColor: .controlBackgroundColor)))
                            .overlay(RoundedRectangle(cornerRadius: 9).strokeBorder(Color.accentColor, lineWidth: 2.5))
                            .contentShape(Rectangle())
                    } else {
                        EmptySide(title: other?.name ?? option.side, taken: other != nil)
                    }
                }
                .buttonStyle(.plain)
                .help(other.map { "\($0.name) is here now" } ?? "")
                .accessibilityLabel("\(device.name) is \(option.relation(to: "this Mac"))")
                .accessibilityAddTraits(edge == option ? .isSelected : [])
                .frame(width: side.width, height: side.height)
                .offset(x: option.direction.dx * distance.width, y: option.direction.dy * distance.height)
            }
            if let edge, status.glideEnabled != false {
                CrossingPointer(edge: edge, distance: distance)
                    .offset(y: -here.height * 0.25)
            }
        }
        .frame(maxWidth: .infinity)
        .frame(height: here.height + side.height * 2 + 20)
    }
}

/// The introduction: where the device is, a go at crossing, and the way back
/// when the mouse is lost. Shown once by itself, then from Show Me How.
public struct GlideSetupView: View {
    @EnvironmentObject private var model: SettingsModel
    let status: Status
    @State private var step: Int
    @State private var deviceID: String?
    @State private var edge: ScreenEdge?
    @State private var overThere = false
    @State private var crossed = false

    public init(status: Status, step: Int = 1) {
        self.status = status
        _step = State(initialValue: step)
        let first = status.firstGlideDevice
        _deviceID = State(initialValue: first?.id)
        _edge = State(initialValue: first?.sharedEdge)
    }

    private var device: PairedDevice? { status.glideDevices.first { $0.id == deviceID } }
    private var done: Bool { crossed && !overThere }

    public var body: some View {
        VStack(spacing: 14) {
            Text("Step \(step) of 3").font(.caption).foregroundStyle(.secondary)
            if let device {
                switch step {
                case 1: whereItSits(device)
                case 2: practice(device)
                default: wayBack
                }
            }
            Spacer(minLength: 0)
            HStack {
                Button(step == 1 ? "Not Now" : "Back") {
                    if step == 1 { finish() } else { step -= 1 }
                }
                .keyboardShortcut(.cancelAction)
                Spacer()
                Button(step == 3 ? "Done" : step == 2 && !done ? "Skip" : "Continue") { next() }
                    .keyboardShortcut(.defaultAction)
                    .disabled(step == 1 && edge == nil)
            }
        }
        .padding(22)
        .frame(width: 520, height: 440)
    }

    private func title(_ title: String, _ detail: String) -> some View {
        VStack(spacing: 6) {
            Text(title).font(.title2.weight(.semibold))
            Text(detail)
                .foregroundStyle(.secondary)
                .multilineTextAlignment(.center)
                .fixedSize(horizontal: false, vertical: true)
        }
    }

    @ViewBuilder
    private func whereItSits(_ device: PairedDevice) -> some View {
        title("Where is \(device.name) on your desk?", "Click the side it's on, as you see it from your chair.")
        if status.glideDevices.count > 1 {
            Picker("Device", selection: Binding(get: { deviceID }, set: { id in
                deviceID = id
                edge = status.glideDevices.first { $0.id == id }?.sharedEdge
            })) {
                ForEach(status.glideDevices) { Text($0.name).tag(Optional($0.id)) }
            }
            .frame(width: 280)
        }
        GlidePicker(device: device, status: status, edge: edge, choose: { edge = $0 })
            .padding(.top, 12)
    }

    @ViewBuilder
    private func practice(_ device: PairedDevice) -> some View {
        let edge = edge ?? .right
        title(
            done ? "That's all there is to it" : crossed ? "Now bring it back" : "Try it here",
            done ? "The keyboard follows the mouse, so you type wherever the mouse is."
                : crossed ? "Move the mouse back onto this Mac."
                : "Start on this Mac and push the mouse past its \(edge.rawValue) edge."
        )
        let mac = HereTile(name: status.device.name)
            .overlay(RoundedRectangle(cornerRadius: 9).strokeBorder(Color.accentColor, lineWidth: overThere ? 0 : 3))
            .frame(width: 190, height: 116)
            .onHover { if $0 { overThere = false } }
        let other = Text(device.name)
            .font(.callout.weight(.semibold))
            .lineLimit(2)
            .padding(8)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(RoundedRectangle(cornerRadius: 9).fill(Color(nsColor: .controlBackgroundColor)))
            .overlay(RoundedRectangle(cornerRadius: 9).strokeBorder(overThere ? Color.accentColor : Color.secondary.opacity(0.5), lineWidth: overThere ? 3 : 1))
            .frame(width: 190, height: 116)
            .onHover { if $0 { overThere = true; crossed = true } }
        Group {
            switch edge {
            case .left: HStack(spacing: 0) { other; mac }
            case .right: HStack(spacing: 0) { mac; other }
            case .top: VStack(spacing: 0) { other; mac }
            case .bottom: VStack(spacing: 0) { mac; other }
            }
        }
        .frame(maxHeight: .infinity)
    }

    private var wayBack: some View {
        VStack(spacing: 20) {
            HStack(spacing: 10) {
                ForEach(0..<2, id: \.self) { _ in
                    Text("control")
                        .frame(width: 100, height: 54)
                        .background(RoundedRectangle(cornerRadius: 10).fill(Color(nsColor: .controlBackgroundColor)))
                        .overlay(RoundedRectangle(cornerRadius: 10).strokeBorder(Color.secondary.opacity(0.5)))
                }
            }
            .accessibilityHidden(true)
            title("Lost the mouse? Press Control twice", wayBackDetail)
        }
        .frame(maxHeight: .infinity)
    }

    private var wayBackDetail: String {
        let back = "It comes straight back to this Mac, wherever it was."
        guard let device else { return back }
        if device.platform == .android {
            return "\(back) Before the first crossing, turn on Glide in Continuity on \(device.name)."
        }
        return "\(back) The first time, \(device.name) asks whether to allow it."
    }

    private func next() {
        if step == 1, let device, let edge, device.sharedEdge != edge {
            model.setSharedEdge(device, edge)
        }
        if step == 3 {
            finish()
        } else {
            step += 1
            (overThere, crossed) = (false, false)
        }
    }

    private func finish() {
        model.glideSetupSeen()
        model.showingGlideSetup = false
    }
}
