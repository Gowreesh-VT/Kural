import Foundation

/// The only public door to Muesli's Indic-Transcribe code. Always passes Tamil:
/// its own default (Hindi) puts Tamil in Hindi script.
public final class Flex {
    public enum Model: String { case flex, core }
    public enum Letters: String { case mixed, native, romanized }
    public enum Failure: Error { case tokenLimit, failed(String) }

    private let runtime: BodhanCoreML

    public init(folder: URL, model: Model) throws {
        runtime = try BodhanCoreML(root: folder, model: model == .core ? .coreInt8 : .flexInt8)
        try runtime.warmupEncoderShapes()
    }

    /// 16 kHz mono samples, 30 seconds at most.
    public func transcribe(_ samples: [Float], letters: Letters) throws -> (text: String, sure: [Float]) {
        do {
            let result = try runtime.transcribe(samples: samples, language: "ta", outputMode: BodhanOutputMode(rawValue: letters.rawValue)!)
            return (result.text, result.sure)
        } catch let error as NSError where error.domain == "BodhanASR" && (error.code == 6 || error.code == 31) {
            throw Failure.tokenLimit
        } catch {
            throw Failure.failed(error.localizedDescription)
        }
    }
}

/// A word is as sure as its least sure piece. "▁" starts a new word.
public func wordSureness(pieces: [String], sure: [Float]) -> [Float] {
    var words: [Float] = []
    var inWord = false
    for (piece, sure) in zip(pieces, sure) {
        for (i, part) in piece.split(separator: "▁", omittingEmptySubsequences: false).enumerated() {
            if i > 0 { inWord = false }
            guard !part.isEmpty else { continue }
            if inWord { words[words.count - 1] = min(words[words.count - 1], sure) } else { words.append(sure) }
            inWord = true
        }
    }
    return words
}
