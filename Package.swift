// swift-tools-version: 5.9
import PackageDescription

let package = Package(
    name: "Helio",
    platforms: [.macOS(.v14)],
    targets: [
        .executableTarget(
            name: "Helio",
            path: "Sources/Helio"
        )
    ]
)
