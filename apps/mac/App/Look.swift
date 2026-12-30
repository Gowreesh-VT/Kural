import AppKit
import KuralEngine
import SwiftUI

/// Kural's own fonts, from inside the app: Inter, and Noto Sans Tamil for Tamil letters.
enum Typeface {
    /// Makes Tamil letters as tall as Inter's small letters.
    static let tamilScale: CGFloat = 0.95

    @discardableResult
    static func load(from folder: URL?) -> Bool {
        guard let folder else { return false }
        for name in ["Inter.ttf", "NotoSansTamil.ttf"] {
            CTFontManagerRegisterFontsForURL(folder.appending(path: name) as CFURL, .process, nil)
        }
        return NSFont(name: "Inter", size: 12) != nil
    }

    /// If the fonts are missing, macOS uses its own.
    static func font(_ size: CGFloat, _ weight: NSFont.Weight) -> NSFont {
        let traits = [NSFontDescriptor.TraitKey.weight: weight.rawValue]
        let tamil = NSFontDescriptor(fontAttributes: [
            .family: "Noto Sans Tamil", .traits: traits, .matrix: AffineTransform(scale: tamilScale),
        ])
        let both = NSFontDescriptor(fontAttributes: [.family: "Inter", .traits: traits, .cascadeList: [tamil]])
        return NSFont(descriptor: both, size: size) ?? .systemFont(ofSize: size, weight: weight)
    }
}

extension Font {
    /// The page's name.
    static let pageTitle = Font(Typeface.font(28, .semibold))
    static let heading = Font(Typeface.font(15, .semibold))
    static let strong = Font(Typeface.font(14, .medium))
    static let plain = Font(Typeface.font(13, .regular))
    static let small = Font(Typeface.font(12, .regular))
    static let tiny = Font(Typeface.font(11, .medium))
    static func reading(_ size: Double) -> Font { Font(Typeface.font(size, .regular)) }
}

/// The size of transcript text, which the user can change.
enum TextSize {
    static let key = "textSize"
    static let usual = 15.0
    static let range = 12.0...24.0

    static func step(_ by: Double) {
        let now = UserDefaults.standard.object(forKey: key) as? Double ?? usual
        UserDefaults.standard.set(by == 0 ? usual : min(range.upperBound, max(range.lowerBound, now + by)), forKey: key)
    }
}

/// One accent. Red is only for recording.
extension Color {
    static let kural = both(0x0E6B66, 0x5FC4BA)
    /// Behind white letters.
    static let kuralFill = both(0x0E6B66, 0x1D807A)
    static let live = both(0xD3352C, 0xFF6259)
    static let warning = both(0x9A5B00, 0xF0B24A)
    static let page = both(0xFFFFFF, 0x1A1B1C)
    /// Around the page.
    static let side = both(0xEFF3F2, 0x111213)
    static let sideRow = both(0xFFFFFF, 0x26282A)
    /// Holds rows that belong together.
    static let group = both(0xF5F7F7, 0x222425)
    static let raised = both(0xFFFFFF, 0x2A2C2D)
    static let hover = both(0x0C1A1A, 0xF2F7F7, 0.05)
    static let hairline = both(0x0C1A1A, 0xF2F7F7, 0.10)
    static let found = both(0xFFE27A, 0x8A6D12)

    init(hex: UInt32) {
        self.init(.sRGB, red: Double(hex >> 16 & 0xFF) / 255, green: Double(hex >> 8 & 0xFF) / 255, blue: Double(hex & 0xFF) / 255)
    }

    private static func both(_ light: UInt32, _ dark: UInt32, _ alpha: CGFloat = 1) -> Color {
        func color(_ hex: UInt32) -> NSColor {
            func part(_ shift: UInt32) -> CGFloat { CGFloat(hex >> shift & 0xFF) / 255 }
            return NSColor(srgbRed: part(16), green: part(8), blue: part(0), alpha: alpha)
        }
        return Color(
            nsColor: NSColor(name: nil) { $0.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua ? color(dark) : color(light) })
    }
}

