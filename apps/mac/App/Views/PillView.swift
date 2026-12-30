import AppKit
import Capture
import KuralEngine
import SwiftUI

/// A small pill that stays above other windows during a call. It never takes the keyboard.
@MainActor @Observable
final class PillPanel {
    private(set) var place: PillPlace
    /// The pill's size now, as SwiftUI drew it.
    @ObservationIgnored var size = CGSize(width: 60, height: 26)
    @ObservationIgnored private let model: AppModel
    @ObservationIgnored private var grabbed: (mouse: CGPoint, window: CGPoint)?
    @ObservationIgnored private var leaving: Task<Void, Never>?
    @ObservationIgnored private lazy var window = makeWindow()
    private static let key = "pill"

    init(_ model: AppModel) {
        self.model = model
        let screen = NSScreen.main?.visibleFrame ?? CGRect(x: 0, y: 0, width: 1440, height: 870)
        place = PillPlace(CGRect(x: screen.midX - 30, y: screen.maxY - 34, width: 60, height: 26), in: screen)
        watch()
    }

    private func watch() {
        let pill = withObservationTracking {
            model.pill
        } onChange: { [weak self] in
            Task { @MainActor in self?.watch() }
        }
        leaving?.cancel()
        if pill != .hidden {
            if !window.isVisible { putBack() }
            window.orderFrontRegardless()
        } else if window.isVisible {
            leaving = Task {
                try? await Task.sleep(for: .milliseconds(400))
                if !Task.isCancelled { window.orderOut(nil) }
            }
        }
    }

    private func makeWindow() -> NSPanel {
        let panel = NSPanel(
            contentRect: place.window, styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: false)
        panel.title = "Kural"
        (panel.isOpaque, panel.backgroundColor, panel.hasShadow) = (false, .clear, false)
        panel.level = .floating
        panel.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary]
        panel.hidesOnDeactivate = false
        panel.isReleasedWhenClosed = false
        // Other people don't see it when the screen is shared, where macOS allows that.
        panel.sharingType = .none
        #if DEBUG
            if !Demo.steps.isEmpty { panel.sharingType = .readOnly }
        #endif
        panel.contentView = FirstClick(rootView: AnyView(PillView(panel: self).environment(model)))
        return panel
    }

    /// Where the user left it, if that screen is still there.
    private func putBack() {
        if let text = UserDefaults.standard.string(forKey: Self.key) {
            let old = NSRectFromString(text)
            let screen = NSScreen.screens.first { $0.frame.intersects(old) } ?? NSScreen.main
            if old.width > 0, let screen { place = PillPlace(old, in: screen.visibleFrame) }
        } else if let screen = NSScreen.main?.visibleFrame {
            place = PillPlace(CGRect(x: screen.midX - 30, y: screen.maxY - 34, width: 60, height: 26), in: screen)
        }
        window.setFrame(place.window, display: true)
    }

    func drag() {
        let mouse = NSEvent.mouseLocation
        guard let from = grabbed else { return grabbed = (mouse, window.frame.origin) }
        window.setFrameOrigin(CGPoint(x: from.window.x + mouse.x - from.mouse.x, y: from.window.y + mouse.y - from.mouse.y))
    }

    func drop() {
        grabbed = nil
        let frame = window.frame
        // Only the part that stays put counts while recording.
        let width = model.pill == .recording ? RecordingPill.width : size.width
        let x =
            switch place.side {
            case .left: frame.minX + PillPlace.room
            case .middle: frame.midX - width / 2
            case .right: frame.maxX - PillPlace.room - width
            }
        let y = place.top ? frame.maxY - PillPlace.room - size.height : frame.minY + PillPlace.room
        let pill = CGRect(x: x, y: y, width: width, height: size.height)
        let screen = NSScreen.screens.first { $0.frame.contains(CGPoint(x: pill.midX, y: pill.midY)) } ?? NSScreen.main
        guard let screen else { return }
        place = PillPlace(pill, in: screen.visibleFrame)
        window.setFrame(place.window, display: true)
        UserDefaults.standard.set(NSStringFromRect(place.pill), forKey: Self.key)
    }
}

