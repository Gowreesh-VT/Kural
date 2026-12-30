import AppKit
import SwiftUI

/// Kural's logo: கு, the first letters of குரல், "voice". `make-icon.swift` draws the app icon from it too.
struct Logo: Shape {
    func path(in box: CGRect) -> Path { Path(Self.fitted(in: box)) }

    /// The letters as large as fit in the middle of a box whose y axis points down.
    static func fitted(in box: CGRect) -> CGPath {
        let bounds = letters.boundingBoxOfPath
        guard bounds.width > 0, bounds.height > 0 else { return letters }
        let scale = min(box.width / bounds.width, box.height / bounds.height)
        var place = CGAffineTransform(translationX: box.midX, y: box.midY).scaledBy(x: scale, y: -scale)
            .translatedBy(x: -bounds.midX, y: -bounds.midY)
        return letters.copy(using: &place) ?? letters
    }

    /// The outline in the bundled Tamil font, so the fonts must be loaded first.
    private static let letters: CGPath = {
        let bold = [NSFontDescriptor.TraitKey.weight: NSFont.Weight.bold.rawValue]
        let look = NSFontDescriptor(fontAttributes: [.family: "Noto Sans Tamil", .traits: bold])
        let font = NSFont(descriptor: look, size: 100) ?? .boldSystemFont(ofSize: 100)
        let line = CTLineCreateWithAttributedString(NSAttributedString(string: "கு", attributes: [.font: font]))
        let path = CGMutablePath()
        for run in CTLineGetGlyphRuns(line) as? [CTRun] ?? [] {
            let count = CTRunGetGlyphCount(run)
            var glyphs = [CGGlyph](repeating: 0, count: count)
            var places = [CGPoint](repeating: .zero, count: count)
            CTRunGetGlyphs(run, CFRange(), &glyphs)
            CTRunGetPositions(run, CFRange(), &places)
            // The run's own font, which is another one if the bundled font is missing.
            let used = (CTRunGetAttributes(run) as NSDictionary)[kCTFontAttributeName] as? NSFont ?? font
            for (glyph, at) in zip(glyphs, places) {
                guard let outline = CTFontCreatePathForGlyph(used, glyph, nil) else { continue }
                path.addPath(outline, transform: CGAffineTransform(translationX: at.x, y: at.y))
            }
        }
        return path
    }()
}
