// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipErrors
import BigipTransport
import CBigip

/// A local query over a pinned inventory snapshot.
public struct InventoryQuery: Sendable {
    public let kind: String
    /// Nil includes every observed partition.
    public let partition: String?
    /// Nil keeps all observed fields. An empty array keeps identity and provenance.
    public let fields: [String]?

    public init(kind: String, partition: String? = nil, fields: [String]? = nil) {
        self.kind = kind
        self.partition = partition
        self.fields = fields
    }
}

/// A continuation tied to the scan that produced it.
public struct InventoryCursor: Sendable {
    fileprivate let native: Handle
}

/// Owned observations and the optional continuation of a local scan.
public struct InventoryPage: Sendable {
    public let rows: [Observation]
    /// Nil means the scan is exhausted. Check the scan separately for source coverage.
    public let next: InventoryCursor?
}

/// A local indexed query that can outlive its snapshot.
public struct InventoryScan: Sendable {
    let native: Handle

    /// Whether the source proves coverage for this collection.
    public var hasCoverage: Bool {
        let handle = native
        defer { withExtendedLifetime(handle) {} }
        return bigip_inventory_scan_has_coverage(handle.pointer)
    }

    /// Whether the two scans see the same pinned revision.
    /// Continuations still belong to their original scans.
    public func sharesRevision(with other: InventoryScan) -> Bool {
        let handles = (native, other.native)
        defer { withExtendedLifetime(handles) {} }
        return bigip_inventory_scans_share_revision(handles.0.pointer, handles.1.pointer)
    }

    /// Read up to limit observations. Omit after to start at the beginning.
    /// A failed or cancelled page leaves the input cursor usable for retry.
    public func page(limit: Int, after: InventoryCursor? = nil) async throws -> InventoryPage {
        guard limit > 0 else { throw BigipError.argument("an inventory page limit must be positive") }
        let scan = native
        let cursor = after?.native
        return try await offThePool { call in
            defer { withExtendedLifetime((scan, cursor)) {} }
            let pointer = try make { bigip_inventory_scan_page(scan.pointer, limit, cursor?.pointer, call, $0, $1) }
            let page = Handle(pointer, free: bigip_inventory_page_free)
            defer { withExtendedLifetime(page) {} }
            let rows = try (0..<bigip_inventory_page_count(page.pointer)).map { index in
                guard let row = bigip_inventory_page_at(page.pointer, index) else {
                    throw BigipError.internal(ErrorDetail(
                        code: "bigip.swift.no-handle", errorClass: "internal",
                        message: "the inventory page returned no observation"))
                }
                return Observation(borrowing: row)
            }
            let next: InventoryCursor?
            if let borrowed = bigip_inventory_page_next(page.pointer) {
                guard let copy = bigip_inventory_cursor_copy(borrowed) else {
                    throw BigipError.internal(ErrorDetail(
                        code: "bigip.swift.no-handle", errorClass: "internal",
                        message: "the inventory page returned no continuation"))
                }
                next = InventoryCursor(native: Handle(copy, free: bigip_inventory_cursor_free))
            } else {
                next = nil
            }
            return InventoryPage(rows: rows, next: next)
        }
    }
}
