import Capture
import CoreGraphics
import Foundation
import KuralEngine

/// Why a recording may not be worth keeping. It is kept unless the user says otherwise.
enum Doubt: Equatable {
    case short
    /// Words in the whole transcript.
    case few(Int)

    init?(milliseconds: Int64) {
        guard milliseconds < 30_000 else { return nil }
        self = .short
    }

    /// `failed` when a part was heard but couldn't be written down.
    init?(texts: [String], failed: Bool) {
        let words = texts.reduce(0) { $0 + $1.split(whereSeparator: \.isWhitespace).count }
        guard words < 15, !failed else { return nil }
        self = .few(words)
    }

    var question: String {
        switch self {
        case .short: "Short recording. Discard it?"
        case .few(0): "No words found. Discard it?"
        case .few(1): "Only 1 word. Discard it?"
        case .few(let words): "Only \(words) words. Discard it?"
        }
    }
}

/// Five bars, tallest in the middle. The newest sound starts there and ripples outwards.
enum Bars {
    static func heights(_ wave: [VoiceMap.Share]) -> [Double] {
        let last = [0, 0, 0] + wave.suffix(3).map { max($0.you, $0.others) }
        let (old, before, now) = (last[last.count - 3], last[last.count - 2], last[last.count - 1])
        return [old / 4, before / 2, now, before / 2, old / 4]
    }
}

/// What the small pill on top of other windows shows. Only one thing at a time.
enum Pill: Equatable {
    case hidden
    /// The user's words are typed into another app.
    case dictating
    case card(CallWatch.Card)
    case recording
    case discard(Doubt)
    /// Kural stopped recording by itself. It can go on.
    case stopped(Stopped)
    /// Offers for this app are never taken.
    case tired(CallApp)
    /// A meeting in the calendar is about to start.
    case soon(Upcoming)
    case said(String)
    /// The transcript of the meeting that just ended.
    case writing(id: String)
    case ready(id: String)
    case failed(id: String)

    struct Stopped: Equatable {
        let id: String
        /// The Mac had been asleep just before.
        let slept: Bool
    }

    struct Facts: Equatable {
        struct Followed: Equatable {
            let id: String
            let state: MeetingState
        }
        var card: CallWatch.Card?
        var recording = false
        var message: String?
        var doubt: Doubt?
        var followed: Followed?
        var soon: Upcoming?
        var stopped: Stopped?
        var tired: CallApp?
        var dictating = false
    }

    init(_ now: Facts) {
        if now.dictating {
            self = .dictating
        } else if let card = now.card {
            self = .card(card)
        } else if now.recording {
            self = .recording
        } else if let text = now.message {
            self = .said(text)
        } else if let doubt = now.doubt {
            self = .discard(doubt)
        } else if let stopped = now.stopped {
            self = .stopped(stopped)
        } else if let meeting = now.soon {
            self = .soon(meeting)
        } else if let meeting = now.followed {
            switch meeting.state {
            case .ready: self = .ready(id: meeting.id)
            case .failed: self = .failed(id: meeting.id)
            default: self = .writing(id: meeting.id)
            }
        } else if let app = now.tired {
            self = .tired(app)
        } else {
            self = .hidden
        }
    }

    /// The recording is left to the owner's island app while it shows it.
    static func shown(_ now: Facts, island: Bool) -> Pill {
        let pill = Pill(now)
        return pill == .recording && island ? .hidden : pill
    }
}

/// Where the pill sits. Its window is larger and clear, so that the pill can grow without the
/// window moving, always away from the nearest edges.
struct PillPlace: Equatable {
    enum Side { case left, middle, right }
    /// Clear space around the pill, for its shadow.
    static let room: CGFloat = 16
    static let size = CGSize(width: 540, height: 150)
    private static let margin: CGFloat = 8

    let pill: CGRect
    let window: CGRect
    let side: Side
    let top: Bool

    init(_ wanted: CGRect, in screen: CGRect) {
        let space = screen.insetBy(dx: Self.margin, dy: Self.margin)
        var pill = wanted
        pill.origin.x = max(space.minX, min(pill.minX, space.maxX - pill.width))
        pill.origin.y = max(space.minY, min(pill.minY, space.maxY - pill.height))
        let across = (pill.midX - screen.minX) / screen.width
        let side: Side = across < 1 / 3 ? .left : across > 2 / 3 ? .right : .middle
        let top = pill.midY > screen.midY
        let x =
            switch side {
            case .left: pill.minX - Self.room
            case .middle: pill.midX - Self.size.width / 2
            case .right: pill.maxX + Self.room - Self.size.width
            }
        let y = top ? pill.maxY + Self.room - Self.size.height : pill.minY - Self.room
        (self.pill, self.side, self.top) = (pill, side, top)
        window = CGRect(origin: CGPoint(x: x, y: y), size: Self.size)
    }
}
