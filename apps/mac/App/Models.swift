import Foundation
import KuralEngine

/// The model files and the helper programs that run them.
enum Models {
    static let speech = "indic-transcribe-flex-int8/1"
    static let segmentation = "pyannote-segmentation/3.0/model.onnx"
    static let voice = "wespeaker-resnet34-lm/1/model.onnx"

    /// Nil if anything is missing. Kural then records, and transcribes later.
    static func helpers(in folder: URL) -> Helpers? {
        let models = folder.appending(path: "models")
        let programs = Bundle.main.resourceURL?.appending(path: "helpers")
        guard let speaker = programs?.appending(path: "kural-speech"), let voices = programs?.appending(path: "kural-voices") else {
            return nil
        }
        let needed = [speaker, voices] + [speech, segmentation, voice].map { models.appending(path: $0) }
        guard needed.allSatisfy({ FileManager.default.fileExists(atPath: $0.path) }) else { return nil }
        // How finely to split voices, and how far to move each step. See docs/decisions/0003.
        return Helpers(speech: [speaker.path, needed[2].path], voices: [voices.path, needed[3].path, needed[4].path, "0.5", "0.25"])
    }
}
