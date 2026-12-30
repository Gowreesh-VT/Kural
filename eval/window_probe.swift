// Shows what a Google Meet or Zoom window tells accessibility tools, with every name hidden
// (PRD 11.5). Run it during a call, with the call's tab in front:
//
//     swift eval/window_probe.swift 60
//
// The terminal needs Accessibility permission. It reads for that many seconds, prints how each
// part looks and what changed, and saves the same text in eval/output/, which git ignores.
import AppKit
import ApplicationServices

let seconds = CommandLine.arguments.dropFirst().first.flatMap(Double.init) ?? 60

/// Words of the call app itself. All other text becomes "x".
let own: Set<String> = [
    "speaking", "talking", "muted", "unmuted", "mute", "unmute", "microphone", "mic", "camera", "video", "audio", "on", "off", "is",
    "pin", "presenting", "presentation", "participant", "participants", "people", "host", "meeting", "you", "more", "actions", "options",
    "active", "speaker", "computer", "contributors", "everyone", "tile", "raised", "hand", "chat",
]

func hide(_ text: String) -> String {
    text.split(whereSeparator: { !$0.isLetter && !$0.isNumber })
        .map { own.contains($0.lowercased()) ? String($0) : "x" }.joined(separator: " ")
}

func value(_ element: AXUIElement, _ name: String) -> CFTypeRef? {
    var found: CFTypeRef?
    return AXUIElementCopyAttributeValue(element, name as CFString, &found) == .success ? found : nil
}
func text(_ element: AXUIElement, _ name: String) -> String { value(element, name) as? String ?? "" }

/// Class names such as "BlxGDf" are how a page marks who is speaking. They hold no names.
func describe(_ element: AXUIElement) -> String {
    var parts = [text(element, kAXRoleAttribute)]
    for name in [kAXTitleAttribute, kAXDescriptionAttribute, kAXValueAttribute, kAXHelpAttribute] {
        let shown = hide(text(element, name))
        if !shown.isEmpty { parts.append("\(name.dropFirst(2).lowercased())=\"\(shown)\"") }
    }
    let classes = (value(element, "AXDOMClassList") as? [String] ?? []).sorted()
    if !classes.isEmpty { parts.append("class=" + classes.joined(separator: ".")) }
    return parts.joined(separator: " ")
}

func walk(_ element: AXUIElement, _ path: String, _ depth: Int, _ found: inout [(path: String, depth: Int, text: String)]) {
    guard depth < 60, found.count < 6000 else { return }
    found.append((path, depth, describe(element)))
    for (i, child) in (value(element, kAXChildrenAttribute) as? [AXUIElement] ?? []).enumerated() {
        walk(child, "\(path)/\(i)", depth + 1, &found)
    }
}

/// Only the call: Zoom's meeting window, or the web page inside a browser window showing Meet.
func call() -> (app: AXUIElement, top: AXUIElement, name: String)? {
    for app in NSWorkspace.shared.runningApplications {
        let id = app.bundleIdentifier ?? ""
        let zoom = id == "us.zoom.xos"
        guard zoom || ["com.google.Chrome", "com.microsoft.edgemac", "com.brave.Browser", "com.apple.Safari"].contains(id) else { continue }
        let element = AXUIElementCreateApplication(app.processIdentifier)
        for window in value(element, kAXWindowsAttribute) as? [AXUIElement] ?? [] {
            let title = text(window, kAXTitleAttribute)
            if zoom, title.contains("Meeting") { return (element, window, "Zoom") }
            if !zoom, title.hasPrefix("Meet"), let page = page(in: window, 0) { return (element, page, "Google Meet, in \(id)") }
        }
    }
    return nil
}

func page(in element: AXUIElement, _ depth: Int) -> AXUIElement? {
    if text(element, kAXRoleAttribute) == "AXWebArea" { return element }
    guard depth < 20 else { return nil }
    for child in value(element, kAXChildrenAttribute) as? [AXUIElement] ?? [] {
        if let found = page(in: child, depth + 1) { return found }
    }
    return nil
}

guard AXIsProcessTrustedWithOptions([kAXTrustedCheckOptionPrompt.takeUnretainedValue() as String: true] as CFDictionary) else {
    print("Allow this terminal under System Settings, Privacy & Security, Accessibility. Then run it again.")
    exit(1)
}
guard let (app, top, name) = call() else {
    print("No call found. Open the Meet tab or the Zoom meeting window, then run it again.")
    exit(1)
}
var lines = ["App: \(name)"]

// Chrome describes its pages only while something asks for it. Put back afterwards.
let switches = ["AXEnhancedUserInterface", "AXManualAccessibility"]
let before = switches.map { value(app, $0) as? Bool ?? false }
for name in switches { AXUIElementSetAttributeValue(app, name as CFString, kCFBooleanTrue) }
sleep(3)

var last: [String: String] = [:]
var changes: [String: Int] = [:]
var slowest = 0.0
var first: [(path: String, depth: Int, text: String)] = []
let end = Date().addingTimeInterval(seconds)
while Date() < end {
    let from = Date()
    var found: [(path: String, depth: Int, text: String)] = []
    walk(top, "", 0, &found)
    slowest = max(slowest, Date().timeIntervalSince(from))
    if found.count > first.count { first = found }
    for part in found {
        if let old = last[part.path], old != part.text { changes["\(part.path)\n    \(old)\n    \(part.text)", default: 0] += 1 }
        last[part.path] = part.text
    }
    Thread.sleep(forTimeInterval: 0.5)
}
for (name, was) in zip(switches, before) where !was { AXUIElementSetAttributeValue(app, name as CFString, kCFBooleanFalse) }

lines.append("Parts: \(first.count). Slowest look: \(String(format: "%.2f", slowest)) s")
lines.append("\nCHANGES, most common first")
lines += changes.sorted { $0.value > $1.value }.prefix(80).map { "\($0.value)x \($0.key)" }
lines.append("\nPARTS")
lines += first.map { String(repeating: "  ", count: $0.depth) + $0.text }
let result = lines.joined(separator: "\n")
print(result.prefix(6000))
let file = URL(filePath: #filePath).deletingLastPathComponent().appending(path: "output/window.txt")
try? FileManager.default.createDirectory(at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
try result.write(to: file, atomically: true, encoding: .utf8)
print("\nSaved in \(file.path)")
