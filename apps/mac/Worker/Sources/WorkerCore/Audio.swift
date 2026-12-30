import Foundation

public let sampleRate = 16000

/// Reads the plain WAV files Kural writes: 16 kHz, mono, 16-bit.
public func readWav(_ url: URL) throws -> [Float] {
    guard let bytes = try? Data(contentsOf: url), bytes.count >= 12,
        bytes.prefix(4) == Data("RIFF".utf8), bytes[8..<12] == Data("WAVE".utf8)
    else { throw Problem.badAudio }
    func number(_ at: Int, _ size: Int) -> Int { (0..<size).reduce(0) { $0 | Int(bytes[at + $1]) << (8 * $1) } }
    var at = 12
    var isRightFormat = false
    while at + 8 <= bytes.count {
        let size = number(at + 4, 4)
        let body = at + 8
        guard body + size <= bytes.count else { throw Problem.badAudio }
        if bytes[at..<at + 4] == Data("fmt ".utf8), size >= 16 {
            isRightFormat = number(body, 2) == 1 && number(body + 2, 2) == 1 && number(body + 4, 4) == sampleRate && number(body + 14, 2) == 16
        } else if bytes[at..<at + 4] == Data("data".utf8) {
            guard isRightFormat, size > 0 else { throw Problem.badAudio }
            return stride(from: body, to: body + size - 1, by: 2).map {
                Float(Int16(bitPattern: UInt16(bytes[$0]) | UInt16(bytes[$0 + 1]) << 8)) / 32768
            }
        }
        at = body + size + size % 2
    }
    throw Problem.badAudio
}

/// False for silence. The model runs to its limit and fails on silence, so it must never see it.
public func hasSound(_ samples: [Float]) -> Bool {
    let frame = sampleRate / 50
    var loud = 0
    for start in stride(from: 0, to: samples.count, by: frame) {
        let part = samples[start..<min(start + frame, samples.count)]
        let power = part.reduce(0) { $0 + $1 * $1 } / Float(part.count)
        if power > 1e-6 { loud += 1 }  // -60 dBFS
        if loud >= 5 { return true }  // 0.1 second
    }
    return false
}
