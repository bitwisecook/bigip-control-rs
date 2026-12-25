// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipErrors
import BigipTransport
import CBigip

// Deployment of AS3 tenants, and of applications that FAST renders.

/// One object that a request to AS3 makes, changes or deletes. It has no value.
public struct TenantChange: Sendable, Hashable {
    /// What the request does with the object.
    public let effect: Effect
    /// The object.
    public let key: Key
    /// The properties that change, with their names in tmsh.
    public let properties: [String]
    /// Only secrets differ. AS3 encrypts a secret again for each request, so the secret can be the same one.
    public let onlySecrets: Bool

    init(borrowing change: bigip_tenant_change) {
        effect = Effect(text(change.effect) ?? "")
        key = Key(kind: text(change.kind) ?? "", name: text(change.path) ?? "")
        properties = (0..<change.property_count).compactMap { text(change.properties[$0]) }
        onlySecrets = change.only_secrets
    }

    /// What a request does with an object.
    public enum Effect: Sendable, Hashable {
        /// The request makes the object.
        case create
        /// The request changes the object.
        case change
        /// The request deletes the object.
        case delete
        /// A word that this version does not know.
        case unrecognised(String)

        public init(_ text: String) {
            switch text {
            case "create": self = .create
            case "change": self = .change
            case "delete": self = .delete
            default: self = .unrecognised(text)
            }
        }

        /// The word of the library.
        public var text: String {
            switch self {
            case .create: "create"
            case .change: "change"
            case .delete: "delete"
            case .unrecognised(let text): text
            }
        }

        /// False for a word that this version does not know.
        public var isKnown: Bool {
            if case .unrecognised = self { false } else { true }
        }
    }
}

/// What a comparison found for one AS3 tenant.
public struct TenantReview: Sendable, Hashable {
    /// The tenant, which is also the partition.
    public let tenant: String
    /// The version of AS3, such as `3.56.0-10`.
    public let version: String
    /// The key of the stored declaration, or nil if AS3 has none.
    public let lockKey: String?
    /// What the request does.
    public let changes: [TenantChange]
    /// How the device differs from the last declaration before the request.
    public let drift: [TenantChange]

    init(borrowing review: bigip_tenant_review) {
        tenant = text(review.tenant) ?? ""
        version = text(review.version) ?? ""
        lockKey = text(review.lock_key)
        changes = (0..<review.change_count).map { TenantChange(borrowing: review.changes[$0]) }
        drift = (0..<review.drift_count).map { TenantChange(borrowing: review.drift[$0]) }
    }
}

/// A temporary file that an AS3 deployment made.
public struct TemporaryFile: Sendable, Hashable {
    /// The full path on the device.
    public let path: String
    /// What happened to the file.
    public let state: State
    /// Why the file stays, or nil for a file that was removed.
    public let reason: Reason?

    init(borrowing file: bigip_temporary_file) {
        path = text(file.path) ?? ""
        state = State(text(file.state) ?? "")
        reason = text(file.reason).map(Reason.init)
    }

    /// What happened to a temporary file.
    public enum State: Sendable, Hashable {
        /// The library removed the file.
        case removed
        /// The file is on the device.
        case left
        /// A word that this version does not know.
        case unrecognised(String)

        public init(_ text: String) {
            switch text {
            case "removed": self = .removed
            case "left": self = .left
            default: self = .unrecognised(text)
            }
        }

        /// The word of the library.
        public var text: String {
            switch self {
            case .removed: "removed"
            case .left: "left"
            case .unrecognised(let text): text
            }
        }

        /// False for a word that this version does not know.
        public var isKnown: Bool {
            if case .unrecognised = self { false } else { true }
        }
    }

    /// Why a temporary file stays on the device.
    public enum Reason: Sendable, Hashable {
        /// The file was on the device before the deployment.
        case wasThereBefore
        /// Another request to AS3 ran at the same time.
        case otherRequest
        /// The name of the file does not have the tenant.
        case noTenantInName
        /// The result of the deployment is not known.
        case inDoubt
        /// The account cannot remove files.
        case noAccess
        /// The removal failed.
        case failed
        /// A word that this version does not know.
        case unrecognised(String)

        public init(_ text: String) {
            switch text {
            case "was-there-before": self = .wasThereBefore
            case "other-request": self = .otherRequest
            case "no-tenant-in-name": self = .noTenantInName
            case "in-doubt": self = .inDoubt
            case "no-access": self = .noAccess
            case "failed": self = .failed
            default: self = .unrecognised(text)
            }
        }

        /// The word of the library.
        public var text: String {
            switch self {
            case .wasThereBefore: "was-there-before"
            case .otherRequest: "other-request"
            case .noTenantInName: "no-tenant-in-name"
            case .inDoubt: "in-doubt"
            case .noAccess: "no-access"
            case .failed: "failed"
            case .unrecognised(let text): text
            }
        }

