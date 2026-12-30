import AVFoundation
import KuralEngine
import Observation

/// Plays a meeting, reading a little at a time so that long ones start at once.
@MainActor @Observable
final class Player {
    private(set) var playing = false
    private(set) var positionMs: Int64 = 0
    private(set) var failed = false

    @ObservationIgnored private let output = AVAudioEngine()
    @ObservationIgnored private let node = AVAudioPlayerNode()
    @ObservationIgnored private let format = AVAudioFormat(standardFormatWithSampleRate: 16_000, channels: 1)!
    @ObservationIgnored private var feeding: Task<Void, Never>?
    private nonisolated static let pieceMs: Int64 = 5000

    init() {
        output.attach(node)
        output.connect(node, to: output.mainMixerNode, format: format)
    }

    /// Plays to `end`, or to the end of the meeting.
    func play(_ meeting: Meeting, from start: Int64, to end: Int64? = nil, with engine: Engine) {
        stop()
        let end = min(end ?? meeting.durationMs, meeting.durationMs)
        positionMs = max(0, min(start, meeting.durationMs))
        failed = false
        do { try output.start() } catch {
            failed = true
            return
        }
        playing = true
        node.play()
        let start = positionMs
        feeding = Task {
            var at = start
            while !Task.isCancelled {
                let heard = start + played()
                positionMs = min(heard, end)
                if heard >= end { return stop() }
                if at < end, at - heard < 2 * Self.pieceMs {
                    let (from, length) = (at, min(Self.pieceMs, end - at))
                    let piece = await Task.detached { try? engine.readSound(meetingId: meeting.id, fromMs: from, lengthMs: length) }
                        .value
                    guard !Task.isCancelled else { return }
                    guard let piece, let buffer = mix(piece) else {
                        failed = true
                        return stop()
                    }
                    add(buffer)
                    at += Self.pieceMs
                }
                try? await Task.sleep(for: .milliseconds(100))
            }
        }
    }

    func stop() {
        feeding?.cancel()
        node.stop()
        output.stop()
        playing = false
    }

    func move(to position: Int64) { positionMs = position }

    private func add(_ buffer: AVAudioPCMBuffer) { node.scheduleBuffer(buffer, completionHandler: nil) }

    private func played() -> Int64 {
        guard let time = node.lastRenderTime, let own = node.playerTime(forNodeTime: time) else { return 0 }
        return max(0, Int64(Double(own.sampleTime) / own.sampleRate * 1000))
    }

    private func mix(_ sound: Sound) -> AVAudioPCMBuffer? {
        let count = max(sound.mic.count, sound.system.count)
        guard count > 0, let buffer = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: AVAudioFrameCount(count)) else { return nil }
        buffer.frameLength = AVAudioFrameCount(count)
        let out = buffer.floatChannelData![0]
        for i in 0..<count {
            let mic = i < sound.mic.count ? Float(sound.mic[i]) : 0
            let call = i < sound.system.count ? Float(sound.system[i]) : 0
            out[i] = max(-1, min(1, (mic + call) / 32768))
        }
        return buffer
    }
}
