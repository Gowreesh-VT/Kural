import AppKit
import CoreAudio
import Darwin

/// An app whose sound can be recorded.
public struct CallApp: Identifiable, Hashable, Sendable {
    /// Bundle id.
    public let id: String
    public let name: String
    public let isBrowser: Bool
    let folder: String

    init(id: String, name: String, folder: String) {
        (self.id, self.name, self.folder) = (id, name, folder)
        isBrowser = Self.browsers.contains(id)
    }

    static let browsers: Set<String> = [
        "com.google.Chrome", "com.microsoft.edgemac", "com.apple.Safari", "company.thebrowser.Browser",
        "company.thebrowser.dia", "com.brave.Browser", "org.mozilla.firefox", "com.operasoftware.Opera",
        "com.vivaldi.Vivaldi", "app.zen-browser.zen", "ai.perplexity.comet",
    ]
    static let calls: Set<String> = [
        "us.zoom.xos", "com.microsoft.teams2", "com.microsoft.teams2.modulehost", "com.microsoft.teams",
        "net.whatsapp.WhatsApp", "com.tinyspeck.slackmacgap", "com.hnc.Discord", "com.apple.FaceTime",
        "com.google.Chrome.app.kjgfgldnnfoeklkmfkjfagphfepbbdan", "com.cisco.webexmeetingsapp",
        "cisco-systems.spark", "com.electron.uberconference", "com.gather.gather", "com.larksuite.larkapp",
        "com.tencent.tencentmeeting",
    ]
    var isKnown: Bool { isBrowser || Self.calls.contains(id) }
}

/// One process that has used sound.
struct SoundProcess: Equatable {
    let object: AudioObjectID
    let pid: pid_t
    let bundle: String
    let path: String
    let usesMic: Bool
    let playsSound: Bool
}

extension CallApp {
    /// Helpers live inside the app's own folder. Safari's sound comes from a shared system process.
    func owns(_ process: SoundProcess) -> Bool {
        process.path.hasPrefix(folder + "/") || process.bundle == id || process.bundle.hasPrefix(id + ".helper")
            || (id == "com.apple.Safari" && process.bundle == "com.apple.WebKit.GPU")
            || (id == "com.microsoft.teams2" && process.bundle == "com.microsoft.teams2.modulehost")
    }
}

public enum CallApps {
    static func processes() -> [SoundProcess] {
        systemObject.readObjects(kAudioHardwarePropertyProcessObjectList).compactMap { object in
            guard let pid = object.read(kAudioProcessPropertyPID, as: pid_t(0)), pid != getpid() else { return nil }
            var path = [CChar](repeating: 0, count: 4 * Int(MAXPATHLEN))
            proc_pidpath(pid, &path, UInt32(path.count))
            return SoundProcess(
                object: object, pid: pid, bundle: object.readString(kAudioProcessPropertyBundleID) ?? "",
                path: String(cString: path),
                usesMic: object.read(kAudioProcessPropertyIsRunningInput, as: UInt32(0)) == 1,
                playsSound: object.read(kAudioProcessPropertyIsRunningOutput, as: UInt32(0)) == 1)
        }
    }

    /// Open apps that have used sound, call apps first.
    public static func open() -> [CallApp] {
        let processes = processes()
        return NSWorkspace.shared.runningApplications.compactMap { app -> CallApp? in
            guard app.activationPolicy == .regular, app.processIdentifier != getpid(), let id = app.bundleIdentifier,
                let folder = app.bundleURL?.resolvingSymlinksInPath().path
            else { return nil }
            let found = CallApp(id: id, name: app.localizedName ?? id, folder: folder)
            return processes.contains(where: found.owns) ? found : nil
        }
        .sorted { ($0.isKnown ? 0 : 1, $0.name) < ($1.isKnown ? 0 : 1, $1.name) }
    }

    #if DEBUG
        public static let demo = CallApp(id: "us.zoom.xos", name: "Zoom", folder: "/Zoom")
        public static let secondDemo = CallApp(id: "com.google.Chrome", name: "Google Chrome", folder: "/Applications/Google Chrome.app")
    #endif

    /// Known apps that are using the microphone, call apps first (DET-1).
    public static func inCall() -> [CallApp] {
        let processes = processes().filter(\.usesMic)
        if processes.isEmpty { return [] }
        return open().filter { app in app.isKnown && processes.contains(where: app.owns) }.sorted { !$0.isBrowser && $1.isBrowser }
    }

    /// The call that is going on now (REC-14): a known app using the microphone, or `nil`.
    public static func current() -> CallApp? { pick(open(), processes()) }

    static func pick(_ apps: [CallApp], _ processes: [SoundProcess]) -> CallApp? {
        let known = apps.filter(\.isKnown)
        func using(_ apps: [CallApp], _ test: (SoundProcess) -> Bool) -> CallApp? {
            apps.first { app in processes.contains { app.owns($0) && test($0) } }
        }
        // A browser may only be playing a video, so it counts only if it uses the microphone.
        let calls = known.filter { !$0.isBrowser }
        return using(calls, \.usesMic) ?? using(known, \.usesMic) ?? using(calls, \.playsSound)
    }
}