/// Buttons work at the first click, although the pill's window is never the active one.
private final class FirstClick: NSHostingView<AnyView> {
    override func acceptsFirstMouse(for _: NSEvent?) -> Bool { true }
}

/// Knows when the pointer is over the pill, even while another app is in front.
private struct PointerOver: NSViewRepresentable {
    let change: (Bool) -> Void

    final class Area: NSView {
        var change: (Bool) -> Void = { _ in }
        override func updateTrackingAreas() {
            super.updateTrackingAreas()
            trackingAreas.forEach(removeTrackingArea)
            addTrackingArea(NSTrackingArea(rect: .zero, options: [.mouseEnteredAndExited, .activeAlways, .inVisibleRect], owner: self))
        }
        override func mouseEntered(with _: NSEvent) { change(true) }
        override func mouseExited(with _: NSEvent) { change(false) }
        override func hitTest(_: NSPoint) -> NSView? { nil }
    }

    func makeNSView(context _: Context) -> Area { Area() }
    func updateNSView(_ view: Area, context _: Context) { view.change = change }
}

struct PillView: View {
    @Environment(AppModel.self) private var model
    let panel: PillPanel
    @State private var over = false
    @State private var inMenu = false
    /// Something worth reading was just added, so it shows for a while.
    @State private var telling = false
    @State private var leaving: Task<Void, Never>?
    @State private var quieting: Task<Void, Never>?

    private var open: Bool {
        #if DEBUG
            if Demo.pointer.over { return true }
        #endif
        return over || inMenu
    }

    var body: some View {
        let pill = model.pill
        ZStack(alignment: alignment) {
            Color.clear
            if pill != .hidden {
                VStack(alignment: panel.place.side == .right ? .trailing : .leading, spacing: 0) {
                    content(pill)
                    if let detail = detail(pill) {
                        PillDetail(notice: detail).transition(.opacity)
                    } else if case .card(let card) = pill, open {
                        CardDetail(card: card).transition(.opacity)
                    }
                }
                .fixedSize().foregroundStyle(.white).font(.small.weight(.medium))
                .background(Color(white: 0.09), in: RoundedRectangle(cornerRadius: 13, style: .continuous))
                .overlay(
                    RoundedRectangle(cornerRadius: 13, style: .continuous).strokeBorder(
                        edge(pill), lineWidth: pill == .recording ? 1.25 : 0.5)
                )
                .clipShape(RoundedRectangle(cornerRadius: 13, style: .continuous))
                .background { PointerOver(change: hover) }
                .alignmentGuide(HorizontalAlignment.center) { pill == .recording ? RecordingPill.width / 2 : $0.width / 2 }
                .shadow(color: .black.opacity(0.22), radius: 7, y: 2)
                .onGeometryChange(for: CGSize.self, of: \.size) { panel.size = $0 }
                .gesture(
                    DragGesture(minimumDistance: 3, coordinateSpace: .global).onChanged { _ in panel.drag() }.onEnded { _ in panel.drop() }
                )
                .transition(Motion.still ? .opacity : .scale(scale: 0.8, anchor: panel.place.top ? .top : .bottom).combined(with: .opacity))
            }
        }
        .padding(PillPlace.room)
        .frame(width: PillPlace.size.width, height: PillPlace.size.height)
        .environment(\.colorScheme, .dark).tint(.kural)
        .animation(Motion.still ? Motion.quick : Motion.pill, value: pill)
        .animation(Motion.still ? Motion.quick : Motion.pill, value: open)
        .animation(Motion.still ? Motion.quick : Motion.pill, value: telling)
        .onReceive(NotificationCenter.default.publisher(for: NSMenu.didBeginTrackingNotification)) { _ in inMenu = over }
        .onReceive(NotificationCenter.default.publisher(for: NSMenu.didEndTrackingNotification)) { _ in inMenu = false }
        .onChange(of: model.notices) { old, new in if new.contains(where: { !old.contains($0) }) { tell(10) } }
        .onChange(of: pill, initial: true) { _, new in announce(new) }
    }

