// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipErrors
import BigipTransport
import CBigip

/// A loaded view. It is a value that never changes, and access does no I/O.
public struct View: Sendable, Hashable, RandomAccessCollection {
    public let authority: String
    /// Observations in key order.
    public let observations: [Observation]
    /// Each field that two drivers of the device give with different values, in key order, the
    /// parts after their object.
    public let differences: [SourceDifference]

    public var startIndex: Int { observations.startIndex }
    public var endIndex: Int { observations.endIndex }
    public subscript(position: Int) -> Observation { observations[position] }

    private let positions: [Key: Int]

    /// The observation of a key, also of a part, or nil if the view does not have it.
    public subscript(key: Key) -> Observation? {
        guard let parent = key.parent else { return positions[key].map { observations[$0] } }
        guard let owner = self[parent] else { return nil }
        return owner.parts.first { $0.observation.key == key }?.observation
            ?? owner.blocks.values.joined().first { $0.key == key }
    }

    /// The keys in order.
    public var keys: [Key] { observations.map(\.key) }

    /// The view of the library, for statistics and adoption against this view.
    let native: RetainedView

    init(taking view: OpaquePointer) {
        native = RetainedView(handle: Handle(view, free: bigip_view_free))
        authority = text(bigip_view_authority(view)) ?? ""
        // The library gives one entry for each other driver of each field, in order: join the
        // entries of a field.
        var differences: [SourceDifference] = []
        for index in 0..<bigip_view_difference_count(view) {
            guard let entry = bigip_view_difference_at(view, index)?.pointee, let keyPointer = entry.key
            else { continue }
            let key = Key(borrowing: keyPointer)
            let field = text(entry.field) ?? ""
            let other = SourceDifference.Other(
                source: text(entry.source) ?? "",
                state: entry.other.map { Field($0.pointee).state } ?? .unread)
            if let last = differences.last, last.key == key, last.field == field {
                differences[differences.count - 1] = SourceDifference(
                    key: key, field: field, kept: last.kept, source: last.source, others: last.others + [other])
            } else {
                differences.append(SourceDifference(
                    key: key, field: field, kept: entry.kept.map { Field($0.pointee).state },
                    source: text(entry.kept_source) ?? "", others: [other]))
            }
        }
        self.differences = differences
        var byKey: [Key: [String: [SourceDifference.Other]]] = [:]
        for difference in differences {
            byKey[difference.key, default: [:]][difference.field] = difference.others
        }
        observations = (0..<bigip_view_count(view)).compactMap { index in
            bigip_view_at(view, index).map { Observation(borrowing: $0, differences: byKey) }
        }
        positions = Dictionary(
            observations.enumerated().map { ($1.key, $0) }, uniquingKeysWith: { first, _ in first })
    }
}

/// The view of the library that a view keeps. It takes no part in the equality of a view.
struct RetainedView: Sendable, Hashable {
    let handle: Handle

    static func == (lhs: RetainedView, rhs: RetainedView) -> Bool { true }
    func hash(into hasher: inout Hasher) {}
}
