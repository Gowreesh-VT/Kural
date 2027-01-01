import AppKit

/// Notices two or more modifier keys pressed together and let go, without anything else. macOS has
/// no shortcuts made of modifier keys alone.
struct Chord {
    private let wanted: NSEvent.ModifierFlags
    private var began: (at: TimeInterval, typed: UInt32)?
    /// Another modifier was added, so this is some other shortcut.
    private var spoiled = false
    private static let longest = 0.6

    init(_ wanted: NSEvent.ModifierFlags) { self.wanted = wanted }

    /// `typed` counts all keys and clicks so far. True when a press has just ended.
    mutating func moved(_ held: NSEvent.ModifierFlags, at: TimeInterval, typed: UInt32) -> Bool {
        let held = held.intersection(Shortcut.allModifiers)
        if held == wanted {
            if !spoiled { began = (at, typed) }
            return false
        }
        defer { began = nil }
        if !held.isSubset(of: wanted) { spoiled = true }
        defer { if held.isEmpty { spoiled = false } }
        guard let began, !spoiled else { return false }
        return at - began.at < Self.longest && typed == began.typed
    }
}

/// Two quick presses start dictation.
struct Presses {
    private var last: (at: TimeInterval, typed: UInt32)?

    mutating func start(at: TimeInterval, typed: UInt32) -> Bool {
        if let last, at - last.at < 0.6, typed == last.typed {
            self.last = nil
            return true
        }
        last = (at, typed)
        return false
    }
}

/// Calls `pressed` for the keys the user chose, in whatever app they are.
@MainActor
final class DictationKeys {
    private var monitors: [Any] = []
    private var press: Chord?
    private let letter = Shortcut(3)

    /// How many keys and clicks there have been. Which ones they were isn't known.
    static var typed: UInt32 {
        [CGEventType.keyDown, .leftMouseDown, .rightMouseDown].reduce(0) {
            $0 &+ CGEventSource.counterForEventType(.combinedSessionState, eventType: $1)
        }
    }

    /// False if another app has these keys. Modifier keys alone need Accessibility.
    func use(_ text: String, _ pressed: @escaping () -> Void) -> Bool {
        stop()
        guard let wanted = Shortcut.modifiers(text) else { return letter.use(text, pressed) }
        press = Chord(wanted)
        let moved = { [weak self] (event: NSEvent) in
            if self?.press?.moved(event.modifierFlags, at: event.timestamp, typed: Self.typed) == true { pressed() }
        }
        monitors = [
            NSEvent.addGlobalMonitorForEvents(matching: .flagsChanged) { event in MainActor.assumeIsolated { moved(event) } },
            NSEvent.addLocalMonitorForEvents(matching: .flagsChanged) { event in
                MainActor.assumeIsolated { moved(event) }
                return event
            },
        ].compactMap { $0 }
        return true
    }

    func stop() {
        monitors.forEach(NSEvent.removeMonitor)
        (monitors, press) = ([], nil)
        letter.stop()
    }
}
