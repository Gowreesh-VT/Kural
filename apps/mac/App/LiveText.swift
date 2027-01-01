import AppKit
import ApplicationServices
import Carbon.HIToolbox

/// A text field in another app.
protocol TextTarget: AnyObject {
    /// What is selected, or where the cursor is.
    var caret: NSRange? { get }
    /// The user is still in this field.
    var isInFront: Bool { get }
    func text(in range: NSRange) -> String?
    func select(_ range: NSRange)
    /// Selects letters before the cursor, with the keyboard.
    func selectBack(_ letters: Int)
    func replaceSelection(_ new: String)
    /// Nothing that was typed can be selected, as in a terminal.
    var onlyTypes: Bool { get }
    /// As if typed on the keyboard.
    func type(_ new: String)
    /// Through the clipboard, which gets back what it held.
    func paste(_ new: String)
    func unselect()
    /// It can hold more than one line.
    var takesLines: Bool { get }
}

/// Keeps one field up to date with what is being said. It only ever replaces its own words, and
/// stops as soon as anything else has changed. Not for the main thread: other apps can be slow.
final class LiveText {
    private enum Way {
        case untried
        /// Words can be corrected after they were written.
        case live
        /// Only finished sentences are written, since nothing can be taken back.
        case typing
        /// The user did something else there.
        case lost
    }

    private let field: TextTarget
    private let patience: TimeInterval
    private var way = Way.untried
    private var start = 0
    private var written = ""
    /// Browsers take keys, and ignore the other way.
    private var byKeys = false

    /// The words are in the field.
    var isWriting: Bool { (way == .live || way == .typing) && !written.isEmpty }

    init(_ field: TextTarget, patience: TimeInterval = 0.4) { (self.field, self.patience) = (field, patience) }

    func show(done: String, open: String) {
        if way == .untried { begin([done, open].filter { !$0.isEmpty }.joined(separator: " ")) }
        switch way {
        case .live: write([done, open].filter { !$0.isEmpty }.joined(separator: " "))
        case .typing: type(done)
        case .untried, .lost: break
        }
    }

    /// False if the field doesn't hold all of it. A space follows, for the next dictation.
    func finish(_ text: String) -> Bool {
        show(done: text + " ", open: "")
        return (way == .live || way == .typing) && written == text + " "
    }

    /// The words can still be changed.
    var canReplace: Bool { way == .live }

    /// Puts tidied text in the place of what was said. False if the field stays as it was.
    func replace(with tidied: String) -> Bool {
        guard way == .live else { return false }
        let lines = tidied.split(separator: "\n")
        let new = (field.takesLines ? tidied : lines.joined(separator: " ")) + " "
        // A new line sent as a key could send a message, so several lines are pasted.
        guard byKeys, new.contains("\n") else {
            write(new)
            return way == .live
        }
        guard field.isInFront, holds(written) else { return false }
        let old = NSRange(location: start, length: written.utf16.count)
        guard select(old, letters: written.count) else { return false }
        field.paste(new)
        way = .lost
        if field.caret == old {
            field.unselect()
            return false
        }
        return true
    }

    /// Takes it out again, where that is possible.
    func undo() { if way == .live { write("") } }

    private func begin(_ text: String) {
        guard !text.isEmpty else { return }
        guard !field.onlyTypes, let caret = field.caret else { return way = .typing }
        start = caret.location
        field.replaceSelection(text)
        if arrives(text) {
            (way, written) = (.live, text)
        } else {
            // Some apps say yes and do nothing. Typing is safe only if nothing happened.
            guard field.caret == caret, field.isInFront else { return way = .lost }
            field.type(text)
            (way, written, byKeys) = (arrives(text) ? .live : .typing, text, true)
        }
    }

    private func write(_ text: String) {
        guard text != written else { return }
        guard field.isInFront, holds(written) else { return way = .lost }
        let same = zip(written, text).prefix { $0 == $1 }.reduce(0) { $0 + String($1.0).utf16.count }
        let old = NSRange(location: start + same, length: written.utf16.count - same)
        if old.length > 0 {
            let letters = written.count - zip(written, text).prefix { $0 == $1 }.count
            guard select(old, letters: letters) else { return way = .lost }
        }
        let new = String(decoding: Array(text.utf16.dropFirst(same)), as: UTF16.self)
        if byKeys { field.type(new) } else { field.replaceSelection(new) }
        guard arrives(text) else { return way = .lost }
        written = text
    }

    private func select(_ old: NSRange, letters: Int) -> Bool {
        field.select(old)
        if byKeys, !waits({ field.caret == old }) {
            guard holds(written) else { return false }
            field.selectBack(letters)
        }
        return waits { field.caret == old }
    }

    private func type(_ text: String) {
        guard text != written else { return }
        guard field.isInFront, text.hasPrefix(written) else { return way = .lost }
        field.type(String(text.dropFirst(written.count)))
        written = text
    }