        /// False for a word that this version does not know.
        public var isKnown: Bool {
            if case .unrecognised = self { false } else { true }
        }
    }
}

/// An application that FAST rendered. `Device.fastRender(_:)` gives it.
public final class FastApplication: Sendable {
    let handle: Handle

    init(taking application: OpaquePointer) {
        handle = Handle(application, free: bigip_fast_application_free)
    }

    /// The name of the template, such as `examples/simple_tcp`.
    public var template: String { text(bigip_fast_application_template(handle.pointer)) ?? "" }
    /// The tenant, which is also the partition.
    public var tenant: String { text(bigip_fast_application_tenant(handle.pointer)) ?? "" }
    /// The name of the application in the tenant.
    public var name: String { text(bigip_fast_application_name(handle.pointer)) ?? "" }
    /// The AS3 declaration with only this application, as JSON with a token for each secret.
    public var declaration: String { text(bigip_fast_application_declaration(handle.pointer)) ?? "" }
}

extension Device {
    /// Plans the deployment of one tenant of an AS3 declaration in JSON. AS3 owns the full partition of
    /// the tenant, and deletes each object that is there and not in the declaration. The declaration has
    /// a token in place of each secret, such as `{"secret": "probe", "version": "1"}`. Call
    /// `Transaction.compare()` before the preview or the commit. No I/O.
    public func as3Workload(
        _ declaration: String, tenant: String, owner: String, requestID: String? = nil
    ) throws(BigipError) -> Transaction {
        planned(try make { bigip_device_as3_workload(handle.pointer, declaration, tenant, owner, requestID, $0, $1) })
    }

    /// Plans the removal of an AS3 tenant with each object in its partition. No I/O.
    public func as3Retirement(
        _ tenant: String, owner: String, requestID: String? = nil
    ) throws(BigipError) -> Transaction {
        planned(try make { bigip_device_as3_retirement(handle.pointer, tenant, owner, requestID, $0, $1) })
    }

    /// Renders a template of FAST on the device. The request is JSON with `name` and `parameters`. FAST
    /// makes no application, and gets a marker in place of each secret.
    public func fastRender(_ request: String) async throws -> FastApplication {
        let device = handle
        return try await offThePool { call in
            FastApplication(taking: try make { bigip_device_fast_render(device.pointer, request, call, $0, $1) })
        }
    }

    /// Plans the deployment of an application that FAST rendered. AS3 deploys it with the other
    /// applications of the tenant, as the device has them. No I/O.
    public func fastWorkload(
        _ application: FastApplication, owner: String, requestID: String? = nil
    ) throws(BigipError) -> Transaction {
        planned(try make {
            bigip_device_fast_workload(handle.pointer, application.handle.pointer, owner, requestID, $0, $1)
        })
    }

    /// Plans the removal of one application of FAST. The others of the tenant stay. The last one goes
    /// with `as3Retirement(_:owner:requestID:)`. No I/O.
    public func fastRetirement(
        tenant: String, application: String, owner: String, requestID: String? = nil
    ) throws(BigipError) -> Transaction {
        planned(try make {
            bigip_device_fast_retirement(handle.pointer, tenant, application, owner, requestID, $0, $1)
        })
    }

    private func planned(_ transaction: OpaquePointer) -> Transaction {
        Transaction(handle: Handle(transaction, free: bigip_transaction_free), device: self)
    }
}

extension Transaction {
    /// Compares each AS3 tenant with the device, and reads the baselines as `load()` does. AS3 makes and
    /// removes objects of its own for a comparison, and a protected input goes to the device. So the
    /// account needs permission to change it.
    public func compare() async throws {
        let handle = self.handle
        try await offThePool { call in try attempt { bigip_transaction_compare(handle.pointer, call, $0) } }
    }

    /// What the last comparison found for each AS3 tenant. No I/O.
    public func tenantReviews() throws(BigipError) -> [TenantReview] {
        let reviews = try make { bigip_transaction_tenant_reviews(handle.pointer, $0, $1) }
        defer { bigip_tenant_reviews_free(reviews) }
        return (0..<bigip_tenant_reviews_count(reviews)).compactMap { index in
            bigip_tenant_reviews_at(reviews, index).map { TenantReview(borrowing: $0.pointee) }
        }
    }
}

extension Run {
    /// The temporary files that the AS3 deployment made. Empty while the run has no result. It reads only
    /// the journal.
    public func temporaryFiles() async throws -> [TemporaryFile] {
        let handle = self.handle
        return try await offThePool { call in
            let files = try make { bigip_run_temporary_files(handle.pointer, call, $0, $1) }
            defer { bigip_temporary_files_free(files) }
            return (0..<bigip_temporary_files_count(files)).compactMap { index in
                bigip_temporary_files_at(files, index).map { TemporaryFile(borrowing: $0.pointee) }
            }
        }
    }
}
