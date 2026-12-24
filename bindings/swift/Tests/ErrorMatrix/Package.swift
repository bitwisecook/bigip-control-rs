// swift-tools-version: 6.0
// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The client of bindings/tests/test_error_matrix.py, as a separate package.

import PackageDescription

let package = Package(
    name: "ErrorMatrix",
    platforms: [.macOS(.v15)],
    dependencies: [
        .package(name: "BigipControl", path: "../.."),
    ],
    targets: [
        .executableTarget(
            name: "ErrorMatrix",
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
