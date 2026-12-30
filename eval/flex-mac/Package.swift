// swift-tools-version: 6.0
import PackageDescription

// The model code is in the Mac app's worker, so both run the same thing.
let package = Package(
    name: "flex-runner",
    platforms: [.macOS(.v15)],
    dependencies: [.package(path: "../../apps/mac/Worker")],
    targets: [.executableTarget(name: "flex-runner", dependencies: [.product(name: "Bodhan", package: "Worker")])],
    swiftLanguageModes: [.v5]
)
