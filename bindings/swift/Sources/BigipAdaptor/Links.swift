// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// What a view knows about the links between its objects, and why it has no value or no object.
// The structs of BigipModel are over it. No call here does I/O.

import BigipErrors
import BigipTransport
import CBigip

/// A link of a field, or a user of an object.
package struct LinkEntry: Sendable, Hashable {
    package let name: String
    package let key: Key?
    package let field: String
    /// Why it leads to no object, such as `not-loaded`, or nil.
    package let reason: String?
    package let error: BigipError?

    /// False for a field without a value.
    package var isSet: Bool { reason != "not-configured" }
}

extension View {
    /// Each kind that the device refused in a partial load, with its error.
    public var refused: [String: BigipError] {
        var found: [String: BigipError] = [:]
        withView { view in
            for index in 0..<bigip_view_refused_count(view) {
                guard let kind = text(bigip_view_refused_at(view, index)) else { continue }
                do throws(BigipError) {
                    try attempt { bigip_view_check_kind(view, kind, $0) }
                } catch {
                    found[kind] = error
                }
            }
        }
        return found
    }

    private func withView<R, E: Error>(_ body: (OpaquePointer) throws(E) -> R) throws(E) -> R {
        let handle = native.handle
        defer { withExtendedLifetime(handle) {} }
        return try body(handle.pointer)
    }

    private func with<R>(_ key: Key, _ body: (OpaquePointer, OpaquePointer) throws(BigipError) -> R)
        throws(BigipError) -> R
    {
        let c = try key.make()
        defer { bigip_key_free(c) }
        return try withView { view throws(BigipError) in try body(view, c) }
    }

    private static func entries(taking links: OpaquePointer) -> (entries: [LinkEntry], complete: Bool) {
        defer { bigip_links_free(links) }
        let entries = (0..<bigip_links_count(links)).map { index in
            LinkEntry(
                name: text(bigip_links_name_at(links, index)) ?? "",
                key: bigip_links_key_at(links, index).map { Key(borrowing: $0) },
                field: text(bigip_links_field_at(links, index)) ?? "",
                reason: text(bigip_links_reason_at(links, index)),
                error: bigip_links_error_at(links, index).map { BigipError(ErrorDetail(borrowing: $0)) })
        }
        return (entries, bigip_links_complete(links))
    }

    /// A native object of a block in the view of a document, or nil after the last one.
    package func documentObject(at pointer: String, _ index: Int) throws(BigipError) -> Key? {
        try withView { view throws(BigipError) in
            var key: OpaquePointer?
            try attempt { bigip_view_document_object(view, pointer, index, &key, $0) }
            return key.map { Key(borrowing: $0) }
        }
    }

    /// The object with a path and one of some kinds.
    package func named(_ path: String, kinds: [String]) throws(BigipError) -> Key {
        let arena = Arena()
        defer { withExtendedLifetime(arena) {} }
        return try withView { view throws(BigipError) in
            var key: OpaquePointer?
            try attempt { bigip_view_named(view, arena.strings(kinds), kinds.count, path, &key, $0) }
            guard let key else { throw BigipError.argument("the view gave no key") }
            return Key(borrowing: key)
        }
    }

    package func links(of key: Key, field: String, through: String? = nil, kind: String? = nil)
        throws(BigipError) -> [LinkEntry]
    {
        try with(key) { view, key throws(BigipError) in
            Self.entries(taking: try make { bigip_view_links(view, key, field, through, kind, $0, $1) })
                .entries.filter(\.isSet)
        }
    }

    package func users(of key: Key) throws(BigipError) -> (entries: [LinkEntry], complete: Bool) {
        try with(key) { view, key throws(BigipError) in
            Self.entries(taking: try make { bigip_view_users(view, key, $0, $1) })
        }
    }

    /// Throws if a field has no value to read. A field that is not set does not throw.
    package func requireField(_ key: Key, _ field: String) throws(BigipError) {
        try with(key) { view, key throws(BigipError) in
            try attempt { bigip_view_check_field(view, key, field, $0) }
        }
    }

    /// Throws if a list of the parts of an object would not have each of them.
    package func requireParts(_ key: Key, _ field: String, _ kind: String) throws(BigipError) {
        try with(key) { view, key throws(BigipError) in
            try attempt { bigip_view_check_parts(view, key, field, kind, $0) }
        }
    }

    /// Throws if a list of the objects of a kind would not have each of them.
    package func requireKind(_ kind: String) throws(BigipError) {
        try withView { view throws(BigipError) in try attempt { bigip_view_check_kind(view, kind, $0) } }
    }

    /// Throws if the view cannot tell if an object exists.
    package func requireObject(_ key: Key) throws(BigipError) {
        let object = key.parent ?? key
        try withView { view throws(BigipError) in
            try attempt { bigip_view_check_object(view, object.kind, object.name.isEmpty ? nil : object.name, $0) }
        }
    }

    /// Which part of a database variable to read.
    package enum VariablePart: Sendable { case value, preset, range }

    /// Reads a database variable. The variable of the C interface is valid only in the closure.
    package func readVariable<R>(_ key: Key, _ part: VariablePart, _ body: (OpaquePointer) -> R)
        throws(BigipError) -> R
    {
        try with(key) { view, key throws(BigipError) in
            let variable = try make { out, error in
                switch part {
                case .value: bigip_view_variable(view, key, out, error)
                case .preset: bigip_view_variable_default(view, key, out, error)
                case .range: bigip_view_variable_range(view, key, out, error)
                }
            }
            defer { bigip_variable_free(variable) }
            return body(variable)
        }
    }

    package func isPair(_ certificate: Key, _ key: Key, in other: View) throws(BigipError) -> Bool {
        var pair = false
        try with(certificate) { view, certificate throws(BigipError) in
            try other.with(key) { keys, key throws(BigipError) in
                try attempt { bigip_view_is_pair(view, certificate, keys, key, &pair, $0) }
            }
        }
        return pair
    }
}
