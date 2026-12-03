// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "XCastMobile",
    platforms: [
        .iOS(.v18),
        .macOS(.v14),
    ],
    products: [
        .library(name: "XCastMobileCore", targets: ["XCastMobileCore"]),
        .library(name: "XCastMobileUI", targets: ["XCastMobileUI"]),
    ],
    targets: [
        .target(
            name: "XCastMobileCore"
        ),
        .target(
            name: "XCastMobileUI",
            dependencies: ["XCastMobileCore"]
        ),
        .testTarget(
            name: "XCastMobileCoreTests",
            dependencies: ["XCastMobileCore"]
        ),
    ]
)