    private func holds(_ text: String) -> Bool {
        let length = text.utf16.count
        return field.caret == NSRange(location: start + length, length: 0)
            && (length == 0 || same(field.text(in: NSRange(location: start, length: length)), text))
    }

    /// Browsers keep some spaces as ones that don't break.
    private func same(_ found: String?, _ text: String) -> Bool {
        found?.replacingOccurrences(of: "\u{a0}", with: " ") == text.replacingOccurrences(of: "\u{a0}", with: " ")
    }

    private func arrives(_ text: String) -> Bool { waits { holds(text) } }

    private func waits(_ met: () -> Bool) -> Bool {
        let end = Date() + patience
        while !met() {
            if Date() >= end { return false }
            Thread.sleep(forTimeInterval: 0.02)
        }
        return true
    }
}

/// A field found through Accessibility.
final class AppField: TextTarget {
    enum Found {
        case field(AppField)
        case none
        /// Some apps don't say. Chrome and Slack are examples, at first.
        case unclear
    }

    private let element: AXUIElement
    private let app: AXUIElement
    private let process: pid_t

    private init(_ element: AXUIElement, _ app: AXUIElement, _ process: pid_t) {
        (self.element, self.app, self.process) = (element, app, process)
    }

    static func find(in process: pid_t) -> Found {
        let app = AXUIElementCreateApplication(process)
        AXUIElementSetMessagingTimeout(app, 0.5)
        guard let element = focused(app) else {
            wake(app)
            return .unclear
        }
        AXUIElementSetMessagingTimeout(element, 0.5)
        let role = read(element, kAXRoleAttribute) as? String ?? ""
        // Never into passwords.
        if read(element, kAXSubroleAttribute) as? String == kAXSecureTextFieldSubrole { return .none }
        if [kAXTextFieldRole, kAXTextAreaRole, kAXComboBoxRole].contains(role) { return .field(AppField(element, app, process)) }
        if ["AXWebArea", kAXGroupRole, kAXWindowRole, kAXUnknownRole, ""].contains(role) {
            wake(app)
            return .unclear
        }
        return .none
    }

    /// Asks browsers, and apps made with one, to say which field is in use.
    private static func wake(_ app: AXUIElement) {
        for name in ["AXManualAccessibility", "AXEnhancedUserInterface"] {
            if AXUIElementSetAttributeValue(app, name as CFString, kCFBooleanTrue) == .success { return }
        }
    }

    var onlyTypes: Bool {
        let terminals = [
            "com.apple.Terminal", "com.googlecode.iterm2", "com.mitchellh.ghostty", "dev.warp.Warp-Stable", "net.kovidgoyal.kitty",
            "org.alacritty", "com.github.wez.wezterm",
        ]
        return terminals.contains(NSRunningApplication(processIdentifier: process)?.bundleIdentifier ?? "")
    }

    private static func read(_ element: AXUIElement, _ name: String) -> CFTypeRef? {
        var value: CFTypeRef?
        return AXUIElementCopyAttributeValue(element, name as CFString, &value) == .success ? value : nil
    }

    private static func focused(_ app: AXUIElement) -> AXUIElement? {
        guard let value = read(app, kAXFocusedUIElementAttribute), CFGetTypeID(value) == AXUIElementGetTypeID() else { return nil }
        return (value as! AXUIElement)
    }

    var isInFront: Bool {
        guard NSWorkspace.shared.frontmostApplication?.processIdentifier == process, let now = Self.focused(app) else { return false }
        return CFEqual(now, element)
    }

    var caret: NSRange? {
        guard let value = Self.read(element, kAXSelectedTextRangeAttribute), CFGetTypeID(value) == AXValueGetTypeID() else { return nil }
        var range = CFRange()
        guard AXValueGetValue(value as! AXValue, .cfRange, &range), range.location >= 0, range.length >= 0 else { return nil }
        return NSRange(location: range.location, length: range.length)
    }

    func text(in range: NSRange) -> String? {
        var wanted = CFRange(location: range.location, length: range.length)
        guard let value = AXValueCreate(.cfRange, &wanted) else { return nil }
        var found: CFTypeRef?
        let name = kAXStringForRangeParameterizedAttribute as CFString
        if AXUIElementCopyParameterizedAttributeValue(element, name, value, &found) == .success, let text = found as? String { return text }
        guard let all = Self.read(element, kAXValueAttribute) as? NSString, NSMaxRange(range) <= all.length else { return nil }
        return all.substring(with: range)
    }

    func select(_ range: NSRange) {
        var wanted = CFRange(location: range.location, length: range.length)
        guard let value = AXValueCreate(.cfRange, &wanted) else { return }
        AXUIElementSetAttributeValue(element, kAXSelectedTextRangeAttribute as CFString, value)
    }

