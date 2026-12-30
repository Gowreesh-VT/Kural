import AVFoundation

/// Turns a device's sound into 16 kHz, and keeps its times right.
final class Resampler {
    static let rate = 16_000.0
    private let from: AVAudioFormat
    private let to: AVAudioFormat
    private var converter: AVAudioConverter
    private var taken = 0.0
    private var given = 0.0
    private var lastEnd: Double?

    init?(rate: Double) {
        guard let from = AVAudioFormat(commonFormat: .pcmFormatFloat32, sampleRate: rate, channels: 1, interleaved: false),
            let to = AVAudioFormat(commonFormat: .pcmFormatInt16, sampleRate: Self.rate, channels: 1, interleaved: true),
            let converter = AVAudioConverter(from: from, to: to)
        else { return nil }
        converter.primeMethod = .none
        (self.from, self.to, self.converter) = (from, to, converter)
    }

    /// `endMs` is when the last of `samples` was captured. Returns the same for the result, which
    /// is a little earlier, because the converter keeps some sound back.
    func convert(_ samples: UnsafeBufferPointer<Float>, endMs: Double) -> (endMs: Double, audio: [Int16])? {
        let length = Double(samples.count) / from.sampleRate * 1000
        // A break in the sound: don't blend its two sides.
        if let lastEnd, abs(endMs - length - lastEnd) > 100 {
            converter.reset()
            (taken, given) = (0, 0)
        }
        lastEnd = endMs
        let room = AVAudioFrameCount(Double(samples.count) * Self.rate / from.sampleRate) + 64
        guard !samples.isEmpty, let input = AVAudioPCMBuffer(pcmFormat: from, frameCapacity: AVAudioFrameCount(samples.count)),
            let output = AVAudioPCMBuffer(pcmFormat: to, frameCapacity: room), let base = samples.baseAddress
        else { return nil }
        input.floatChannelData![0].update(from: base, count: samples.count)
        input.frameLength = AVAudioFrameCount(samples.count)
        var handed = false
        let status = converter.convert(to: output, error: nil) { _, state in
            state.pointee = handed ? .noDataNow : .haveData
            defer { handed = true }
            return handed ? nil : input
        }
        guard status != .error else { return nil }
        taken += Double(samples.count) / from.sampleRate * 1000
        given += Double(output.frameLength) / Self.rate * 1000
        guard output.frameLength > 0 else { return nil }
        let audio = Array(UnsafeBufferPointer(start: output.int16ChannelData![0], count: Int(output.frameLength)))
        return (endMs - (taken - given), audio)
    }
}
