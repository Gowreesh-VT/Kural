import AppKit
import Carbon.HIToolbox

/// A global shortcut, saved as text such as "Alt+M" so that both apps can share settings.
@MainActor
final class Shortcut {
    private var key: EventHotKeyRef?
    private let number: UInt32
    private static var handler: EventHandlerRef?
    private static var actions: [UInt32: () -> Void] = [:]

    init(_ number: UInt32) { self.number = number }

    /// False if another app has it.
    func use(_ text: String, _ action: @escaping () -> Void) -> Bool {
        Self.actions[number] = action
        if Self.handler == nil {
            var kind = EventTypeSpec(eventClass: OSType(kEventClassKeyboard), eventKind: UInt32(kEventHotKeyPressed))
            InstallEventHandler(
                GetApplicationEventTarget(),
                { _, event, _ in
                    var id = EventHotKeyID()
                    GetEventParameter(
                        event, EventParamName(kEventParamDirectObject), EventParamType(typeEventHotKeyID), nil,
                        MemoryLayout<EventHotKeyID>.size, nil, &id)
                    MainActor.assumeIsolated { Shortcut.actions[id.id]?() }
                    return noErr
                }, 1, &kind, nil, &Self.handler)
        }
        stop()
        guard let (code, modifiers) = Self.parse(text) else { return text.isEmpty }
        let id = EventHotKeyID(signature: 0x4B55_524C, id: number)
        return RegisterEventHotKey(code, modifiers, id, GetApplicationEventTarget(), 0, &key) == noErr
    }

    func stop() {
        if let key { UnregisterEventHotKey(key) }
        key = nil
    }

    private static let names: [(String, NSEvent.ModifierFlags, Int, String)] = [
        ("Ctrl", .control, controlKey, "⌃"), ("Alt", .option, optionKey, "⌥"), ("Shift", .shift, shiftKey, "⇧"),
        ("Cmd", .command, cmdKey, "⌘"),
    ]
    private static let keys: [String: Int] = [
        "A": kVK_ANSI_A, "B": kVK_ANSI_B, "C": kVK_ANSI_C, "D": kVK_ANSI_D, "E": kVK_ANSI_E, "F": kVK_ANSI_F, "G": kVK_ANSI_G,
        "H": kVK_ANSI_H, "I": kVK_ANSI_I, "J": kVK_ANSI_J, "K": kVK_ANSI_K, "L": kVK_ANSI_L, "M": kVK_ANSI_M, "N": kVK_ANSI_N,
        "O": kVK_ANSI_O, "P": kVK_ANSI_P, "Q": kVK_ANSI_Q, "R": kVK_ANSI_R, "S": kVK_ANSI_S, "T": kVK_ANSI_T, "U": kVK_ANSI_U,
        "V": kVK_ANSI_V, "W": kVK_ANSI_W, "X": kVK_ANSI_X, "Y": kVK_ANSI_Y, "Z": kVK_ANSI_Z,
    ]

    static func parse(_ text: String) -> (UInt32, UInt32)? {
        let parts = text.split(separator: "+").map(String.init)
        guard parts.count > 1, let code = parts.last.flatMap({ keys[$0] }) else { return nil }
        let modifiers = parts.dropLast().map { part in names.first { $0.0 == part }?.2 }
        guard !modifiers.contains(nil) else { return nil }
        return (UInt32(code), UInt32(modifiers.compactMap { $0 }.reduce(0, |)))
    }

    /// A letter with Control, Option or Command. Nil for anything else.
    static func read(_ event: NSEvent) -> String? {
        let held = names.filter { event.modifierFlags.contains($0.1) }.map(\.0)
        guard held.contains(where: { $0 != "Shift" }), let letter = keys.first(where: { $0.value == Int(event.keyCode) })?.key else {
            return nil
        }
        return (held + [letter]).joined(separator: "+")
    }

    nonisolated static let allModifiers: NSEvent.ModifierFlags = [.control, .option, .shift, .command]

    /// Two or more modifier keys without a letter, for dictation.
    static func modifiers(_ text: String) -> NSEvent.ModifierFlags? {
        let parts = text.split(separator: "+").map(String.init)
        let found = parts.compactMap { part in names.first { $0.0 == part }?.1 }
        return parts.count > 1 && found.count == parts.count ? NSEvent.ModifierFlags(found) : nil
    }

    static func text(_ held: NSEvent.ModifierFlags) -> String? {
        let parts = names.filter { held.contains($0.1) }.map(\.0)
        return parts.count > 1 ? parts.joined(separator: "+") : nil
    }

    static func show(_ text: String) -> String {
        text.split(separator: "+").map { part in names.first { $0.0 == part }?.3 ?? String(part) }.joined()
    }
}