    /// Teal while recording.
    private func edge(_ pill: Pill) -> Color {
        pill == .recording && model.live?.paused == false ? .kural : .white.opacity(0.14)
    }

    private var alignment: Alignment {
        let across: HorizontalAlignment =
            switch panel.place.side {
            case .left: .leading
            case .middle: .center
            case .right: .trailing
            }
        return Alignment(horizontal: across, vertical: panel.place.top ? .top : .bottom)
    }

    private func hover(_ inside: Bool) {
        leaving?.cancel()
        if inside { return over = true }
        leaving = Task {
            try? await Task.sleep(for: .milliseconds(350))
            if !Task.isCancelled { over = false }
        }
    }

    private func tell(_ seconds: Int) {
        telling = true
        quieting?.cancel()
        quieting = Task {
            try? await Task.sleep(for: .seconds(seconds))
            if !Task.isCancelled { telling = false }
        }
    }

    /// A line under the pill, only while it is new or the pointer is over it.
    private func detail(_ pill: Pill) -> Notice? {
        guard pill == .recording, open || telling else { return nil }
        return model.notices.last(where: \.serious) ?? model.notices.last
    }

    @ViewBuilder private func content(_ pill: Pill) -> some View {
        Group {
            switch pill {
            case .hidden: EmptyView()
            case .card(let card): CardPill(card: card)
            case .recording: if let live = model.live { RecordingPill(live: live, open: open, mirrored: panel.place.side == .right) }
            case .discard(let doubt):
                PillLine(doubt.question) {
                    PillButton("Keep") { model.keepDoubtful() }
                    PillButton("Discard", main: true) { model.discardDoubtful() }
                }
            case .stopped(let one):
                PillLine(Self.title(one), image: "pause.fill") {
                    PillButton("Resume", main: true) { model.resume() }
                    PillIcon(title: "Leave it", image: "xmark") { model.forgetStopped() }
                }
            case .tired(let app):
                PillLine("Stop offering for \(app.name)?") {
                    PillButton("Keep") { model.answerTired(stop: false) }
                    PillButton("Stop Offering", main: true) { model.answerTired(stop: true) }
                }
            case .soon(let event):
                PillLine(CardPill.title(event), image: "calendar") {
                    PillButton(event.link == nil ? "Record" : "Join", main: true) { model.join(event) }
                    PillIcon(title: "Not now", image: "xmark") { model.dismissSoon() }
                }
            case .said(let text):
                PillLine(text, wide: true) { PillButton("OK") { model.message = nil } }
            case .writing(let id):
                PillLine("Writing the transcript") {
                    ProgressRing(done: model.progress[id]).padding(.trailing, 4)
                }
            case .ready(let id):
                PillLine("Transcript ready", image: "checkmark") { PillButton("Open", main: true) { model.openFollowed(id) } }
            case .failed(let id):
                PillLine("The transcript didn't finish", image: "exclamationmark.triangle") {
                    PillButton("Open") { model.openFollowed(id) }
                }
            }
        }
        .transition(.opacity)
    }

    private static func title(_ one: Pill.Stopped) -> String {
        one.slept ? "Stopped after your Mac slept" : "Recording stopped"
    }

    /// VoiceOver can't move into the pill easily, so it says what changed.
    private func announce(_ pill: Pill) {
        let text: String? =
            switch pill {
            case .card(let card): CardPill.title(card)
            case .recording: "Recording"
            case .discard(let doubt): doubt.question
            case .stopped(let one): Self.title(one)
            case .tired(let app): "Stop offering for \(app.name)?"
            case .soon(let event): CardPill.title(event)
            case .said(let text): text
            case .ready: "Transcript ready"
            case .failed: "The transcript didn't finish"
            case .hidden, .writing: nil
            }
        if let text { AccessibilityNotification.Announcement(text).post() }
    }
}

/// Words, then what to do about them.
private struct PillLine<Actions: View>: View {
    let text: String
    let image: String?
    let wide: Bool
    @ViewBuilder let actions: Actions

