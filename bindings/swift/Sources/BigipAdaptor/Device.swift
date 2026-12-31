// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipErrors
import BigipSecret
import BigipTransport
import CBigip
import Foundation

/// A handle for one authority configured on an ``Adaptor``.
///
/// Use `BigipAdaptor.Device` to read objects or draft a change for that
/// authority. ``Adaptor/device(_:)`` selects the authority synchronously.
/// It does not read the appliance or archive.
///
/// ## Read an observation
///
/// Await ``load(kinds:keys:follow:whole:partial:)`` to read through the
/// configured driver. The returned ``View`` holds evidence from that call.
/// Reading the view does not refresh the source. Call `load` again when
/// the next decision requires current evidence.
///
/// ```swift
/// import BigipAdaptor
///
/// let device: BigipAdaptor.Device = try adaptor.device("east-a")
/// let key = try device.key(kind: "ltm/pool", path: "/P/checkout")
/// let view = try await device.load(keys: [key])
/// ```
///
/// ## Draft a checked change
///
/// ``transaction(requestID:owner:)`` creates a local ``Transaction``.
/// Drafting does not change the device. Load and qualify the draft before
/// admission. If the wait ends after admission, retain the original
/// ``Run`` and inspect its outcome before starting another operation.
///
/// [Read and change a pool in the supplied Swift example](https://bitwisecook.github.io/bigip-control-rs/bindings/swift/docs/core-workflow.html).
/// [Follow the shared execution sequence](https://bitwisecook.github.io/bigip-control-rs/docs/design/execution-timelines.html#checked-execution-sequence).
public final class Device: Sendable {
    let handle: Handle

    init(handle: Handle) {
        self.handle = handle
    }

    /// The authority name that the caller supplied to the adaptor. Reading it does no I/O.
    public var authority: String { text(bigip_device_authority(handle.pointer)) ?? "" }

    /// The key of an object of a catalogue kind, such as `ltm/pool`. No I/O.
    public func key(kind: String, path: String) throws(BigipError) -> Key {
        let key = try make { bigip_device_key(handle.pointer, kind, path, $0, $1) }
        defer { bigip_key_free(key) }
        return Key(borrowing: key)
    }

    /// Calls a function with the C handle of a key. No I/O.
    func withKey<R>(_ key: Key, _ body: (OpaquePointer) throws(BigipError) -> R) throws(BigipError) -> R {
        let c = try key.make()
        defer { bigip_key_free(c) }
        return try body(c)
    }

    /// Loads fresh observations into a view: every object of some kinds, or the keys, or both, and each
    /// object that a link path reaches. `BigipModel` adds a load of its structs.
    /// - Parameter kinds: Catalogue kinds, such as `ltm/pool`.
    /// - Parameter keys: The keys of individual objects to read.
    /// - Parameter follow: Paths of links, such as `profiles.cert-key-chain.cert`.
    /// - Parameter whole: The account sees every partition, so a missing object is absent.
    /// - Parameter partial: A kind that the device refuses does not fail the load, and
    ///   `View.refused` has it.
    public func load(
        kinds: [String] = [], keys: [Key] = [], follow: [String] = [], whole: Bool = false, partial: Bool = false
    ) async throws -> View {
        try await load(kinds: kinds, keys: keys, follow: follow, whole: whole, partial: partial, maxAgeMilliseconds: nil)
    }

    /// Loads a view and permits recent observations if the driver has a cache.
    ///
    /// The observed state can be older than this call. Both the driver's limit
    /// and `maxAgeMilliseconds` must allow an answer. Use ``load(kinds:keys:follow:whole:partial:)``
    /// for fresh observations. Transaction baselines, readback and recovery use fresh evidence.
    ///
    /// Await this method as you await a fresh read. When the driver can use its
    /// cache, the view can contain an observation from before this call.
    /// Use zero milliseconds to require fresh evidence.
    ///
    /// ```swift
    /// let recent = try await device.loadKept(keys: [key], maxAgeMilliseconds: 1_000)
    /// let fresh = try await device.load(keys: [key])
    /// ```
    ///
    /// [Find the driver and cache in the stack](https://bitwisecook.github.io/bigip-control-rs/docs/design/api/adaptor.html#driver-composition-diagram).
    public func loadKept(
        kinds: [String] = [], keys: [Key] = [], follow: [String] = [], whole: Bool = false,
        partial: Bool = false, maxAgeMilliseconds: UInt64
    ) async throws -> View {
        try await load(
            kinds: kinds, keys: keys, follow: follow, whole: whole, partial: partial,
            maxAgeMilliseconds: maxAgeMilliseconds)
    }

