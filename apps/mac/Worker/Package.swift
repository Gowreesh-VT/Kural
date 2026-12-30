// swift-tools-version: 6.0
import PackageDescription

// Bodhan and BodhanMetal come from Muesli 0.8.8 (MIT, see LICENSE-Muesli), except Flex.swift.
let package = Package(
    name: "Worker",
    platforms: [.macOS(.v15)],
    products: [.library(name: "Bodhan", targets: ["Bodhan"]), .executable(name: "kural-worker", targets: ["kural-worker"])],
    targets: [
        .target(name: "BodhanMetal", resources: [.copy("Kernels.metal")]),
        .target(name: "Bodhan", dependencies: ["BodhanMetal"]),
        .target(name: "WorkerCore"),
        .executableTarget(name: "kural-worker", dependencies: ["Bodhan", "WorkerCore"]),
        .testTarget(name: "WorkerCoreTests", dependencies: ["WorkerCore", "Bodhan"]),
    ],
    swiftLanguageModes: [.v5]
)