    init(_ text: String, image: String? = nil, wide: Bool = false, @ViewBuilder actions: () -> Actions) {
        (self.text, self.image, self.wide) = (text, image, wide)
        self.actions = actions()
    }

    var body: some View {
        HStack(spacing: 6) {
            if let image { Image(systemName: image).font(.system(size: 10, weight: .semibold)).foregroundStyle(Color.kural) }
            Text(text).lineLimit(wide ? 4 : 1).frame(width: wide && text.count > 38 ? 260 : nil, alignment: .leading)
                .fixedSize(horizontal: !wide, vertical: true).contentTransition(.opacity)
            actions
        }
        .padding(.leading, 11).padding(.trailing, 4).padding(.vertical, wide ? 6 : 3).frame(minHeight: 26)
    }
}

private struct PillButton: View {
    let title: String
    let main: Bool
    let action: () -> Void
    @State private var over = false

    init(_ title: String, main: Bool = false, action: @escaping () -> Void) {
        (self.title, self.main, self.action) = (title, main, action)
    }

    var body: some View {
        Button(action: action) {
            Text(title).font(.tiny).fontWeight(.medium).fixedSize().foregroundStyle(main ? Color(white: 0.08) : .white)
                .padding(.horizontal, 8).frame(height: 19)
                .background(main ? Color.kural.opacity(over ? 0.85 : 1) : .white.opacity(over ? 0.2 : 0.1), in: Capsule())
        }
        .buttonStyle(Pressed()).onHover { over = $0 }.animation(Motion.quick, value: over)
    }
}

private struct PillIcon: View {
    let title: String
    let image: String
    let action: () -> Void
    @State private var over = false

    var body: some View {
        Button(action: action) {
            Image(systemName: image).font(.system(size: 9, weight: .semibold)).contentTransition(.symbolEffect(.replace))
                .frame(width: 19, height: 19).background(.white.opacity(over ? 0.2 : 0.1), in: Circle())
        }
        .buttonStyle(Pressed()).onHover { over = $0 }.animation(Motion.quick, value: over)
        .help(title).accessibilityLabel(title)
    }
}

/// Moving bars and Stop. The rest slides out while the pointer is over it, on the side with room,
/// so Stop never moves away from the pointer.
private struct RecordingPill: View {
    @Environment(AppModel.self) private var model
    let live: Live
    let open: Bool
    /// The pill is at the right of the screen, so it grows to the left.
    let mirrored: Bool
    /// A star was just set, so it shows for a moment.
    @State private var starred = false

    /// The width at rest.
    static let width: CGFloat = 60

    var body: some View {
        HStack(spacing: 0) {
            if mirrored { extras.padding(.leading, hasExtras ? 6 : 0) }
            HStack(spacing: 0) {
                SoundBars().frame(maxWidth: .infinity)
                Button {
                    model.stop()
                } label: {
                    RoundedRectangle(cornerRadius: 2).fill(.white).frame(width: 7, height: 7).frame(width: 19, height: 19)
                        .background(.white.opacity(0.24), in: Circle())
                }
                .buttonStyle(Pressed()).help("Stop recording").accessibilityLabel("Stop recording")
            }
            .padding(.leading, 5).padding(.trailing, 3.5).frame(width: Self.width)
            if !mirrored { extras.padding(.trailing, hasExtras ? 5 : 0) }
        }
        .disabled(model.busy).frame(height: 26).animation(Motion.pill, value: starred)
        .task(id: model.stars) {
            guard model.stars > 0 else { return }
            starred = true
            AccessibilityNotification.Announcement("Starred").post()
            try? await Task.sleep(for: .seconds(2))
            if !Task.isCancelled { starred = false }
        }
        .accessibilityElement(children: .contain).accessibilityLabel("Kural is recording \(live.title)")
    }

    private var serious: Bool { model.notices.contains(where: \.serious) }
    private var hasExtras: Bool { open || starred || live.paused || serious }

