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
        guard (1...500).contains(projection.pageSize), projection.maxRows > 0 else {
            throw BigipError.argument("invalid REST inventory row limits")
        }
        let names = [projection.authority, projection.kind, projection.partition] + projection.fields
        guard names.allSatisfy({ !$0.utf8.contains(0) }) else {
            throw BigipError.argument("a REST inventory name contains a NUL byte")
        }
        var credentials = providers
        credentials.directory = nil
        let provided = try cProviders(credentials)
        let driver = handle
        return try await offThePool { call in
            let arena = Arena()
            defer { withExtendedLifetime((arena, driver, provided)) {} }
            var input = bigip_rest_inventory_request(
                authority: arena.cString(projection.authority), kind: arena.cString(projection.kind),
                partition: arena.cString(projection.partition), fields: arena.strings(projection.fields),
                field_count: projection.fields.count, page_size: projection.pageSize, max_rows: projection.maxRows)
            let result = try make { bigip_driver_inventory_rest(driver.pointer, provided.pointer, &input, call, $0, $1) }
            defer { bigip_rest_inventory_free(result) }
            return RestInventory(borrowing: result)
        }
    }
}
