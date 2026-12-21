// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipErrors
import BigipSecret
import BigipTransport
import CBigip
import Foundation

/// A device of an adaptor.
public final class Device: Sendable {
    let handle: Handle

    init(handle: Handle) {
        self.handle = handle
    }

    public var authority: String { text(bigip_device_authority(handle.pointer)) ?? "" }

    /// The key of an object of a catalogue kind, such as `ltm/pool`. No I/O.
    public func key(kind: String, path: String) throws(BigipError) -> Key {
        let key = try make { bigip_device_key(handle.pointer, kind, path, $0, $1) }
        defer { bigip_key_free(key) }
        return Key(borrowing: key)
    }

    /// Calls a function with the C handle of a key. No I/O.
    func withKey<R>(_ key: Key, _ body: (OpaquePointer) throws(BigipError) -> R) throws(BigipError) -> R {
        let c = try make { bigip_device_key(handle.pointer, key.kind, key.name, $0, $1) }
        defer { bigip_key_free(c) }
        return try body(c)
    }

    /// Loads objects into a view: every object of a kind, or the keys, or both, and each
    /// object that a link path reaches.
    /// - Parameter whole: The account sees every partition, so a missing object is absent.
    public func load(kind: String? = nil, keys: [Key] = [], follow: [String] = [], whole: Bool = false)
        async throws -> View
    {
        let handle = self.handle
        let keyHandles = try keys.map { key throws(BigipError) in
            Handle(try make { bigip_device_key(handle.pointer, key.kind, key.name, $0, $1) }, free: bigip_key_free)
        }
        return try await offThePool { call in
            let arena = Arena()
            defer { withExtendedLifetime(arena) {} }
            var options = bigip_load_options()
            options.kind = arena.optionalCString(kind)
            options.keys = arena.buffer(keyHandles.map { Optional($0.pointer) })
            options.key_count = keyHandles.count
            options.follow = arena.strings(follow)
            options.follow_count = follow.count
            options.whole = whole
            options.call = call
            let view = try withExtendedLifetime((arena, keyHandles)) { () throws(BigipError) in
                try make { bigip_device_load(handle.pointer, &options, $0, $1) }
            }
            return View(taking: view)
        }
    }

    /// Reads statistics for a catalogue kind against a view loaded from this device.
    public func statistics(_ view: View, kind: String) async throws -> Statistics {
        let device = handle
        let viewHandle = view.native.handle
        return try await offThePool { call in
            var json: UnsafeMutablePointer<CChar>?
            defer { bigip_text_free(json) }
            try withExtendedLifetime((device, viewHandle)) { () throws(BigipError) in
                try attempt { bigip_device_statistics(device.pointer, viewHandle.pointer, kind, call, &json, $0) }
            }
            guard let json else {
                throw BigipError.internal(ErrorDetail(
                    code: "bigip.swift.no-statistics", errorClass: "internal",
                    message: "the call succeeded and gave no statistics"))
            }
            return try JSONDecoder().decode(Statistics.self, from: Data(String(cString: json).utf8))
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
    /// - Parameter managed: The managed fields. None is the full object.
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
        let handle = self.handle
        return try keys.map { key throws(BigipError) in
            Handle(try make { bigip_device_key(handle.pointer, key.kind, key.name, $0, $1) }, free: bigip_key_free)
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
