import Foundation

/// One request per line on stdin, one reply per line on stdout (PRD 11.9 H).
/// Requests and replies hold transcript text, so never log them.
public struct Request: Decodable, Equatable {
    public let id: String
    public let op: String
    public let path: String?
    public let lang: String?
}

public enum Problem: String, Error {
    case badRequest = "bad_request"
    case unknownOp = "unknown_op"
    case badAudio = "bad_audio"
    case tooLong = "too_long"
    case noSpeech = "no_speech"
    case tokenLimit = "token_limit"
    case inventedText = "invented_text"
    case modelFailed = "model_failed"
}

public struct Segment: Encodable, Equatable {
    public let start_ms: Int
    public let end_ms: Int
    public let text: String
    /// How sure the model was of each word of `text`, from 0 to 1. Empty if it didn't say.
    public let sure: [Float]
}

struct Reply: Encodable {
    let id: String?
    let ok: Bool
    var segments: [Segment]?
    var error: String?
}

/// Answers one line. `transcribe` is passed in, so this can be tested without a model.
public func answer(line: Data, transcribe: ([Float]) throws -> (text: String, sure: [Float])) -> Data {
    var id: String?
    let reply: Reply
    do {
        guard let request = try? JSONDecoder().decode(Request.self, from: line) else { throw Problem.badRequest }
        id = request.id
        guard request.op == "transcribe" else { throw Problem.unknownOp }
        guard let path = request.path, request.lang == nil || ["ta", "ta-en"].contains(request.lang) else { throw Problem.badRequest }
        let samples = try readWav(URL(fileURLWithPath: path))
        guard samples.count <= 30 * sampleRate else { throw Problem.tooLong }
        guard hasSound(samples) else { throw Problem.noSpeech }
        let heard = try transcribe(samples)
        let text = heard.text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else { throw Problem.noSpeech }
        let seconds = Double(samples.count) / Double(sampleRate)
        guard !looksInvented(text, seconds: seconds) else { throw Problem.inventedText }
        let safeSure = heard.sure.map { $0.isFinite ? min(1, max(0, $0)) : 0 }
        reply = Reply(id: id, ok: true, segments: [Segment(start_ms: 0, end_ms: Int(seconds * 1000), text: text, sure: safeSure)])
    } catch {
        reply = Reply(id: id, ok: false, error: (error as? Problem ?? .modelFailed).rawValue)
    }
    let encoder = JSONEncoder()
    encoder.outputFormatting = .withoutEscapingSlashes
    if let data = try? encoder.encode(reply) {
        return data + Data([10])
    }
    let fallback = Reply(id: id, ok: false, error: Problem.modelFailed.rawValue)
    return ((try? encoder.encode(fallback)) ?? Data(#"{"ok":false,"error":"model_failed"}"#.utf8)) + Data([10])
}
