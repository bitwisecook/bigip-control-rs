// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipErrors
import CBigip

/// One change of a preview.
public struct Change: Sendable, Hashable {
    /// The object or the part.
    public let key: Key
    /// Path of the field.
    public let path: [String]
    /// Such as `managed_change`, `pending` or `no_change`.
    public let classification: String
    /// Value before the change.
    public let before: Value?
    /// Edit: `set`, `clear`, `pending`, `secret` and others.
    public let operation: String
    /// Value of the edit. A secret has no value here.
    public let value: Value?

    init(_ change: bigip_change) {
        key = Key(borrowing: change.key)
        path = UnsafeBufferPointer(start: change.path, count: change.path_count).map {
            text($0) ?? ""
        }
        classification = text(change.classification) ?? ""
        before = Value(change.before)
        operation = text(change.operation) ?? ""
        value = Value(change.value)
    }
}

/// A preview: the changes, the units and the blockers. It is a value.
public struct Preview: Sendable {
    /// Digest that a stored preview and an approval name.
    public let digest: String
    /// True when nothing blocks the change.
    public let isReady: Bool
    /// Whole preview as JSON: changes, units, requirements and blockers.
    public let json: String
    public let changes: [Change]
    public let blockers: [BigipError]
    /// Each step that has no inverse: code `bigip.preview.irreversible`, the reason as the message,
    /// and the target in the record. `Transaction.acceptIrreversible()` accepts them.
    public let irreversible: [BigipError]
    /// Each owner that traffic uses and that changes in place, before the switch: code
    /// `bigip.activation.in-place`, the effect as the message, and the owner in the record.
    /// `Transaction.activation(_:_:)` with `in-place` adds them.
    public let inPlace: [BigipError]
    /// What the plan cannot check and the program should: the advice as the message, and the target
    /// in the record. A warning blocks nothing.
    public let warnings: [BigipError]
    /// The ordered groups, each in its own native transaction. Empty when one driver carries the
    /// whole change as one switch. `Transaction.acceptOrdered()` accepts them.
    public let groups: [Group]

    /// One group of an ordered plan: the driver and the keys that it changes.
    public struct Group: Sendable, Hashable {
        /// The driver, such as `rest` or `tmsh`.
        public let driver: String
        public let keys: [Key]
    }

    init(taking preview: OpaquePointer) {
        defer { bigip_preview_free(preview) }
        digest = text(bigip_preview_digest(preview)) ?? ""
        isReady = bigip_preview_ready(preview)
        json = text(bigip_preview_json(preview)) ?? "{}"
        changes = (0..<bigip_preview_change_count(preview)).compactMap { index in
            bigip_preview_change_at(preview, index).map { Change($0.pointee) }
        }
        blockers = (0..<bigip_preview_blocker_count(preview)).compactMap { index in
            bigip_preview_blocker_at(preview, index).map { BigipError(ErrorDetail(borrowing: $0)) }
        }
        irreversible = (0..<bigip_preview_irreversible_count(preview)).compactMap { index in
            bigip_preview_irreversible_at(preview, index).map { BigipError(ErrorDetail(borrowing: $0)) }
        }
        inPlace = (0..<bigip_preview_in_place_count(preview)).compactMap { index in
            bigip_preview_in_place_at(preview, index).map { BigipError(ErrorDetail(borrowing: $0)) }
        }
        warnings = (0..<bigip_preview_warning_count(preview)).compactMap { index in
            bigip_preview_warning_at(preview, index).map { BigipError(ErrorDetail(borrowing: $0)) }
        }
        groups = (0..<bigip_preview_group_count(preview)).map { index in
            Group(
                driver: text(bigip_preview_group_driver(preview, index)) ?? "",
                keys: (0..<bigip_preview_group_key_count(preview, index)).compactMap { key in
                    bigip_preview_group_key_at(preview, index, key).map { Key(borrowing: $0) }
                })
        }
    }
}
