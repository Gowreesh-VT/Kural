// Draws the icons. In apps/windows:
// swiftc -parse-as-library ../mac/App/Logo.swift make-icons.swift -o node_modules/.make-icons
// node_modules/.make-icons ../mac/Fonts/NotoSansTamil.ttf src-tauri/icons
import AppKit

@main
enum MakeIcons {
    typealias Colour = (CGFloat, CGFloat, CGFloat)

    static func main() throws {
        CTFontManagerRegisterFontsForURL(URL(filePath: CommandLine.arguments[1]) as CFURL, .process, nil)
        let folder = URL(filePath: CommandLine.arguments[2])
        let (light, dark): (Colour, Colour) = ((0.075, 0.475, 0.451), (0.035, 0.341, 0.325))
        try draw(256, light, dark).write(to: folder.appending(path: "icon.png"))
        try draw(32, light, dark).write(to: folder.appending(path: "tray.png"))
        try draw(32, (0.88, 0.25, 0.21), (0.78, 0.16, 0.13)).write(to: folder.appending(path: "tray-recording.png"))
        // An .ico file is a list of PNG files, with a line about each at the top.
        let sizes = [16, 24, 32, 48, 64, 256]
        let images = sizes.map { draw($0, light, dark) }
        var (head, at) = (Data([0, 0, 1, 0, UInt8(sizes.count), 0]), 6 + 16 * sizes.count)
        for (size, image) in zip(sizes, images) {
            head += [UInt8(size % 256), UInt8(size % 256), 0, 0, 1, 0, 32, 0]
            for number in [image.count, at] { withUnsafeBytes(of: UInt32(number).littleEndian) { head += $0 } }
            at += image.count
        }
        try images.reduce(head, +).write(to: folder.appending(path: "icon.ico"))
    }

    /// Windows' icons fill their square, unlike the Mac's.
    static func draw(_ side: Int, _ light: Colour, _ dark: Colour) -> Data {
        let image = NSBitmapImageRep(
            bitmapDataPlanes: nil, pixelsWide: side, pixelsHigh: side, bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true,
            isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
        let context = NSGraphicsContext(bitmapImageRep: image)!
        NSGraphicsContext.current = context
        let all = CGFloat(side)
        let tile = NSBezierPath(roundedRect: NSRect(x: 0, y: 0, width: all, height: all), xRadius: all * 0.22, yRadius: all * 0.22)
        func colour(_ c: Colour) -> NSColor { NSColor(srgbRed: c.0, green: c.1, blue: c.2, alpha: 1) }
        NSGradient(starting: colour(light), ending: colour(dark))!.draw(in: tile, angle: -90)
        context.cgContext.translateBy(x: 0, y: all)
        context.cgContext.scaleBy(x: 1, y: -1)
        let inside = CGRect(x: 0, y: 0, width: all, height: all).insetBy(dx: all * 0.17, dy: all * 0.17)
        context.cgContext.addPath(Logo.fitted(in: inside))
        context.cgContext.setFillColor(CGColor(srgbRed: 0.973, green: 0.984, blue: 0.980, alpha: 1))
        context.cgContext.fillPath()
        return image.representation(using: .png, properties: [:])!
    }
}
