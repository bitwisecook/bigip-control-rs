// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipAdaptor
import BigipApplication
import BigipDriver
import BigipErrors
import BigipTransport
import CBigip

/// An estate manifest whose objects can be compared with driver readback.
///
/// Creating an estate copies its manifest bytes. Await
/// ``preview(drivers:providers:)`` to validate the manifest and read the
/// authorities through their configured connections.
///
/// [Define an estate](https://bitwisecook.github.io/bigip-control-rs/docs/guides/estate.html) ·
/// [See the placement and execution sequence](https://bitwisecook.github.io/bigip-control-rs/docs/guides/estate-deployment.html)
public struct Estate: Sendable {
    private let manifest: [UInt8]

    /// Keeps the estate manifest in JSON. Construction does no I/O.
    public init(manifest: [UInt8]) {
        self.manifest = manifest
    }

    /// Reads the estate through the supplied drivers. Give one driver per
    /// authority in the manifest, with credentials in the providers when needed.
    ///
    /// The preview does not apply changes or admit a run. A reader cannot
    /// prove ownership or absence on this path. An object that differs or
    /// has no confirmed match is blocked. Failed reads carry diagnostics.
    ///
    /// Validation and call failures produce the native `BigipError`.
    public func preview(
        drivers: [String: AdaptorDriver], providers: Providers = .inMemory
    ) async throws -> EstatePreview {
        try await offThePool { call in
            let driverHandle = try cDrivers(drivers)
            let providerHandle = try cProviders(providers)
            let arena = Arena()
            defer { withExtendedLifetime((driverHandle, providerHandle, arena)) {} }
            let document = arena.bytes(manifest)
            let native = try make {
                bigip_drivers_preview(driverHandle.pointer, providerHandle.pointer, document, call, $0, $1)
            }
            defer { bigip_fixture_preview_free(native) }
            return try EstatePreview(copying: native)
        }
    }
}

/// A copied estate preview. Use each step's reason and the diagnostic list
/// to decide what evidence to collect before any release operation.
public struct EstatePreview: Sendable, Equatable {
    /// Steps in dependency order.
    public let steps: [Step]
    /// Reads that failed and their native classification and delivery.
    public let diagnostics: [Diagnostic]

    /// The action the native preview reports for an object.
    public enum Action: Sendable, Equatable {
        /// Create the object where that is qualified.
        case create
        /// Update the object where that is qualified.
        case update
        /// The observed object already satisfies the requested state.
        case alreadySatisfied
        /// The preview cannot qualify the object.
        case blocked

        fileprivate init(_ value: UInt32) throws(BigipError) {
            switch value {
            case UInt32(BIGIP_PREVIEW_CREATE): self = .create
            case UInt32(BIGIP_PREVIEW_UPDATE): self = .update
            case UInt32(BIGIP_PREVIEW_ALREADY_SATISFIED): self = .alreadySatisfied
            case UInt32(BIGIP_PREVIEW_BLOCKED): self = .blocked
            default: throw missingPreviewValue()
            }
        }
    }

    /// An object, its action and the objects that must be ready first.
    public struct Step: Sendable, Equatable {
        /// The object under review.
        public let object: PlannedObject
        /// The action supported by the observed evidence.
        public let action: Action
        /// Whether the step would direct traffic to the object.
        public let activation: Bool
        /// Prerequisites for this step.
        public let requires: [PlannedObject]
        /// Why the step is blocked, when the native preview gives a reason.
        public let reason: String?
    }

    /// A failed read of an object during the preview.
    public struct Diagnostic: Sendable, Equatable {
        /// The object the driver could not read.
        public let object: PlannedObject
        /// The native message for the failed read.
        public let message: String
        /// The native error class, when present.
        public let classification: String?
        /// The native delivery status, when known.
        public let delivery: String?
    }

    fileprivate init(copying preview: OpaquePointer) throws(BigipError) {
        var count = 0
        guard bigip_fixture_preview_count(preview, &count) else { throw missingPreviewValue() }
        var steps: [Step] = []
        for index in 0..<count {
            var step = bigip_preview_step()
            guard bigip_fixture_preview_at(preview, index, &step) else { throw missingPreviewValue() }
            var requires: [PlannedObject] = []
            for dependency in 0..<step.requires_count {
                var object = bigip_plan_object()
                guard bigip_fixture_preview_dependency_at(preview, index, dependency, &object) else {
                    throw missingPreviewValue()
                }
                requires.append(PlannedObject(copying: object))
            }
            steps.append(Step(
                object: PlannedObject(copying: step.object),
                action: try Action(step.action), activation: step.activation,
                requires: requires, reason: previewText(step.reason)))
        }
        self.steps = steps

        guard bigip_estate_preview_diagnostic_count(preview, &count) else { throw missingPreviewValue() }
        var diagnostics: [Diagnostic] = []
        for index in 0..<count {
            var diagnostic = bigip_preview_diagnostic()
            guard bigip_estate_preview_diagnostic_at(preview, index, &diagnostic) else {
                throw missingPreviewValue()
            }
            diagnostics.append(Diagnostic(
                object: PlannedObject(copying: diagnostic.object), message: planText(diagnostic.message),
                classification: previewText(diagnostic.classification),
                delivery: previewText(diagnostic.delivery)))
        }
        self.diagnostics = diagnostics
    }
}

private func previewText(_ text: bigip_bytes) -> String? {
    text.length == 0 ? nil : planText(text)
}

private func missingPreviewValue() -> BigipError {
    .internal(ErrorDetail(
        code: "bigip.swift.estate-preview.result", errorClass: "internal",
        message: "the estate preview is incomplete"))
}