    private var extras: some View {
        HStack(spacing: 4) {
            if serious {
                Image(systemName: "exclamationmark.triangle.fill").font(.system(size: 10)).foregroundStyle(Color.warning)
                    .frame(width: 20).transition(.opacity).accessibilityLabel("Something needs your attention")
            }
            if open || live.paused {
                PillIcon(title: live.paused ? "Resume" : "Pause", image: live.paused ? "play.fill" : "pause.fill") {
                    model.pauseOrResume()
                }
                .transition(.opacity)
            }
            if open || starred {
                PillIcon(title: "Star what was just said", image: starred ? "star.fill" : "star") { model.star() }.transition(.opacity)
            }
            if open {
                Menu {
                    SourceItems(using: live.using)
                    Divider()
                    Button("Open Kural") { model.showWindow() }
                    Button("Open Beside the Call") { model.openBesideCall() }
                } label: {
                    Image(systemName: "ellipsis").font(.system(size: 9, weight: .semibold)).frame(width: 19, height: 19)
                        .background(.white.opacity(0.1), in: Circle()).contentShape(Circle())
                }
                .menuStyle(.button).buttonStyle(.plain).menuIndicator(.hidden).accessibilityLabel("More").transition(.opacity)
                Clock(live: live).font(.tiny).foregroundStyle(.white.opacity(0.7)).padding(.horizontal, 5).transition(.opacity)
            }
        }
    }
}

/// How loud it is now, whoever talks.
private struct SoundBars: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        let paused = model.live?.paused == true
        let heights = paused ? Bars.heights([]) : Bars.heights(model.wave)
        HStack(spacing: 2.5) {
            ForEach(heights.indices, id: \.self) { i in Capsule().frame(width: 2.5, height: 2.5 + 11 * heights[i]) }
        }
        .frame(height: 14).foregroundStyle(.white.opacity(paused ? 0.45 : 1))
        .animation(Motion.still ? nil : Motion.quick, value: heights)
        .accessibilityElement().accessibilityLabel(paused ? "Paused" : heights[2] > 0.17 ? "Hearing sound" : "Quiet")
    }
}

/// The last few seconds of sound: the user above, the others below.
struct LiveVoices: View {
    @Environment(AppModel.self) private var model
    var color = Color.live

    var body: some View {
        Voices(parts: model.wave).fill(model.live?.paused == true ? AnyShapeStyle(.secondary) : AnyShapeStyle(color))
            .accessibilityElement()
            .accessibilityLabel("Your microphone: \(sound(\.you)). The others: \(sound(\.others)).")
    }

    private func sound(_ side: KeyPath<VoiceMap.Share, Double>) -> String {
        model.wave.contains { $0[keyPath: side] > 0.17 } ? "sound" : "quiet"
    }
}

/// How long the recording is.
struct Clock: View {
    let live: Live

    var body: some View {
        TimelineView(.periodic(from: live.since, by: 1)) { now in
            Text(Show.position(live.elapsed(at: now.date))).monospacedDigit()
        }
    }
}

private struct PillDetail: View {
    let notice: Notice

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Text(notice.text).font(.small).foregroundStyle(.white.opacity(0.72)).fixedSize(horizontal: false, vertical: true)
                .frame(width: notice.text.count > 34 ? 220 : nil, alignment: .leading)
            if let fix = notice.fix { PillButton("Fix") { fix.open() } }
        }
        .padding(.leading, 13).padding(.trailing, notice.fix == nil ? 14 : 6).padding(.bottom, 9)
    }
}

/// How much of the transcript is written.
struct ProgressRing: View {
    let done: Float?

    var body: some View {
        Circle().stroke(.white.opacity(0.18), lineWidth: 2.5)
            .overlay(
                Circle().trim(from: 0, to: CGFloat(max(0.04, done ?? 0))).stroke(Color.kural, style: .init(lineWidth: 2.5, lineCap: .round))
                    .rotationEffect(.degrees(-90))
            )
            .frame(width: 11, height: 11).padding(4).animation(Motion.smooth, value: done)
            .accessibilityElement().accessibilityLabel("Progress").accessibilityValue("\(Int((done ?? 0) * 100)) percent")
    }
}

/// A call that began, ended or went quiet (PRD 7.2 and 9.3).
private struct CardPill: View {
    @Environment(AppModel.self) private var model
    let card: CallWatch.Card

