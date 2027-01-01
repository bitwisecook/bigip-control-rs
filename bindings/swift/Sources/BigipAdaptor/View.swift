// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipErrors
import BigipTransport
import CBigip

/// Configuration observations from one load of a device or archive.
///
/// ## Read a saved configuration
///
/// Await ``Device/load(kinds:keys:follow:whole:partial:)`` to read through the device's driver.
/// The returned view keeps the observations from that load. Looking up an object or following
/// a link in the view is synchronous and does no I/O. Load again to read the source again.
///
/// This excerpt from the Swift `CertificatePath` example uses the typed helpers in `BigipModel`.
/// The archive-backed `device` and virtual-server path `arguments[2]` come from the full example.
///
/// ```swift
/// let view = try await device.load(
///     Ltm.Virtual.self, follow: ["profiles.cert-key-chain.cert", "profiles.cert-key-chain.key"])
/// let server = try view.object(Ltm.Virtual.self, named: arguments[2])
/// ```
///
/// On the supplied UCS, the example follows the client SSL profile of `/Shop/checkout` to the
/// saved certificate and key. It reports `the pair matches`.
///
/// For a raw lookup, use `view[key]` to get an ``Observation``. Here `nil` means the view has
/// no observation for that key. Use the observation's `presence` for the recorded existence result.
///
/// [Observation flow and runnable Swift example](https://bitwisecook.github.io/bigip-control-rs/bindings/swift/docs/getting-started.html#listener-observation-diagram)
/// · [Observation glossary entry](https://bitwisecook.github.io/bigip-control-rs/python-api/glossary.html#term-Observation)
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

    package init(taking view: OpaquePointer) {
        self.init(handle: Handle(view, free: bigip_view_free))
    }

    init(handle: Handle) {
        native = RetainedView(handle: handle)
        let view = handle.pointer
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
                differences.append(
                    SourceDifference(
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
