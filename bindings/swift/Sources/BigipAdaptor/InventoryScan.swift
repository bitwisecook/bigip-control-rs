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

/// Search within one pinned snapshot. All criteria must match.
public struct InventorySearch: Sendable {
    /// Match the domain as written in the observation.
    public enum RouteDomain: Sendable {
        case any
        case unqualified
        case exact(UInt32)
    }

    /// A predicate over a name, field state, typed value, or address.
    public enum Criterion: Sendable {
        case name(String, maxEdits: UInt8 = 0)
        case equals(field: String, value: Value)
        case textContains(field: String, text: String)
        case opaqueContains(field: String, text: String)
        case null(field: String)
        case unset(field: String)
        /// A nil field searches every observed field. Supply an IP without a port or route domain.
        case address(String, field: String? = nil, routeDomain: RouteDomain = .any)
    }

    public let kind: String?
    public let partition: String?
    public let criteria: [Criterion]
    /// Nil keeps all observed fields. An empty array keeps identity and provenance.
    public let fields: [String]?

    public init(criteria: [Criterion], kind: String? = nil, partition: String? = nil, fields: [String]? = nil) {
        self.criteria = criteria
        self.kind = kind
        self.partition = partition
        self.fields = fields
    }

    func native(in arena: Arena) throws(BigipError) -> bigip_inventory_search_query {
        let fields = fields ?? []
        let names = [kind ?? "", partition ?? ""] + fields
        guard names.allSatisfy({ !$0.utf8.contains(0) }) else {
            throw .argument("an inventory search name contains a NUL byte")
        }
        var predicates: [bigip_inventory_criterion] = []
        predicates.reserveCapacity(criteria.count)
        for criterion in criteria { predicates.append(try criterion.native(in: arena)) }
        return bigip_inventory_search_query(
            kind: arena.optionalCString(kind), partition: arena.optionalCString(partition),
            criteria: arena.buffer(predicates), criterion_count: predicates.count,
            fields: arena.strings(fields), field_count: fields.count, project_fields: self.fields != nil)
    }
}

extension InventorySearch.Criterion {
    fileprivate func native(in arena: Arena) throws(BigipError) -> bigip_inventory_criterion {
        var result = bigip_inventory_criterion()
        switch self {
        case .name(let text, let maxEdits):
            result.type = BIGIP_INVENTORY_NAME
            result.text = try searchText(text, in: arena)
            result.max_edits = maxEdits
        case .equals(let field, let value):
            result.type = BIGIP_INVENTORY_FIELD_EQUALS
            result.field = try searchText(field, in: arena)
            try validateSearchValue(value)
            result.value = arena.buffer([arena.data(value)])
        case .textContains(let field, let text):
            result.type = BIGIP_INVENTORY_FIELD_TEXT_CONTAINS
            result.field = try searchText(field, in: arena)
            result.text = try searchText(text, in: arena)
        case .opaqueContains(let field, let text):
            result.type = BIGIP_INVENTORY_FIELD_OPAQUE_CONTAINS
            result.field = try searchText(field, in: arena)
            result.text = try searchText(text, in: arena)
        case .null(let field):
            result.type = BIGIP_INVENTORY_FIELD_NULL
            result.field = try searchText(field, in: arena)
        case .unset(let field):
            result.type = BIGIP_INVENTORY_FIELD_UNSET
            result.field = try searchText(field, in: arena)
        case .address(let ip, let field, let domain):
            result.type = BIGIP_INVENTORY_ADDRESS
            result.text = try searchText(ip, in: arena)
            if let field { result.field = try searchText(field, in: arena) }
            switch domain {
            case .any: result.domain = BIGIP_INVENTORY_ANY_DOMAIN
            case .unqualified: result.domain = BIGIP_INVENTORY_UNQUALIFIED_DOMAIN
            case .exact(let id):
                result.domain = BIGIP_INVENTORY_EXACT_DOMAIN
                result.route_domain = id
            }
        }
        return result
    }
}

private func searchText(_ text: String, in arena: Arena) throws(BigipError) -> UnsafePointer<CChar> {
    guard !text.utf8.contains(0) else { throw .argument("an inventory search string contains a NUL byte") }
    return arena.cString(text)
}

private func validateSearchValue(_ value: Value) throws(BigipError) {
    if let text = value.text, text.utf8.contains(0) {
        throw .argument("an inventory search value contains a NUL byte")
    }
    for item in value.list ?? [] { try validateSearchValue(item) }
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
