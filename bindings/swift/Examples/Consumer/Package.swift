// swift-tools-version: 6.0
// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// An installed consumer: a separate package that depends on the binding by path.

import PackageDescription

let package = Package(
    name: "Consumer",
    platforms: [.macOS(.v15)],
    dependencies: [
        .package(name: "BigipControl", path: "../.."),
    ],
    targets: [
        .executableTarget(
            name: "Consumer",
            dependencies: [
                .product(name: "BigipAdaptor", package: "BigipControl"),
                .product(name: "BigipDriver", package: "BigipControl"),
                .product(name: "BigipErrors", package: "BigipControl"),
                .product(name: "BigipTransport", package: "BigipControl"),
            ]
        ),
    ],
    swiftLanguageModes: [.v6]
)
