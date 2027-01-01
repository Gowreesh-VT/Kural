// swift-tools-version: 6.0
import PackageDescription

// Run ./build.sh first: it builds the engine and writes Generated/. macOS 15 is the oldest
// version the speech model's Core ML code supports.
let package = Package(
    name: "Kural",
    platforms: [.macOS(.v15)],
    targets: [
        .systemLibrary(name: "kural_engineFFI", path: "Generated/ffi"),
        .target(
            name: "KuralEngine", dependencies: ["kural_engineFFI"], path: "Generated/swift",
            linkerSettings: [.unsafeFlags(["-L", "\(Context.packageDirectory)/Generated"]), .linkedLibrary("kural_swift")]),
        .target(name: "Realtime", path: "Capture/Realtime"),
        .target(name: "Capture", dependencies: ["KuralEngine", "Realtime"], path: "Capture", exclude: ["Realtime"]),
        .executableTarget(name: "Kural", dependencies: ["KuralEngine", "Capture"], path: "App",
            exclude: ["Info.plist", "Kural.entitlements"]),
        .executableTarget(name: "kural-tidy", path: "Tidy"),
        .testTarget(name: "KuralTests", dependencies: ["Capture", "KuralEngine", "Kural"], path: "Tests"),
    ],
    swiftLanguageModes: [.v5]
)