    var body: some View {
        switch card {
        case .record:
            PillLine(Self.title(card)) {
                PillButton("Record", main: true) { model.answerCard(true) }
                no
            }
        case .starting(_, let until):
            PillLine(Self.title(card)) {
                Countdown(until: until, length: 10)
                PillButton("Record Now", main: true) { model.answerCard(true) }
                no
            }
        case .stopping(let until):
            PillLine(Self.title(card)) {
                if let until { Countdown(until: until, length: 15) }
                PillButton("Keep") { model.answerCard(false) }
                PillButton("Stop", main: true) { model.answerCard(true) }
            }
        case .switching:
            PillLine(Self.title(card)) {
                PillButton("Switch", main: true) { model.answerCard(true) }
                no
            }
        case .quiet:
            PillLine(Self.title(card)) {
                PillButton("Keep") { model.answerCard(false) }
                PillButton("Stop", main: true) { model.answerCard(true) }
            }
        }
    }

    static func title(_ event: Upcoming) -> String {
        let name = event.title.count > 28 ? event.title.prefix(27).trimmingCharacters(in: .whitespaces) + "…" : event.title
        return "\(name) \(event.start > Date() ? "starts soon" : "started")"
    }

    static func title(_ card: CallWatch.Card) -> String {
        switch card {
        case .record(let app): "Record this \(app.name) call?"
        case .starting(let app, _): "Recording \(app.name) soon"
        case .stopping: "Call ended?"
        case .quiet: "Still in the meeting?"
        case .switching(let app): "Switch to the \(app.name) call?"
        }
    }

    private var no: some View {
        PillIcon(title: "Not now", image: "xmark") { model.answerCard(false) }
    }
}

/// More about the card, while the pointer is over it.
private struct CardDetail: View {
    @Environment(AppModel.self) private var model
    let card: CallWatch.Card

    var body: some View {
        Group {
            switch card {
            case .record(let app), .starting(let app, _):
                Button("Never ask for \(app.name)") { model.neverAsk(app) }.buttonStyle(Pressed()).underline()
            case .stopping(nil): Text("The app let go of your microphone, but there is still sound.")
            case .stopping: Text("The app let go of your microphone.")
            case .switching: Text("Saves this recording and starts a new one.")
            case .quiet: Text("Nobody has spoken for 10 minutes.")
            }
        }
        .font(.small).foregroundStyle(.white.opacity(0.72)).padding(.horizontal, 14).padding(.bottom, 9)
    }
}

/// Seconds left, inside a ring that empties.
private struct Countdown: View {
    let until: Date
    let length: Double

    var body: some View {
        TimelineView(.periodic(from: .now, by: 0.25)) { now in
            let left = max(0, until.timeIntervalSince(now.date))
            Text("\(Int(left.rounded(.up)))").font(.tiny).monospacedDigit().contentTransition(.numericText(countsDown: true))
                .frame(width: 19, height: 19)
                .overlay(
                    Circle().trim(from: 0, to: left / length).stroke(Color.kural, style: .init(lineWidth: 2, lineCap: .round))
                        .rotationEffect(.degrees(-90))
                )
                .animation(.linear(duration: 0.25), value: left)
                .accessibilityLabel("\(Int(left.rounded(.up))) seconds left")
        }
    }
}

/// What to record (REC-14), as menu items.
struct SourceItems: View {
    @Environment(AppModel.self) private var model
    let using: Source

    static func text(_ using: Source) -> String {
        switch using {
        case .app(let app): app.isBrowser ? "\(app.name), all tabs" : "Only \(app.name)"
        case .everything: "All sound on this Mac"
        case .nothing: "Only your microphone"
        }
    }

    var body: some View {
        if using == .nothing {
            Text(Self.text(using))
        } else {
            Menu("Recording: \(Self.text(using))") {
                ForEach(model.callApps) { app in Button(app.name) { model.change(.app(app)) } }
                Divider()
                Button("All Sound on This Mac") { model.change(.everything) }
            }
        }
    }
}
