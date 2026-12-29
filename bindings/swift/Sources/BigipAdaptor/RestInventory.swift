// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipDriver
import BigipErrors
import BigipTransport
import CBigip
import Foundation

/// A field projection of one concrete REST collection in one partition.
public struct InventoryRequest: Sendable {
    public let authority: String
    public let kind: String
    public let partition: String
    /// Catalogue fields. Empty reads identity and generation.
    public let fields: [String]
    /// Maximum rows per REST exchange, from 1 through 500.
    public let pageSize: Int
    /// Positive total row budget.
    public let maxRows: Int

    public init(
        authority: String, kind: String, partition: String, fields: [String] = [],
        pageSize: Int = 100, maxRows: Int = 1_000
    ) {
        self.authority = authority
        self.kind = kind
        self.partition = partition
        self.fields = fields
        self.pageSize = pageSize
        self.maxRows = maxRows
    }

    fileprivate func validate() throws(BigipError) {
        guard (1...500).contains(pageSize), maxRows > 0 else {
            throw BigipError.argument("invalid REST inventory row limits")
        }
        let names = [authority, kind, partition] + fields
        guard names.allSatisfy({ !$0.utf8.contains(0) }) else {
            throw BigipError.argument("a REST inventory name contains a NUL byte")
        }
    }
}

/// A bounded set of running observations for discovery.
public struct RestInventory: Sendable {
    public let authority: String
    public let member: String
    public let version: String
    public let build: String
    public let readAt: Date
    /// Independent, typed copies in read order.
    public let observations: [Observation]

    fileprivate init(borrowing inventory: OpaquePointer) {
        authority = text(bigip_rest_inventory_authority(inventory)) ?? ""
        member = text(bigip_rest_inventory_member(inventory)) ?? ""
        version = text(bigip_rest_inventory_version(inventory)) ?? ""
        build = text(bigip_rest_inventory_build(inventory)) ?? ""
        readAt = Date(timeIntervalSince1970: Double(bigip_rest_inventory_read_at_ms(inventory)) / 1_000)
        observations = (0..<bigip_rest_inventory_count(inventory)).compactMap { index in
            bigip_rest_inventory_at(inventory, index).map { Observation(borrowing: $0) }
        }
    }
}

extension RestDriver {
    /// Reads selected fields and object generations from one running member.
    ///
    /// The result is for discovery. Use fresh adaptor evidence for a checked
    /// change. A missing row does not establish absence.
    public func inventory(
        _ projection: InventoryRequest, providers: Providers = .inMemory
    ) async throws -> RestInventory {
        try projection.validate()
        var credentials = providers
        credentials.directory = nil
        let provided = try cProviders(credentials)
        let driver = handle
        return try await offThePool { call in
            let capture = try readInventory(projection, driver: driver, providers: provided, call: call)
            defer { withExtendedLifetime(capture) {} }
            return RestInventory(borrowing: capture.pointer)
        }
    }
}

private func readInventory(
    _ projection: InventoryRequest, driver: Handle, providers: Handle, call: OpaquePointer
) throws(BigipError) -> Handle {
    let arena = Arena()
    defer { withExtendedLifetime((arena, driver, providers)) {} }
    var input = bigip_rest_inventory_request(
        authority: arena.cString(projection.authority), kind: arena.cString(projection.kind),
        partition: arena.cString(projection.partition), fields: arena.strings(projection.fields),
        field_count: projection.fields.count, page_size: projection.pageSize, max_rows: projection.maxRows)
    let result = try make { bigip_driver_inventory_rest(driver.pointer, providers.pointer, &input, call, $0, $1) }
    return Handle(result, free: bigip_rest_inventory_free)
}

/// One immutable view assembled from projected REST captures.
public struct InventorySnapshot: Sendable {
    /// Outcome of following a direct catalogue field in the captured view.
    public enum Link: Sendable {
        case resolved(Observation)
        case notConfigured
        case notFound
        case notLoaded
    }

    private let native: Handle
    /// The view retains the snapshot and can outlive it.
    public let view: View
    public let member: String
    public let version: String
    public let build: String
    /// The start time of the oldest capture.
    public let readAt: Date

