// swift-tools-version:5.9
import PackageDescription

// Build with app/build.sh, which makes the Rust engine first.
let package = Package(
    name: "LightBeamStudio",
    platforms: [.macOS("15.0")],
    targets: [
        .target(name: "CLightBeam"),
        .executableTarget(
            name: "LightBeamStudio",
            dependencies: ["CLightBeam"],
            linkerSettings: [
                .unsafeFlags(["-L../target/release"]),
                .linkedLibrary("lightbeam_engine"),
                .linkedFramework("IOKit"),
                .linkedFramework("CoreFoundation"),
            ]
        ),
    ]
)
