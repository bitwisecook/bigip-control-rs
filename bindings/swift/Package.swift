// swift-tools-version: 6.0
// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import Foundation
import PackageDescription

// The static library of the C ABI. The installed package has it in `lib`. In the
// repository, `cargo build -p bigip-control-c` puts it in `target/debug`, and
// CARGO_TARGET_DIR gives another target directory. BIGIP_CONTROL_LIB_DIR gives another
// directory of the library.
let root = Context.packageDirectory + "/../.."
let library: String = {
    if let directory = Context.environment["BIGIP_CONTROL_LIB_DIR"], !directory.isEmpty {
        return directory
    }
    let installed = Context.packageDirectory + "/../lib"
    if FileManager.default.fileExists(atPath: installed + "/libbigip_control_c.a") {
        return installed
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
        // One library for each layer.
        .library(name: "BigipErrors", targets: ["BigipErrors"]),
        .library(name: "BigipTransport", targets: ["BigipTransport"]),
        .library(name: "BigipSecret", targets: ["BigipSecret"]),
        .library(name: "BigipDriver", targets: ["BigipDriver"]),
        .library(name: "BigipAdaptor", targets: ["BigipAdaptor"]),
        .library(name: "BigipApplication", targets: ["BigipApplication"]),
        .library(name: "BigipEstate", targets: ["BigipEstate"]),
        // The generated structs of each kind of the catalogue, by module.
        .library(name: "BigipModel", targets: ["BigipModel"]),
        // The generated classes of the documents of the engines: AS3, DO, FAST, iApps and others.
        .library(name: "BigipDocument", targets: ["BigipDocument"]),
    ],
    targets: [
        .systemLibrary(name: "CBigip"),
        // The error taxonomy. Each layer above uses it, so it links the library.
        .target(
            name: "BigipErrors",
            dependencies: ["CBigip"],
            linkerSettings: [
                .unsafeFlags(["-L", library]),
                .linkedLibrary("bigip_control_c"),
                .linkedLibrary("m"),
            ]
        ),
        // The connections, the exchange of the program, the fixture device, and the waits and
        // callbacks.
        .target(name: "BigipTransport", dependencies: ["CBigip", "BigipErrors"]),
        // The tokens, lookups and resolvers of secrets.
        .target(name: "BigipSecret", dependencies: ["CBigip", "BigipErrors", "BigipTransport"]),
        // The drivers over a connection.
        .target(name: "BigipDriver", dependencies: ["CBigip", "BigipErrors", "BigipTransport", "BigipSecret"]),
        // The adaptor, the device, the transaction, the run and the values.
        .target(
            name: "BigipAdaptor",
            dependencies: ["CBigip", "BigipErrors", "BigipTransport", "BigipSecret", "BigipDriver"]
        ),
        .target(name: "BigipApplication", dependencies: ["CBigip", "BigipErrors", "BigipTransport"]),
        .target(
            name: "BigipEstate",
            dependencies: [
                "CBigip", "BigipErrors", "BigipTransport", "BigipDriver", "BigipAdaptor", "BigipApplication",
            ]
        ),
        .testTarget(
            name: "BigipEstateTests",
            dependencies: [
                "BigipApplication", "BigipEstate", "BigipAdaptor", "BigipDriver", "BigipErrors", "BigipTransport",
                "CBigip",
            ]
        ),
        .target(name: "BigipModel", dependencies: ["CBigip", "BigipErrors", "BigipSecret", "BigipAdaptor", "BigipTransport"]),
        .target(
            name: "BigipDocument",
            dependencies: ["CBigip", "BigipErrors", "BigipTransport", "BigipAdaptor", "BigipModel"]
        ),
        .testTarget(
            name: "BigipDocumentTests",
            dependencies: ["BigipErrors", "BigipTransport", "BigipDriver", "BigipAdaptor", "BigipModel", "BigipDocument"]
        ),
        .testTarget(name: "BigipErrorsTests", dependencies: ["BigipErrors"]),
        .testTarget(
            name: "BigipAdaptorTests",
            dependencies: [
                "BigipErrors", "BigipTransport", "BigipSecret", "BigipDriver", "BigipAdaptor", "BigipEstate",
            ]
        ),
        .testTarget(
            name: "BigipModelTests",
            dependencies: ["BigipErrors", "BigipTransport", "BigipSecret", "BigipDriver", "BigipAdaptor", "BigipModel"]
        ),
    ],
    swiftLanguageModes: [.v6]
)
