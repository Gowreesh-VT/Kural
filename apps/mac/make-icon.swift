// Draws the app icon. In apps/mac:
// swiftc -parse-as-library App/Logo.swift make-icon.swift -o .build/make-icon && .build/make-icon .
import AppKit

@main
enum MakeIcon {
    static func main() throws {
        let mac = URL(filePath: CommandLine.arguments[1])
        CTFontManagerRegisterFontsForURL(mac.appending(path: "Fonts/NotoSansTamil.ttf") as CFURL, .process, nil)
        let folder = mac.appending(path: "Assets.xcassets/AppIcon.appiconset")
        var images: [[String: String]] = []
        for size in [16, 32, 128, 256, 512] {
            for scale in [1, 2] {
                let name = "icon-\(size)@\(scale)x.png"
                try draw(size * scale).write(to: folder.appending(path: name))
                images.append(["idiom": "mac", "size": "\(size)x\(size)", "scale": "\(scale)x", "filename": name])
            }
        }
        let facts: [String: Any] = ["images": images, "info": ["author": "xcode", "version": 1]]
        try JSONSerialization.data(withJSONObject: facts, options: [.prettyPrinted, .sortedKeys])
            .write(to: folder.appending(path: "Contents.json"))
    }

    static func draw(_ side: Int) -> Data {
        let image = NSBitmapImageRep(
            bitmapDataPlanes: nil, pixelsWide: side, pixelsHigh: side, bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true,
            isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
        let context = NSGraphicsContext(bitmapImageRep: image)!
        NSGraphicsContext.current = context
        let k = CGFloat(side) / 1024
        let tile = NSBezierPath(
            roundedRect: NSRect(x: 100 * k, y: 100 * k, width: 824 * k, height: 824 * k), xRadius: 185 * k, yRadius: 185 * k)
        // One colour, a little lighter at the top.
        NSGradient(
            starting: NSColor(srgbRed: 0.075, green: 0.475, blue: 0.451, alpha: 1),
            ending: NSColor(srgbRed: 0.035, green: 0.341, blue: 0.325, alpha: 1))!.draw(in: tile, angle: -90)
        context.cgContext.translateBy(x: 0, y: CGFloat(side))
        context.cgContext.scaleBy(x: 1, y: -1)
        context.cgContext.addPath(Logo.fitted(in: CGRect(x: 262 * k, y: 262 * k, width: 500 * k, height: 500 * k)))
        context.cgContext.setFillColor(CGColor(srgbRed: 0.973, green: 0.984, blue: 0.980, alpha: 1))
        context.cgContext.fillPath()
        return image.representation(using: .png, properties: [:])!
    }
}
