// swift-tools-version: 6.0
// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// An installed consumer: a separate package that depends on the binding by path.

import PackageDescription

// The libraries of the binding that the programs import.
let layers: [Target.Dependency] = [
    .product(name: "BigipAdaptor", package: "BigipControl"),
    .product(name: "BigipDriver", package: "BigipControl"),
    .product(name: "BigipErrors", package: "BigipControl"),
    .product(name: "BigipModel", package: "BigipControl"),
    .product(name: "BigipTransport", package: "BigipControl"),
]

let package = Package(
    name: "Consumer",
    platforms: [.macOS(.v15)],
    dependencies: [
        .package(name: "BigipControl", path: "../.."),
    ],
    targets: [
        // Sets the ratio of a pool member on a device in memory.
        .executableTarget(name: "Consumer", dependencies: layers),
        // Creates, changes and removes an HTTPS virtual server on a device in memory.
        .executableTarget(name: "HTTPSListener", dependencies: layers),
        // Goes from a virtual server in an archive to its certificate and key.
        .executableTarget(name: "CertificatePath", dependencies: layers),
        // Shows the pool and the certificates of each HTTPS service in an AS3 declaration.
        .executableTarget(name: "As3Service", dependencies: [
            .product(name: "BigipDocument", package: "BigipControl"),
        ]),
        // Shows what AS3 changes for one tenant, and deploys the tenant.
        .executableTarget(name: "As3Tenant", dependencies: layers),
        .executableTarget(name: "RESTCatalogueFixture", dependencies: layers),
        .executableTarget(name: "TLSProbe", dependencies: [
            .product(name: "BigipErrors", package: "BigipControl"),
            .product(name: "BigipTransport", package: "BigipControl"),
        ]),
        .executableTarget(name: "HTTPProbeFixture", dependencies: [
            .product(name: "BigipErrors", package: "BigipControl"),
            .product(name: "BigipTransport", package: "BigipControl"),
        ]),
        .executableTarget(name: "TLSInspectionProbe", dependencies: layers),
        .executableTarget(name: "TLSServingProbe", dependencies: layers),
        .executableTarget(name: "TLSListenerProbe", dependencies: layers),
        .executableTarget(name: "TLSFindings", dependencies: layers),
        .executableTarget(name: "TCPEvidenceProbe", dependencies: [
            .product(name: "BigipAdaptor", package: "BigipControl"),
            .product(name: "BigipDriver", package: "BigipControl"),
            .product(name: "BigipErrors", package: "BigipControl"),
            .product(name: "BigipTransport", package: "BigipControl"),
        ]),
        .executableTarget(name: "WorkloadLookup", dependencies: [
            .product(name: "BigipAdaptor", package: "BigipControl"),
            .product(name: "BigipDriver", package: "BigipControl"),
            .product(name: "BigipEstate", package: "BigipControl"),
            .product(name: "BigipTransport", package: "BigipControl"),
        ]),
        .executableTarget(name: "EstatePlanning", dependencies: [
            .product(name: "BigipApplication", package: "BigipControl"),
            .product(name: "BigipDriver", package: "BigipControl"),
            .product(name: "BigipErrors", package: "BigipControl"),
            .product(name: "BigipEstate", package: "BigipControl"),
            .product(name: "BigipTransport", package: "BigipControl"),
        ]),
    ],
    swiftLanguageModes: [.v6]
)