/// How things move. With "Reduce motion" on, they only fade.
enum Motion {
    static let quick = Animation.easeOut(duration: 0.15)
    static let smooth = Animation.smooth(duration: 0.32)
    static let pill = Animation.spring(response: 0.38, dampingFraction: 0.84)

    @MainActor static var still: Bool { NSWorkspace.shared.accessibilityDisplayShouldReduceMotion }

    @MainActor static func enter(x: CGFloat = 0, y: CGFloat = 0) -> AnyTransition {
        still ? .opacity : .opacity.combined(with: .offset(x: x, y: y))
    }
}

/// Shrinks a little while pressed.
struct Pressed: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label.scaleEffect(configuration.isPressed && !Motion.still ? 0.92 : 1)
            .opacity(configuration.isPressed ? 0.8 : 1).animation(Motion.quick, value: configuration.isPressed)
    }
}

/// A round icon button that answers the pointer.
struct IconButton: ButtonStyle {
    @Environment(\.isEnabled) private var enabled
    @State private var over = false

    func makeBody(configuration: Configuration) -> some View {
        configuration.label.labelStyle(.iconOnly).font(.system(size: 13, weight: .medium)).frame(width: 28, height: 28)
            .background(over && enabled ? Color.hover : .clear, in: Circle()).contentShape(Circle())
            .opacity(enabled ? configuration.isPressed ? 0.6 : 1 : 0.35)
            .onHover { over = $0 }.animation(Motion.quick, value: over)
    }
}

/// A small button in a popover. The main one is filled.
struct CapsuleButton: ButtonStyle {
    var main = false
    @Environment(\.isEnabled) private var enabled
    @State private var over = false

    func makeBody(configuration: Configuration) -> some View {
        let filled = main && enabled
        configuration.label.font(.plain.weight(.medium)).foregroundStyle(
            filled ? AnyShapeStyle(.white) : enabled ? AnyShapeStyle(.primary) : AnyShapeStyle(.secondary)
        )
        .padding(.horizontal, 14).frame(height: 28)
        .background(filled ? Color.kuralFill : over || main ? .hover : .clear, in: Capsule()).contentShape(Capsule())
        .opacity(configuration.isPressed ? 0.7 : 1).onHover { over = $0 }.animation(Motion.quick, value: over)
        .animation(Motion.quick, value: enabled)
    }
}

/// Lights up under the pointer.
struct RowBack: ViewModifier {
    var chosen = false
    @State private var over = false

    func body(content: Content) -> some View {
        content.background(chosen ? Color.kural.opacity(0.14) : over ? .hover : .clear, in: RoundedRectangle(cornerRadius: 8))
            .contentShape(RoundedRectangle(cornerRadius: 8)).onHover { over = $0 }.animation(Motion.quick, value: over)
    }
}

/// The user's voice above the line and the others' below it, for the live sound and the player.
struct Voices: Shape {
    var parts: [VoiceMap.Share]
    var gap: CGFloat = 2

    func path(in box: CGRect) -> Path {
        var path = Path()
        guard !parts.isEmpty else { return path }
        let step = box.width / CGFloat(parts.count)
        let width = max(1, step - gap)
        let half = box.height / 2 - 0.5
        for (i, part) in parts.enumerated() {
            let x = box.minX + CGFloat(i) * step + (step - width) / 2
            let (up, down) = (max(1, half * CGFloat(part.you)), max(1, half * CGFloat(part.others)))
            let corner = CGSize(width: min(width / 2, 1.5), height: min(width / 2, 1.5))
            path.addRoundedRect(in: CGRect(x: x, y: box.midY - 0.5 - up, width: width, height: up), cornerSize: corner)
            path.addRoundedRect(in: CGRect(x: x, y: box.midY + 0.5, width: width, height: down), cornerSize: corner)
        }
        return path
    }
}

/// Who talked when.
enum VoiceMap {
    struct Share: Equatable {
        var you = 0.0
        var others = 0.0
    }

    struct Talk {
        let startMs: Int64
        let endMs: Int64
        let you: Bool
    }

