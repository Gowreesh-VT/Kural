import AppKit
import ApplicationServices
import Capture

/// Names a meeting after its call window (VIEW-8). Reading other apps' windows needs the user's
/// permission under Accessibility, and Kural works without it.
enum CallTitle {
    static var allowed: Bool { AXIsProcessTrusted() }

    /// Shows the system's own question, once.
    static func ask() {
        _ = AXIsProcessTrustedWithOptions([kAXTrustedCheckOptionPrompt.takeUnretainedValue() as String: true] as CFDictionary)
    }

    /// Not for the main thread: another app may be slow to answer.
    static func read(_ app: CallApp) -> String? {
        guard allowed else { return nil }
        for running in NSRunningApplication.runningApplications(withBundleIdentifier: app.id) {
            let element = AXUIElementCreateApplication(running.processIdentifier)
            AXUIElementSetMessagingTimeout(element, 0.5)
            var found: CFTypeRef?
            guard AXUIElementCopyAttributeValue(element, kAXWindowsAttribute as CFString, &found) == .success,
                let windows = found as? [AXUIElement]
            else { continue }
            for window in windows {
                var title: CFTypeRef?
                AXUIElementCopyAttributeValue(window, kAXTitleAttribute as CFString, &title)
                if let title = title as? String, let name = clean(title, browser: app.isBrowser) { return name }
            }
        }
        return nil
    }

    /// The meeting's own name, or `nil` if the title doesn't hold one. Only titles that are sure
    /// to be a meeting count, because others can be private.
    static func clean(_ title: String, browser: Bool) -> String? {
        let teams = title.components(separatedBy: " | ")
        if teams.count == 2, teams[1].hasPrefix("Microsoft Teams") {
            let name = teams[0].trimmingCharacters(in: .whitespaces)
            return ["Chat", "Calendar", "Calls", "Activity", "Teams", "Files", "Meeting", ""].contains(name) ? nil : name
        }
        guard browser else { return nil }
        let parts = title.replacingOccurrences(of: " – ", with: " - ").components(separatedBy: " - ")
        guard parts.count > 1, ["Meet", "Google Meet"].contains(parts[0].trimmingCharacters(in: .whitespaces)) else { return nil }
        let name = parts.dropFirst().prefix { part in
            !["Camera", "Microphone", "Audio playing", "Google Chrome", "Microsoft", "Brave", "Chromium"].contains { part.hasPrefix($0) }
        }
        .joined(separator: " - ").trimmingCharacters(in: .whitespaces)
        let isCode = name.range(of: "^[a-z]{3}-[a-z]{4}-[a-z]{3}$", options: .regularExpression) != nil
        return name.isEmpty || isCode ? nil : name
    }
}
