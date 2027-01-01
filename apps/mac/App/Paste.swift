import AppKit
import Carbon.HIToolbox

/// The clipboard, for text that couldn't be written where the user is.
@MainActor
enum Paste {
    /// Tests use their own, and then no keys are sent.
    static var board = NSPasteboard.general

    static func copy(_ text: String) {
        board.clearContents()
        board.setString(text, forType: .string)
    }

    /// Presses ⌘V in the app in front.
    static func press() {
        for down in [true, false] where board.name == .general {
            let event = CGEvent(keyboardEventSource: nil, virtualKey: CGKeyCode(kVK_ANSI_V), keyDown: down)
            event?.flags = .maskCommand
            event?.post(tap: .cgSessionEventTap)
        }
    }
}