    private func load(
        kinds: [String], keys: [Key], follow: [String], whole: Bool, partial: Bool, maxAgeMilliseconds: UInt64?
    ) async throws -> View {
        let handle = self.handle
        let keyHandles = try keyHandles(keys)
        return try await offThePool { call in
            let arena = Arena()
            defer { withExtendedLifetime(arena) {} }
            var options = bigip_load_options()
            options.kinds = arena.strings(kinds)
            options.kind_count = kinds.count
            options.keys = arena.buffer(keyHandles.map { Optional($0.pointer) })
            options.key_count = keyHandles.count
            options.follow = arena.strings(follow)
            options.follow_count = follow.count
            options.whole = whole
            options.partial = partial
            options.call = call
            let view = try withExtendedLifetime((arena, keyHandles)) { () throws(BigipError) in
                if let maxAgeMilliseconds {
                    return try make { bigip_device_load_kept(handle.pointer, &options, maxAgeMilliseconds, $0, $1) }
                }
                return try make { bigip_device_load(handle.pointer, &options, $0, $1) }
            }
            return View(taking: view)
        }
    }

    /// Reads the version and the build of the device. It is one small read, so it also shows if the
    /// device answers. An archive throws `BigipError.unsupported`.
    public func identity() async throws -> DeviceIdentity {
        let device = handle
        return try await offThePool { call in
            try document { bigip_device_identity(device.pointer, call, $0, $1) }
        }
    }

    /// Reads what the account of the first connection can see. Nil for a device without an
    /// account, such as an archive.
    public func access() async throws -> AccountAccess? {
        let device = handle
        return try await offThePool { call in
            try document { bigip_device_access(device.pointer, call, $0, $1) }
        }
    }

    /// Reads statistics for a catalogue kind against a view loaded from this device.
    public func statistics(_ view: View, kind: String) async throws -> Statistics {
        let device = handle
        let viewHandle = view.native.handle
        return try await offThePool { call in
            try withExtendedLifetime((device, viewHandle)) {
                try document {
                    bigip_device_statistics(device.pointer, viewHandle.pointer, kind, call, $0, $1)
                }
            }
        }
    }

    /// A transaction on the device. No I/O. With an owner, it changes objects for that owner,
    /// and a claim of another owner is a blocker. Without one, it changes only objects that have
    /// no claim.
    public func transaction(requestID: String? = nil, owner: String? = nil) throws(BigipError) -> Transaction {
        let tx = Handle(
            try make { bigip_device_transaction(handle.pointer, requestID, $0, $1) }, free: bigip_transaction_free)
        if let owner {
            try attempt { bigip_transaction_set_owner(tx.pointer, owner, $0) }
        }
        return Transaction(handle: tx, device: self)
    }

    /// Drafts a Declarative API workload from JSON. No I/O.
    public func declaredWorkload(
        _ document: String, owner: String, requestID: String? = nil
    ) throws(BigipError) -> Transaction {
        let tx = try make { bigip_device_declared_workload(handle.pointer, document, owner, requestID, $0, $1) }
        return Transaction(handle: Handle(tx, free: bigip_transaction_free), device: self)
    }

    /// A transaction from the stored form of a preview. Qualify reads again. No I/O.
    public func restore(_ stored: String) throws(BigipError) -> Transaction {
        let tx = try make { bigip_device_restore(handle.pointer, stored, $0, $1) }
        return Transaction(handle: Handle(tx, free: bigip_transaction_free), device: self)
    }

    /// Records an ownership claim of each object in the journal, with no change to its fields.
    /// With `expected`, each object must be as that view read it: otherwise `bigip.adopt.changed`.
    /// All claims are written, or none.
    /// - Parameters:
    ///   - keys: The objects to record in the journal.
    ///   - owner: The application or controller that will manage these objects.
    ///   - managed: The fields the owner can change. An empty list covers every field.
    ///   - actor: The identity that requests adoption.
    ///   - approval: The approval reference to retain in the journal.
    ///   - expected: The reviewed view, when the objects must still have those revisions.
    public func adopt(
        _ keys: [Key], owner: String, managed: [String] = [], actor: String, approval: String,
        expected: View? = nil
    ) async throws -> [Claim] {
        try await ownership(keys, owner: owner, managed: managed, actor: actor, approval: approval,
                            expected: expected) { device, keys, count, adoption, out, error in
            bigip_device_adopt(device, keys, count, adoption, out, error)
        }
    }