    func replaceSelection(_ new: String) {
        AXUIElementSetAttributeValue(element, kAXSelectedTextAttribute as CFString, new as CFString)
    }

    var takesLines: Bool { Self.read(element, kAXRoleAttribute) as? String == kAXTextAreaRole }

    func unselect() { press(kVK_RightArrow, [.maskNumericPad, .maskSecondaryFn]) }

    func paste(_ new: String) {
        let board = NSPasteboard.general
        let before = (board.pasteboardItems ?? []).map { item in
            let copy = NSPasteboardItem()
            for type in item.types { item.data(forType: type).map { _ = copy.setData($0, forType: type) } }
            return copy
        }
        let item = NSPasteboardItem()
        item.setString(new, forType: .string)
        // Clipboard histories skip this.
        item.setString("", forType: NSPasteboard.PasteboardType("org.nspasteboard.TransientType"))
        board.clearContents()
        board.writeObjects([item])
        let mine = board.changeCount
        let old = caret
        press(kVK_ANSI_V, .maskCommand)
        let end = Date() + 1
        while caret == old, Date() < end { Thread.sleep(forTimeInterval: 0.02) }
        // Some apps read the clipboard a little later.
        Thread.sleep(forTimeInterval: 0.3)
        guard board.changeCount == mine else { return }
        board.clearContents()
        board.writeObjects(before)
    }

    func selectBack(_ letters: Int) {
        for _ in 0..<letters { press(kVK_LeftArrow, [.maskShift, .maskNumericPad, .maskSecondaryFn]) }
    }

    private func press(_ key: Int, _ flags: CGEventFlags) {
        for down in [true, false] {
            let event = CGEvent(keyboardEventSource: nil, virtualKey: CGKeyCode(key), keyDown: down)
            event?.flags = flags
            event?.post(tap: .cgSessionEventTap)
        }
        Thread.sleep(forTimeInterval: 0.002)
    }

    func type(_ new: String) {
        // Typing nothing over a selection empties it.
        guard !new.isEmpty else { return press(kVK_Delete, []) }
        // One event holds about 20 letters. None is cut in two.
        var part: [UInt16] = []
        func send() {
            guard !part.isEmpty else { return }
            for down in [true, false] {
                let event = CGEvent(keyboardEventSource: nil, virtualKey: 0, keyDown: down)
                event?.flags = []
                event?.keyboardSetUnicodeString(stringLength: part.count, unicodeString: part)
                event?.post(tap: .cgSessionEventTap)
            }
            part = []
            Thread.sleep(forTimeInterval: 0.004)
        }
        for letter in new {
            if part.count + String(letter).utf16.count > 18 { send() }
            part += Array(String(letter).utf16)
        }
        send()
    }
}

/// Finds the field the user is in and writes there, one thing at a time and away from the main
/// thread. If words come faster than an app takes them, only the newest are written.
final class LiveWriter: @unchecked Sendable {
    enum End: Sendable {
        case written
        /// As keys, so it can't be changed any more.
        case typed
        case noField, unclear, incomplete
    }

    /// Everything below is used only on this queue, except `newest`.
    private let queue = DispatchQueue(label: "kural.typing", qos: .userInitiated)
    private var live: LiveText?
    private let lock = NSLock()
    private var newest = 0
    /// Told whether the words are in a field.
    private let places: @Sendable (Bool) -> Void

    init(_ places: @escaping @Sendable (Bool) -> Void) { self.places = places }

    /// Browsers need a moment before they say which field is in use.
    func prepare() { queue.async { [self] in _ = look() } }

    private func next() -> Int {
        lock.withLock {
            newest += 1
            return newest
        }
    }

    private func look() -> AppField.Found? {
        guard live == nil else { return nil }
        guard let app = NSWorkspace.shared.frontmostApplication else { return AppField.Found.none }
        let found = AppField.find(in: app.processIdentifier)
        if case .field(let field) = found { live = LiveText(field) }
        return found
    }

    func show(done: String, open: String) {
        let mine = next()
        queue.async { [self] in
            guard lock.withLock({ newest == mine }), !(done + open).isEmpty else { return }
            _ = look()
            live?.show(done: done, open: open)
            places(live?.isWriting == true)
        }
    }

    func finish(_ text: String) async -> End {
        _ = next()
        return await withCheckedContinuation { answer in
            queue.async { [self] in
                let found = look()
                if let live {
                    let whole = live.finish(text)
                    return answer.resume(returning: !whole ? .incomplete : live.canReplace ? .written : .typed)
                }
                if case .unclear = found { return answer.resume(returning: .unclear) }
                answer.resume(returning: .noField)
            }
        }
    }

    func replace(with tidied: String) async -> Bool {
        await withCheckedContinuation { answer in
            queue.async { [self] in answer.resume(returning: live?.replace(with: tidied) ?? false) }
        }
    }

    func undo() {
        _ = next()
        queue.async { [self] in live?.undo() }
    }
}
