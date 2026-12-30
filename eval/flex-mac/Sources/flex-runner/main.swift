// Runs Indic-Transcribe (Flex or Core, INT8) on given pieces of a 16 kHz mono WAV.
// usage: flex-runner <flex|core> <model folder> <mixed|native|romanized> <jobs.json>
// jobs.json: [{"wav": path, "start": seconds, "end": seconds}]. Prints one JSON line per job.
import AVFoundation
import Bodhan
import Foundation

struct Job: Decodable {
    let wav: String
    let start: Double
    let end: Double
}

func load(_ path: String) throws -> [Float] {
    let file = try AVAudioFile(forReading: URL(fileURLWithPath: path))
    guard file.processingFormat.sampleRate == 16000, file.processingFormat.channelCount == 1,
        let buffer = AVAudioPCMBuffer(pcmFormat: file.processingFormat, frameCapacity: AVAudioFrameCount(file.length))
    else { throw NSError(domain: "flex-runner", code: 1, userInfo: [NSLocalizedDescriptionKey: "Need 16 kHz mono WAV"]) }
    try file.read(into: buffer)
    return Array(UnsafeBufferPointer(start: buffer.floatChannelData![0], count: Int(buffer.frameLength)))
}

func emit(_ object: [String: Any]) throws {
    FileHandle.standardOutput.write(try JSONSerialization.data(withJSONObject: object) + Data([10]))
}

let args = CommandLine.arguments
guard args.count == 5, let model = Flex.Model(rawValue: args[1]), let letters = Flex.Letters(rawValue: args[3]) else {
    FileHandle.standardError.write(Data("usage: flex-runner <flex|core> <model folder> <mixed|native|romanized> <jobs.json>\n".utf8))
    exit(2)
}
let jobs = try JSONDecoder().decode([Job].self, from: Data(contentsOf: URL(fileURLWithPath: args[4])))
let loadStart = Date()
let flex = try Flex(folder: URL(fileURLWithPath: args[2]), model: model)
try emit(["load_seconds": Date().timeIntervalSince(loadStart)])

var audio: [String: [Float]] = [:]
for job in jobs {
    if audio[job.wav] == nil { audio[job.wav] = try load(job.wav) }
    let samples = audio[job.wav]!
    let from = max(0, Int(job.start * 16000))
    let to = min(samples.count, Int(job.end * 16000))
    let start = Date()
    var row: [String: Any] = ["text": ""]
    do {
        guard to > from else {
            throw NSError(domain: "flex-runner", code: 2, userInfo: [NSLocalizedDescriptionKey: "Empty piece"])
        }
        row["text"] = try flex.transcribe(Array(samples[from..<to]), letters: letters)
    } catch { row["error"] = error.localizedDescription }
    row["seconds"] = Date().timeIntervalSince(start)
    try emit(row)
}