    /// Splits the meeting into equal parts, with the share of each that someone was talking.
    static func shares(_ talks: [Talk], lengthMs: Int64, parts: Int) -> [Share] {
        var shares = [Share](repeating: Share(), count: parts)
        guard lengthMs > 0, parts > 0 else { return shares }
        let each = Double(lengthMs) / Double(parts)
        for talk in talks where talk.endMs > talk.startMs {
            let (from, to) = (Double(max(0, talk.startMs)), Double(min(lengthMs, talk.endMs)))
            var i = Int(from / each)
            while i < parts, Double(i) * each < to {
                let share = (min(to, Double(i + 1) * each) - max(from, Double(i) * each)) / each
                if talk.you { shares[i].you = min(1, shares[i].you + share) } else { shares[i].others = min(1, shares[i].others + share) }
                i += 1
            }
        }
        return shares
    }
}

/// A page with nothing on it yet.
struct EmptyPage<Actions: View>: View {
    let title: String
    let text: String
    let image: String
    @ViewBuilder var actions: Actions

    var body: some View {
        VStack(spacing: 8) {
            Image(systemName: image).font(.system(size: 26, weight: .light)).foregroundStyle(Color.kural).padding(.bottom, 8)
                .accessibilityHidden(true)
            Text(title).font(.heading)
            Text(text).font(.plain).foregroundStyle(.secondary).multilineTextAlignment(.center)
                .frame(width: 340)
            HStack { actions }.padding(.top, 8)
        }
        .padding(24).frame(maxWidth: .infinity, maxHeight: .infinity).transition(.opacity)
    }
}

extension EmptyPage where Actions == EmptyView {
    init(_ title: String, _ text: String, _ image: String) { self.init(title: title, text: text, image: image) {} }
}

/// Something that needs the user, inside a page.
struct Banner<Actions: View>: View {
    let text: String
    var serious = false
    @ViewBuilder var actions: Actions

    var body: some View {
        HStack(spacing: 10) {
            Image(systemName: serious ? "exclamationmark.triangle" : "info.circle")
                .foregroundStyle(serious ? AnyShapeStyle(Color.warning) : AnyShapeStyle(.secondary)).accessibilityHidden(true)
            // Without a least width, the window would make room for one letter per line.
            Text(text).font(.plain).fixedSize(horizontal: false, vertical: true).frame(
                minWidth: 200, maxWidth: .infinity, alignment: .leading)
            actions
        }
        .padding(.horizontal, 12).padding(.vertical, 10).background(Color.group, in: RoundedRectangle(cornerRadius: 12))
        .accessibilityElement(children: .contain).transition(Motion.enter(y: -6))
    }
}

/// A person's first letter, always in the same colour for the same name.
struct Initial: View {
    let name: String
    var size: CGFloat = 28

    /// Dark enough for white letters.
    private static let colors: [UInt32] = [0x2F6F8F, 0x8A5A2B, 0x7A4B7D, 0x4C7040, 0x9A4A55, 0x4F5D94]

    static func color(_ name: String) -> UInt32 {
        colors[name.unicodeScalars.reduce(0) { ($0 * 31 + Int($1.value)) % 9973 } % colors.count]
    }

    var body: some View {
        Text(name.prefix(1).uppercased()).font(Font(Typeface.font(size * 0.43, .semibold))).foregroundStyle(.white)
            .frame(width: size, height: size).background(Color(hex: Self.color(name)), in: Circle()).accessibilityHidden(true)
    }
}

/// The other people in a meeting, side by side.
struct Initials: View {
    let names: [String]
    private let most = 4

    var body: some View {
        HStack(spacing: -6) {
            ForEach(Array(names.prefix(most).enumerated()), id: \.offset) { _, name in
                Initial(name: name, size: 26).padding(2).background(Color.group, in: Circle())
            }
            if names.count > most {
                Text("+\(names.count - most)").font(.tiny).foregroundStyle(.secondary).padding(.leading, 12)
            }
        }
        .accessibilityHidden(true)
    }
}
