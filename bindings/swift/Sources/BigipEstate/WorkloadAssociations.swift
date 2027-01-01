// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipAdaptor
import BigipErrors
import BigipTransport
import CBigip

/// Read-only identities and attributed evidence for a connected estate lookup.
public enum WorkloadAssociations {
    /// A workload named within its provider.
    public struct WorkloadID: Hashable, Sendable {
        public let provider: String
        public let name: String

        public init(provider: String, name: String) {
            self.provider = provider
            self.name = name
        }
    }

    /// An authority-qualified device object. The key carries the parent for a part.
    public struct ObjectID: Hashable, Sendable {
        public let authority: String
        public let key: Key

        public init(authority: String, key: Key) {
            self.authority = authority
            self.key = key
        }
    }

    /// The selected identity, in either direction of lookup.
    public enum Lookup: Hashable, Sendable {
        case workload(WorkloadID)
        case object(ObjectID)
    }

    /// One relationship. A non-nil ambiguity describes a candidate match.
    public struct Match: Hashable, Sendable {
        public let workload: WorkloadID
        public let object: ObjectID
        public let ambiguity: String?

        public init(workload: WorkloadID, object: ObjectID, ambiguity: String? = nil) {
            self.workload = workload
            self.object = object
            self.ambiguity = ambiguity
        }
    }

    /// Evidence attributed to a single source. Only an empty partial source
    /// can omit its revision.
    public struct Source: Hashable, Sendable {
        public let source: String
        public let revision: String?
        public let associations: [Match]
        public let partialReason: String?

        public init(source: String, revision: String? = nil, associations: [Match], partialReason: String? = nil) {
            self.source = source
            self.revision = revision
            self.associations = associations
            self.partialReason = partialReason
        }
    }

    /// The validated lookup and owned source evidence.
    public struct Report: Equatable, Sendable {
        public let lookup: Lookup
        public let sources: [Source]
    }

    /// Observes the specified lookup. Bound I/O and cooperate with task cancellation.
    public typealias Resolver = @Sendable (Lookup) async throws -> [Source]

    /// The SDK refusal and the provider error that caused it.
    public struct ResolverFailure: Error, Sendable, CustomStringConvertible {
        public let native: BigipError
        public let underlying: any Error

        public var description: String { native.description }
    }
}

private typealias Associations = WorkloadAssociations

private var invalidNativeReport: BigipError {
    .internal(ErrorDetail(code: "bigip.swift.no-handle", errorClass: "internal",
                          message: "the library returned incomplete association evidence"))
}

private extension Associations.WorkloadID {
    init(copying row: bigip_workload_id) throws(BigipError) {
        guard let provider = text(row.provider), let name = text(row.name) else { throw invalidNativeReport }
        self.init(provider: provider, name: name)
    }
}

private extension Associations.ObjectID {
    init(copying row: bigip_association_object) throws(BigipError) {
        guard let authority = text(row.authority), let key = row.key else { throw invalidNativeReport }
        self.init(authority: authority, key: Key(borrowing: key))
    }
}

private extension Associations.Lookup {
    init(copying row: bigip_association_lookup) throws(BigipError) {
        switch row.by {
        case bigip_association_lookup_kind(BIGIP_ASSOCIATION_BY_WORKLOAD):
            self = .workload(try .init(copying: row.workload))
        case bigip_association_lookup_kind(BIGIP_ASSOCIATION_BY_OBJECT):
            self = .object(try .init(copying: row.object))
        default:
            throw invalidNativeReport
        }
    }
}

private extension Associations.Report {
    init(copying report: OpaquePointer) throws(BigipError) {
        var target = bigip_association_lookup()
        guard bigip_association_report_lookup(report, &target) else { throw invalidNativeReport }
        lookup = try .init(copying: target)
        var observations: [Associations.Source] = []
        for index in 0..<bigip_association_report_count(report) {
            var source = bigip_association_evidence()
            var count = 0
            guard bigip_association_report_source_at(report, index, &source, &count),
                  let name = text(source.source) else { throw invalidNativeReport }
            var rows: [Associations.Match] = []
            for position in 0..<count {
                var row = bigip_workload_association()
                guard bigip_association_report_association_at(report, index, position, &row) else {
                    throw invalidNativeReport
                }
                rows.append(.init(workload: try .init(copying: row.workload), object: try .init(copying: row.object),
                                  ambiguity: text(row.ambiguity)))
            }
            observations.append(.init(source: name, revision: text(source.revision), associations: rows,
                                      partialReason: text(source.partial_reason)))
        }
        sources = observations
    }
}

/// Owns the strings and keys a native association view borrows on one thread.
private final class AssociationInput {
    private let arena = Arena()
    private var keys: [OpaquePointer] = []