    /// The ownership claim of each key, or nil. It reads the journal only.
    public func claims(_ keys: [Key]) async throws -> [Claim?] {
        let handle = self.handle
        let keyHandles = try keyHandles(keys)
        return try await offThePool { _ in
            let arena = Arena()
            let claims = try withExtendedLifetime((arena, keyHandles)) { () throws(BigipError) in
                try make {
                    bigip_device_claims(
                        handle.pointer, arena.buffer(keyHandles.map { Optional($0.pointer) }), keyHandles.count, $0, $1)
                }
            }
            return Claim.taking(claims)
        }
    }

    /// Ends the claims of an owner, and leaves the objects in place. Gives the claims that
    /// ended. An object without a claim gives `bigip.ownership.none`.
    public func relinquish(_ keys: [Key], owner: String, actor: String, approval: String) async throws -> [Claim] {
        try await ownership(keys, owner: owner, managed: [], actor: actor, approval: approval,
                            expected: nil) { device, keys, count, adoption, out, error in
            bigip_device_relinquish(device, keys, count, adoption, out, error)
        }
    }

    private func keyHandles(_ keys: [Key]) throws(BigipError) -> [Handle] {
        return try keys.map { key throws(BigipError) in
            Handle(try key.make(), free: bigip_key_free)
        }
    }

    private func ownership(
        _ keys: [Key], owner: String, managed: [String], actor: String, approval: String, expected: View?,
        _ work: @escaping @Sendable (
            OpaquePointer, UnsafePointer<OpaquePointer?>?, Int, UnsafePointer<bigip_adoption>,
            UnsafeMutablePointer<OpaquePointer?>, UnsafeMutablePointer<OpaquePointer?>
        ) -> bigip_result
    ) async throws -> [Claim] {
        let handle = self.handle
        let keyHandles = try keyHandles(keys)
        let view = expected?.native.handle
        return try await offThePool { call in
            let arena = Arena()
            var adoption = bigip_adoption()
            adoption.owner = arena.cString(owner)
            adoption.managed = arena.strings(managed)
            adoption.managed_count = managed.count
            adoption.actor = arena.cString(actor)
            adoption.approval = arena.cString(approval)
            adoption.expected = view?.pointer
            adoption.call = call
            let keys = arena.buffer(keyHandles.map { Optional($0.pointer) })
            let claims = try withExtendedLifetime((arena, keyHandles, view)) { () throws(BigipError) in
                try make { work(handle.pointer, keys, keyHandles.count, &adoption, $0, $1) }
            }
            return Claim.taking(claims).compactMap { $0 }
        }
    }
}

/// The value of a JSON document that a call gives.
private func document<Value: Decodable>(
    _ body: (UnsafeMutablePointer<UnsafeMutablePointer<CChar>?>, UnsafeMutablePointer<OpaquePointer?>) -> bigip_result
) throws -> Value {
    var json: UnsafeMutablePointer<CChar>?
    defer { bigip_text_free(json) }
    try attempt { body(&json, $0) }
    guard let json else {
        throw BigipError.internal(ErrorDetail(
            code: "bigip.swift.no-document", errorClass: "internal",
            message: "the call succeeded and gave no document"))
    }
    return try JSONDecoder().decode(Value.self, from: Data(String(cString: json).utf8))
}

/// The software of a device.
public struct DeviceIdentity: Sendable, Hashable, Decodable {
    /// The version, such as `21.1.0`.
    public let version: String
    /// The build, such as `0.0.3`.
    public let build: String

    /// Identifies the expected software version and build of the device.
    public init(version: String, build: String) {
        self.version = version
        self.build = build
    }
}

/// What the account of a connection can see.
public struct AccountAccess: Sendable, Hashable, Decodable {
    /// The name of the account.
    public let account: String
    /// The shell of the account, such as `bash`, or empty text.
    public let shell: String
    /// The role in each partition. The partition `all-partitions` is every one.
    public let roles: [String: String]
    /// True if the account sees every partition.
    public let seesAllPartitions: Bool

    private enum CodingKeys: String, CodingKey {
        case account, shell, roles
        case seesAllPartitions = "sees_all_partitions"
    }
}
