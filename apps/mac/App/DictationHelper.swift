import Foundation

/// The program that runs the speech model for one dictation. It starts in a tenth of a second and
/// is gone afterwards, so that no memory is used in between. What was said is only ever in memory.
final class DictationHelper: @unchecked Sendable {
    enum Reply: Equatable {
        case ready
        case live(done: String, open: String)
        case finished(String)
    }

    private struct Line: Decodable {
        var ready: Bool?
        var done: String?
        var open: String?
        var text: String?
    }

    private let process = Process()
    private let sound = Pipe()
    /// Sound waits here if the helper is slow, and never holds up the microphone.
    private let queue = DispatchQueue(label: "kural.dictation", qos: .userInitiated)

    /// `heard` gets nil once the helper has ended, for whatever reason.
    init(_ command: [String], heard: @escaping @Sendable (Reply?) -> Void) throws {
        let output = Pipe()
        process.executableURL = URL(filePath: command[0])
        process.arguments = Array(command.dropFirst())
        process.qualityOfService = .userInitiated
        (process.standardInput, process.standardOutput, process.standardError) = (sound, output, FileHandle.nullDevice)
        // Writing to a helper that has ended must fail, not end Kural.
        _ = fcntl(sound.fileHandleForWriting.fileDescriptor, F_SETNOSIGPIPE, 1)
        try process.run()
        Thread.detachNewThread {
            var rest = Data()
            while case let more = output.fileHandleForReading.availableData, !more.isEmpty {
                rest += more
                while let end = rest.firstIndex(of: 10) {
                    if let reply = Self.read(String(decoding: rest[..<end], as: UTF8.self)) { heard(reply) }
                    rest = Data(rest[(end + 1)...])
                }
            }
            heard(nil)
        }
    }

    static func read(_ line: String) -> Reply? {
        guard let line = try? JSONDecoder().decode(Line.self, from: Data(line.utf8)) else { return nil }
        if let text = line.text { return .finished(text) }
        if let done = line.done { return .live(done: done, open: line.open ?? "") }
        return line.ready == true ? .ready : nil
    }

    /// 16 kHz sound.
    func hear(_ audio: [Int16]) {
        queue.async { [sound] in try? sound.fileHandleForWriting.write(contentsOf: audio.withUnsafeBytes { Data($0) }) }
    }

    /// Nothing more will be said. The whole text follows.
    func finish() { queue.async { [sound] in try? sound.fileHandleForWriting.close() } }

    func quit() { if process.isRunning { process.terminate() } }
}
