import AVFoundation
import CoreAudio

/// Is macOS really letting Kural hear other apps? It plays a short tone and listens for it through
/// a separate tap on Kural itself (PRD 11.9 G). Zeros alone can't tell, since the call may be quiet.
public enum SystemSoundCheck {
    /// `audible` plays a clear chime. Otherwise a tone too quiet to notice.
    public static func run(audible: Bool) async -> Bool {
        for _ in 0..<2 {
            if (try? await listen(audible: audible)) == true { return true }
        }
        return false
    }

    private static func listen(audible: Bool) async throws -> Bool {
        let (hertz, level) = audible ? (660.0, 0.2) : (80.0, 0.0003)
        let engine = AVAudioEngine()
        let player = AVAudioPlayerNode()
        engine.attach(player)
        let format = AVAudioFormat(standardFormatWithSampleRate: 48_000, channels: 1)!
        engine.connect(player, to: engine.mainMixerNode, format: format)
        try engine.start()
        defer { engine.stop() }
        // macOS knows a process only once it uses sound.
        try await Task.sleep(for: .milliseconds(100))
        guard let own = Tap.own() else { return false }
        let tap = try Tap(.only([own]))
        let queue = DispatchQueue(label: "kural.check")
        var heard: [Int16] = []
        let reader = try DeviceReader(device: tap.device, rate: tap.rate, queue: queue) { _, audio in heard += audio }
        try await Task.sleep(for: .milliseconds(200))
        play(tone(hertz, level, format), on: player)
        try await Task.sleep(for: .milliseconds(500))
        return withExtendedLifetime((tap, reader)) {
            queue.sync {
                reader.drain()
                return contains(heard, hertz, level: level)
            }
        }
    }

    private static func play(_ buffer: AVAudioPCMBuffer, on player: AVAudioPlayerNode) {
        player.scheduleBuffer(buffer, completionHandler: nil)
        player.play()
    }

    static func tone(_ hertz: Double, _ level: Double, _ format: AVAudioFormat) -> AVAudioPCMBuffer {
        let count = Int(format.sampleRate / 5)
        let buffer = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: AVAudioFrameCount(count))!
        buffer.frameLength = AVAudioFrameCount(count)
        for i in 0..<count {
            // Fades in and out, so there is no click.
            let fade = min(1, Double(min(i, count - i)) / (format.sampleRate * 0.02))
            buffer.floatChannelData![0][i] = Float(sin(2 * .pi * hertz * Double(i) / format.sampleRate) * level * fade)
        }
        return buffer
    }

    /// Whether any tenth of a second has the tone, at a quarter of its level or more.
    static func contains(_ audio: [Int16], _ hertz: Double, level: Double) -> Bool {
        let size = 1600
        return stride(from: 0, to: max(0, audio.count - size + 1), by: size / 2).contains { start in
            var (sine, cosine) = (0.0, 0.0)
            for i in 0..<size {
                let angle = 2 * .pi * hertz * Double(i) / Resampler.rate
                let sample = Double(audio[start + i]) / 32768
                sine += sample * sin(angle)
                cosine += sample * cos(angle)
            }
            return 2 * (sine * sine + cosine * cosine).squareRoot() / Double(size) > level / 4
        }
    }
}
