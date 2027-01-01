import Foundation
import KuralEngine

/// The model files and the helper programs that run them.
enum Models {
    static let speech = "tinyasr/1"
    private static let speechFiles = ["ta-te-kn-ml.tzf", "en-ru-uk.tzf", "silero_vad.onnx"]
    static let segmentation = "pyannote-segmentation/3.0/model.onnx"
    static let voice = "wespeaker-resnet34-lm/1/model.onnx"

    /// Nil if anything is missing. Kural then records, and transcribes later.
    static func helpers(in folder: URL) -> Helpers? {
        let models = folder.appending(path: "models")
        let (parts, voice) = (models.appending(path: segmentation), models.appending(path: voice))
        guard let worker, let speech = speechFolder(in: folder), exist([parts, voice]) else { return nil }
        // How finely to split voices, and how far to move each step. See docs/decisions/0003.
        return Helpers(speech: [worker, "light", speech], voices: [worker, parts.path, voice.path, "0.5", "0.25"])
    }

    /// The command that writes while someone speaks.
    static func dictation(in folder: URL) -> [String]? {
        guard let worker, let speech = speechFolder(in: folder) else { return nil }
        return [worker, "dictate", speech]
    }

    /// The program that tidies dictated text with the model that is part of macOS.
    static var tidy: String? {
        #if DEBUG
            if let test = ProcessInfo.processInfo.environment["KURAL_TIDY"] { return test }
        #endif
        guard let file = Bundle.main.resourceURL?.appending(path: "helpers/kural-tidy"), exist([file]) else { return nil }
        return file.path
    }

    private static var worker: String? {
        #if DEBUG
            if let test = ProcessInfo.processInfo.environment["KURAL_WORKER"] { return test }
        #endif
        guard let file = Bundle.main.resourceURL?.appending(path: "helpers/kural-worker"), exist([file]) else { return nil }
        return file.path
    }

    private static func speechFolder(in folder: URL) -> String? {
        let found = folder.appending(path: "models").appending(path: speech)
        return exist(speechFiles.map { found.appending(path: $0) }) ? found.path : nil
    }

    private static func exist(_ files: [URL]) -> Bool { files.allSatisfy { FileManager.default.fileExists(atPath: $0.path) } }
}
