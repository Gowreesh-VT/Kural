import Foundation
import CoreML
enum BodhanDecodingPolicy {
    case batch, preview

    func tokenLimit(outputMode: BodhanOutputMode) -> Int {
        self == .preview ? min(64, outputMode.maximumGeneratedTokens) : outputMode.maximumGeneratedTokens
    }

    func validateCompletion(endedWithEOS: Bool) throws {
        if self == .batch && !endedWithEOS {
            throw NSError(domain: "BodhanASR", code: 6,
                          userInfo: [NSLocalizedDescriptionKey: "Bodhan reached its token limit. Try a shorter recording."])
        }
    }
}

enum BodhanOutputMode: String, CaseIterable, Codable, Sendable {
    case native, mixed, romanized
    var label: String { rawValue.capitalized }
    static func resolved(_ raw: String?) -> Self { raw.flatMap(Self.init(rawValue:)) ?? .mixed }
    func supported(for model: String) -> Self { BodhanModel(rawValue: model)?.isCore == false ? self : .native }
    func supportsWordsBeforeCodeSwitch(modelID: String) -> Bool {
        BodhanModel(rawValue: modelID)?.isCore == false && self == .mixed
    }
    // Romanized Indic text takes more subword tokens; retain the existing budget for other modes.
    var maximumGeneratedTokens: Int { self == .romanized ? 512 : 256 }
}

enum BodhanLanguage: String, CaseIterable, Codable, Sendable {
    case automatic = "auto"
    case english = "en"
    case hindi = "hi"
    case tamil = "ta"
    case telugu = "te"
    case bengali = "bn"
    case marathi = "mr"
    case malayalam = "ml"
    case kannada = "kn"
    case assamese = "as"
    case bodo = "brx"
    case dogri = "doi"
    case gujarati = "gu"
    case kashmiri = "ks"
    case konkani = "kok"
    case maithili = "mai"
    case manipuri = "mni"
    case nepali = "ne"
    case odia = "or"
    case punjabi = "pa"
    case sanskrit = "sa"
    case santali = "sat"
    case sindhi = "sd"
    case urdu = "ur"
    case bhojpuri = "bho"
    case bhili = "bhb"
    case chhattisgarhi = "hne"
    case haryanvi = "bgc"
    static let defaultLanguage: Self = .hindi
    static func choices(for model: String) -> [Self] {
        switch BodhanModel(rawValue: model) {
        case .core, .coreInt8: return allCases.filter { $0 != .chhattisgarhi && $0 != .haryanvi }
        case .flex, .flexInt8: return allCases
        case nil: return []
        }
    }
    var label: String {
        switch self {
        case .automatic: return "Auto-detect"
        case .english: return "English"
        case .hindi: return "Hindi"
        case .tamil: return "Tamil"
        case .telugu: return "Telugu"
        case .bengali: return "Bengali"
        case .marathi: return "Marathi"
        case .malayalam: return "Malayalam"
        case .kannada: return "Kannada"
        case .assamese: return "Assamese"
        case .bodo: return "Bodo"
        case .dogri: return "Dogri"
        case .gujarati: return "Gujarati"
        case .kashmiri: return "Kashmiri"
        case .konkani: return "Konkani"
        case .maithili: return "Maithili"
        case .manipuri: return "Manipuri"
        case .nepali: return "Nepali"
        case .odia: return "Odia"
        case .punjabi: return "Punjabi"
        case .sanskrit: return "Sanskrit"
        case .santali: return "Santali"
        case .sindhi: return "Sindhi"
        case .urdu: return "Urdu"
        case .bhojpuri: return "Bhojpuri"
        case .bhili: return "Bhili"
        case .chhattisgarhi: return "Chhattisgarhi"
        case .haryanvi: return "Haryanvi"
        }
    }

    static func resolved(_ rawValue: String?) -> Self {
        let normalized = rawValue?
            .trimmingCharacters(in: .whitespacesAndNewlines)
            .lowercased()
        guard let normalized, let language = Self(rawValue: normalized) else {
            return defaultLanguage
        }
        return language
    }

    /// Preserve the shared preference while resolving it for each model independently.
    func supported(for model: String) -> Self {
        Self.choices(for: model).contains(self) ? self : .automatic
    }

    static func resolvedCode(_ rawValue: String?) -> String {
        resolved(rawValue).rawValue
    }
}

enum BodhanModel: String { case core, flex, coreInt8, flexInt8
  var isInt8: Bool { self == .coreInt8 || self == .flexInt8 }
  var isCore: Bool { self == .core || self == .coreInt8 } }
// Stub: MLX is only Muesli's fallback decoder.
@available(macOS 15, *)
final class BodhanMLXDecoder {
  init(root: URL, weightPrecision: String) throws { throw NSError(domain: "stub", code: 1) }
  func generate(acoustic: MLMultiArray, length: Int, tokenizer: BodhanCoreML.Tokenizer, language: String?, outputMode: BodhanOutputMode, policy: BodhanDecodingPolicy, frontendSeconds: Double, encoderSeconds: Double, encoderPolicy: String) throws -> BodhanCoreML.Result { throw NSError(domain: "stub", code: 1) }
}