    fileprivate init(taking pointer: OpaquePointer, captures: [Handle]) throws(BigipError) {
        let handle = Handle(pointer, free: bigip_inventory_snapshot_free)
        defer { withExtendedLifetime(captures) {} }
        guard let first = captures.first,
              let borrowed = bigip_inventory_snapshot_view(pointer),
              let oldest = captures.map({ bigip_rest_inventory_read_at_ms($0.pointer) }).min()
        else {
            throw .internal(ErrorDetail(
                code: "bigip.swift.no-handle", errorClass: "internal",
                message: "the inventory snapshot returned no view"))
        }
        native = handle
        view = View(handle: Handle(borrowed, free: { _ in withExtendedLifetime(handle) {} }))
        member = text(bigip_rest_inventory_member(first.pointer)) ?? ""
        version = text(bigip_rest_inventory_version(first.pointer)) ?? ""
        build = text(bigip_rest_inventory_build(first.pointer)) ?? ""
        readAt = Date(timeIntervalSince1970: Double(oldest) / 1_000)
    }

    /// Index a local query without sending device requests.
    public func scan(_ query: InventoryQuery) async throws -> InventoryScan {
        let names = [query.kind, query.partition ?? ""] + (query.fields ?? [])
        guard names.allSatisfy({ !$0.utf8.contains(0) }) else {
            throw BigipError.argument("an inventory name contains a NUL byte")
        }
        let snapshot = native
        return try await offThePool { call in
            let arena = Arena()
            defer { withExtendedLifetime((arena, snapshot)) {} }
            let fields = query.fields ?? []
            var input = bigip_inventory_query(
                kind: arena.cString(query.kind), partition: arena.optionalCString(query.partition),
                fields: arena.strings(fields), field_count: fields.count, project_fields: query.fields != nil)
            let pointer = try make { bigip_inventory_snapshot_scan(snapshot.pointer, &input, call, $0, $1) }
            return InventoryScan(native: Handle(pointer, free: bigip_inventory_scan_free))
        }
    }

    /// Searches this revision locally. The returned scan owns its continuation scope.
    public func search(_ query: InventorySearch) async throws -> InventoryScan {
        let snapshot = native
        return try await offThePool { call in
            let arena = Arena()
            defer { withExtendedLifetime((arena, snapshot)) {} }
            var input = try query.native(in: arena)
            let pointer = try make { bigip_inventory_snapshot_search(snapshot.pointer, &input, call, $0, $1) }
            return InventoryScan(native: Handle(pointer, free: bigip_inventory_scan_free))
        }
    }

    /// Follows a direct link inside this view without sending a device request.
    public func link(from key: Key, field: String) throws(BigipError) -> Link {
        guard !field.utf8.contains(0) else { throw .argument("an inventory link field contains a NUL byte") }
        let source = try key.make()
        defer { bigip_key_free(source) }
        let handle = native
        defer { withExtendedLifetime(handle) {} }
        var target: OpaquePointer?
        var state = BIGIP_INVENTORY_LINK_NOT_LOADED
        try attempt { bigip_inventory_snapshot_link(handle.pointer, source, field, &target, &state, $0) }
        switch state {
        case BIGIP_INVENTORY_LINK_RESOLVED:
            if let target, let key = bigip_observation_key(target), let result = view[Key(borrowing: key)] {
                return .resolved(result)
            }
            throw .internal(ErrorDetail(code: "bigip.swift.no-handle", errorClass: "internal",
                                        message: "the inventory link returned no observation"))
        case BIGIP_INVENTORY_LINK_NOT_CONFIGURED: return .notConfigured
        case BIGIP_INVENTORY_LINK_NOT_FOUND: return .notFound
        default: return .notLoaded
        }
    }
}

extension RestDriver {
    /// Reads projections and assembles one snapshot from the same authority and physical member/build.
    ///
    /// Each request has its own row budget. Duplicate keys fail. A missing row does not establish
    /// absence. The underlying REST reads may finish at different times.
    public func inventorySnapshot(
        _ projections: [InventoryRequest], providers: Providers = .inMemory
    ) async throws -> InventorySnapshot {
        guard !projections.isEmpty else { throw BigipError.argument("an inventory snapshot needs a capture") }
        for projection in projections { try projection.validate() }
        var credentials = providers
        credentials.directory = nil
        let provided = try cProviders(credentials)
        let driver = handle
        return try await offThePool { call in
            let captures = try projections.map { projection in
                try readInventory(projection, driver: driver, providers: provided, call: call)
            }
            defer { withExtendedLifetime(captures) {} }
            let pointers = captures.map { Optional($0.pointer) }
            let snapshot = try pointers.withUnsafeBufferPointer { inputs in
                try make { bigip_inventory_snapshot_new(inputs.baseAddress, inputs.count, call, $0, $1) }
            }
            return try InventorySnapshot(taking: snapshot, captures: captures)
        }
    }
}
