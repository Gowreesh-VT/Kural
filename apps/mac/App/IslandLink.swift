import Foundation
import Security

/// Lets the owner's own build of an island app show the recording around the camera and control it.
/// It is a file only this user can open, and only an app signed by whoever signed Kural is answered.
/// No meeting or person is named, and nothing goes on the network.
@MainActor
final class IslandLink {
    enum Command: String, CaseIterable { case record, stop, pause, star }

    /// One line of JSON. The other side counts the seconds itself.
    struct Status: Codable, Equatable {
        enum State: String, Codable { case idle, recording, paused }
        var state = State.idle
        /// Recorded before `since`.
        var before: TimeInterval = 0
        /// Seconds since 1970.
        var since: TimeInterval = 0

        init(_ live: Live?) {
            guard let live else { return }
            (state, before, since) = (live.paused ? .paused : .recording, live.before, live.since.timeIntervalSince1970)
        }
    }

    /// How loud it is now, from 0 to 1, whoever talks. It moves the island's bars.
    private struct Sound: Codable { let level: Double }

    /// The bundle identifier of the owner's build.
    nonisolated static let app = "app.kural.island"

    var status = Status(nil) { didSet { if status != oldValue { clients.keys.forEach(tell) } } }
    private let path: String
    private let trusts: (Int32) -> Bool
    private let heard: (Command) -> Void
    private let connected: (Bool) -> Void
    private var listener: DispatchSourceRead?
    private var clients: [Int32: (source: DispatchSourceRead, text: Data)] = [:]

    init(
        _ file: URL, trusts: @escaping (Int32) -> Bool = IslandLink.isOwners, connected: @escaping (Bool) -> Void,
        heard: @escaping (Command) -> Void
    ) {
        (path, self.trusts, self.connected, self.heard) = (file.path, trusts, connected, heard)
        listen()
    }

    private func listen() {
        let server = socket(AF_UNIX, SOCK_STREAM, 0)
        guard server >= 0, var address = Self.address(path) else { return }
        // What an earlier Kural left behind.
        unlink(path)
        let bound = withUnsafePointer(to: &address) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) { bind(server, $0, socklen_t(MemoryLayout<sockaddr_un>.size)) }
        }
        guard bound == 0, chmod(path, 0o600) == 0, Darwin.listen(server, 4) == 0 else {
            close(server)
            return
        }
        _ = fcntl(server, F_SETFL, O_NONBLOCK)
        let source = DispatchSource.makeReadSource(fileDescriptor: server, queue: .main)
        source.setEventHandler { [weak self] in MainActor.assumeIsolated { self?.accept(server) } }
        source.setCancelHandler { close(server) }
        source.resume()
        listener = source
    }

    private func accept(_ server: Int32) {
        let client = Darwin.accept(server, nil, nil)
        guard client >= 0 else { return }
        guard clients.count < 4, trusts(client) else {
            close(client)
            return
        }
        var on: Int32 = 1
        setsockopt(client, SOL_SOCKET, SO_NOSIGPIPE, &on, socklen_t(MemoryLayout<Int32>.size))
        _ = fcntl(client, F_SETFL, O_NONBLOCK)
        let source = DispatchSource.makeReadSource(fileDescriptor: client, queue: .main)
        source.setEventHandler { [weak self] in MainActor.assumeIsolated { self?.read(client) } }
        source.setCancelHandler { close(client) }
        clients[client] = (source, Data())
        source.resume()
        tell(client)
        if clients.count == 1 { connected(true) }
    }

    private func read(_ client: Int32) {
        var bytes = [UInt8](repeating: 0, count: 256)
        let count = Darwin.read(client, &bytes, bytes.count)
        if count < 0, errno == EAGAIN || errno == EINTR { return }
        guard count > 0, var text = clients[client]?.text else { return leave(client) }
        text.append(contentsOf: bytes[..<count])
        while let end = text.firstIndex(of: 10) {
            let line = String(decoding: text[text.startIndex..<end], as: UTF8.self)
            text = Data(text[(end + 1)...])
            if let command = Command(rawValue: line) { heard(command) }
        }
        // No command is this long.
        guard text.count < 64 else { return leave(client) }
        clients[client]?.text = text
    }

    /// About 15 times a second while recording.
    func sound(_ level: Double) {
        guard !clients.isEmpty else { return }
        clients.keys.forEach { send(Sound(level: (level * 100).rounded() / 100), to: $0) }
    }

    private func tell(_ client: Int32) { send(status, to: client) }

    private func send(_ what: some Encodable, to client: Int32) {
        guard var line = try? JSONEncoder().encode(what) else { return }
        line.append(10)
        let sent = line.withUnsafeBytes { write(client, $0.baseAddress, $0.count) }
        if sent != line.count { leave(client) }
    }

    private func leave(_ client: Int32) {
        guard let gone = clients.removeValue(forKey: client) else { return }
        gone.source.cancel()
        if clients.isEmpty { connected(false) }
    }

    /// `nil` if the path is too long for a socket.
    nonisolated static func address(_ path: String) -> sockaddr_un? {
        var address = sockaddr_un()
        address.sun_family = sa_family_t(AF_UNIX)
        let bytes = Array(path.utf8CString)
        guard bytes.count <= MemoryLayout.size(ofValue: address.sun_path) else { return nil }
        withUnsafeMutableBytes(of: &address.sun_path) { to in bytes.withUnsafeBytes { to.copyMemory(from: $0) } }
        return address
    }

    /// Whether the program at the other end is the owner's build, signed by the team that signed this Kural.
    nonisolated static func isOwners(_ client: Int32) -> Bool {
        var token = audit_token_t()
        var size = socklen_t(MemoryLayout<audit_token_t>.size)
        guard getsockopt(client, SOL_LOCAL, LOCAL_PEERTOKEN, &token, &size) == 0, let team = team() else { return false }
        let id = withUnsafeBytes(of: &token) { Data($0) }
        var code: SecCode?
        guard SecCodeCopyGuestWithAttributes(nil, [kSecGuestAttributeAudit: id] as CFDictionary, [], &code) == errSecSuccess, let code
        else { return false }
        var rule: SecRequirement?
        let text = "anchor apple generic and identifier \"\(app)\" and certificate leaf[subject.OU] = \"\(team)\""
        guard SecRequirementCreateWithString(text as CFString, [], &rule) == errSecSuccess else { return false }
        return SecCodeCheckValidity(code, [], rule) == errSecSuccess
    }

    /// `nil` for a build that isn't signed with an Apple certificate.
    nonisolated private static func team() -> String? {
        var code: SecCode?
        var file: SecStaticCode?
        var facts: CFDictionary?
        guard SecCodeCopySelf([], &code) == errSecSuccess, let code, SecCodeCopyStaticCode(code, [], &file) == errSecSuccess, let file,
            SecCodeCopySigningInformation(file, SecCSFlags(rawValue: kSecCSSigningInformation), &facts) == errSecSuccess
        else { return nil }
        let team = (facts as? [CFString: Any])?[kSecCodeInfoTeamIdentifier] as? String
        // It goes into a rule, so it must be nothing but a name.
        return team.flatMap { $0.allSatisfy { $0.isASCII && ($0.isLetter || $0.isNumber) } ? $0 : nil }
    }
}