    deinit {
        for key in keys { bigip_key_free(key) }
    }

    private func string(_ value: String) throws(BigipError) -> UnsafePointer<CChar> {
        guard !value.utf8.contains(0) else { throw BigipError.argument("association text must not contain NUL") }
        return arena.cString(value)
    }

    private func optional(_ value: String?) throws(BigipError) -> UnsafePointer<CChar>? {
        guard let value else { return nil }
        return try string(value)
    }

    private func workload(_ id: Associations.WorkloadID) throws(BigipError) -> bigip_workload_id {
        try bigip_workload_id(provider: string(id.provider), name: string(id.name))
    }

    private func object(_ id: Associations.ObjectID) throws(BigipError) -> bigip_association_object {
        var part: Key? = id.key
        while let key = part {
            guard !key.kind.utf8.contains(0), !key.name.utf8.contains(0) else {
                throw BigipError.argument("association keys must not contain NUL")
            }
            part = key.parent
        }
        let authority = try string(id.authority)
        let key = try id.key.make()
        keys.append(key)
        return bigip_association_object(authority: authority, key: key)
    }

    func lookup(_ value: Associations.Lookup) throws(BigipError) -> bigip_association_lookup {
        switch value {
        case .workload(let id):
            try bigip_association_lookup(by: bigip_association_lookup_kind(BIGIP_ASSOCIATION_BY_WORKLOAD),
                                         workload: workload(id), object: bigip_association_object())
        case .object(let id):
            try bigip_association_lookup(by: bigip_association_lookup_kind(BIGIP_ASSOCIATION_BY_OBJECT),
                                         workload: bigip_workload_id(), object: object(id))
        }
    }

    func add(_ source: Associations.Source, to answer: OpaquePointer) throws(BigipError) -> Bool {
        var evidence = try bigip_association_evidence(source: string(source.source),
                                                       revision: optional(source.revision),
                                                       partial_reason: optional(source.partialReason))
        var rows: [bigip_workload_association] = []
        rows.reserveCapacity(source.associations.count)
        for row in source.associations {
            guard bigip_association_answer_active(answer) else { return false }
            rows.append(try bigip_workload_association(workload: workload(row.workload), object: object(row.object),
                                                      ambiguity: optional(row.ambiguity)))
        }
        return withExtendedLifetime(self) {
            rows.withUnsafeBufferPointer { bigip_association_answer_add(answer, &evidence, $0.baseAddress, $0.count) }
        }
    }
}

/// This box stays on the native caller's thread. Only the resolver closure and
/// copied lookup cross the boundary to an async task.
private final class ResolverBox {
    let resolver: Associations.Resolver
    var failure: (any Error)?

    init(_ resolver: @escaping Associations.Resolver) { self.resolver = resolver }
}

private func observeAssociation(
    _ context: UnsafeMutableRawPointer?, _ lookup: UnsafePointer<bigip_association_lookup>?, _ answer: OpaquePointer?
) -> Bool {
    guard let context, let lookup, let answer, bigip_association_answer_active(answer) else { return false }
    let box = Unmanaged<ResolverBox>.fromOpaque(context).takeUnretainedValue()
    do {
        let selected = try Associations.Lookup(copying: lookup.pointee)
        let resolver = box.resolver
        let sources = try callback(whileActive: { bigip_association_answer_active(answer) }) {
            try await resolver(selected)
        }.get()
        for source in sources {
            guard bigip_association_answer_active(answer), try AssociationInput().add(source, to: answer) else {
                return false
            }
        }
        return bigip_association_answer_active(answer)
    } catch {
        if bigip_association_answer_active(answer) { box.failure = error }
        return false
    }
}

func resolveWorkloadAssociations(
    _ estate: Handle, _ lookup: WorkloadAssociations.Lookup, _ resolver: @escaping WorkloadAssociations.Resolver
) async throws -> WorkloadAssociations.Report {
    try Task.checkCancellation()
    do {
        let result = try await offThePool { call in
            let input = AssociationInput()
            let box = ResolverBox(resolver)
            var target = try input.lookup(lookup)
            var callbacks = bigip_association_resolver(context: Unmanaged.passUnretained(box).toOpaque(),
                                                       observe: observeAssociation)
            defer { withExtendedLifetime((input, box, estate)) {} }
            let report: OpaquePointer
            do throws(BigipError) {
                report = try make {
                    bigip_estate_workload_associations(estate.pointer, &target, &callbacks, call, $0, $1)
                }
            } catch {
                if let failure = box.failure { throw Associations.ResolverFailure(native: error, underlying: failure) }
                throw error
            }
            defer { bigip_association_report_free(report) }
            return try Associations.Report(copying: report)
        }
        try Task.checkCancellation()
        return result
    } catch {
        try Task.checkCancellation()
        throw error
    }
}
