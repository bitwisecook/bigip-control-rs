// swift-tools-version: 6.0
// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import PackageDescription

// The static library of the C ABI: `cargo build -p bigip-control-c` puts it in
// `target/debug`. BIGIP_CONTROL_LIB_DIR gives another directory, and CARGO_TARGET_DIR
// another target directory.
let root = Context.packageDirectory + "/../.."
let library: String = {
    if let directory = Context.environment["BIGIP_CONTROL_LIB_DIR"], !directory.isEmpty {
        return directory
    }
    if let target = Context.environment["CARGO_TARGET_DIR"], !target.isEmpty {
        return target + "/debug"
    }
    return root + "/target/debug"
}()

let package = Package(
    name: "BigipControl",
    platforms: [.macOS(.v15)],
    products: [
        .library(name: "BigipControl", targets: ["BigipControl"]),
        // The generated structs of each kind of the catalogue, by module.
        .library(name: "BigipModel", targets: ["BigipModel"]),
    ],
    targets: [
        .systemLibrary(name: "CBigip"),
        .target(
            name: "BigipControl",
            dependencies: ["CBigip"],
            linkerSettings: [
                .unsafeFlags(["-L", library]),
                .linkedLibrary("bigip_control_c"),
                .linkedLibrary("m"),
            ]
        ),
        .target(name: "BigipModel", dependencies: ["BigipControl"]),
        .testTarget(name: "BigipControlTests", dependencies: ["BigipControl"]),
        .testTarget(name: "BigipModelTests", dependencies: ["BigipControl", "BigipModel"]),
    ],
    swiftLanguageModes: [.v6]
)
