// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipAdaptor
import BigipErrors
import BigipTransport
import CBigip
import Foundation

/// A writable estate over an existing adaptor. Use a directory journal when
/// you need recovery after the process ends.
///
/// This entry point stages device drafts and can declare DNS serving paths.
/// `Estate` is the separate read-only manifest preview.
public final class CheckedEstate: Sendable {
    private let handle: Handle

    /// Opens an estate over the adaptor's drivers and journal. No device I/O.
    public convenience init(adaptor: Adaptor) throws(BigipError) {
        try self.init(adaptor: adaptor, servingPaths: [])
    }

    /// Declares the optional DNS paths that this estate coordinates. The native
    /// estate copies each path. This operation does not contact a device.
    public init(adaptor: Adaptor, servingPaths: [ServingPath]) throws(BigipError) {
        let arena = Arena()
        var paths: [bigip_estate_serving_path] = []
        for path in servingPaths {
            paths.append(try path.native(arena))
        }
        let nativePaths = arena.buffer(paths)
        defer { withExtendedLifetime(arena) {} }
        let estate = try make { bigip_estate_open(adaptor.handle.pointer, nativePaths, paths.count, $0, $1) }
        handle = Handle(estate, free: bigip_estate_free)
    }

    /// Reads the same objects from every device, by authority. Each device answers, and one that fails hides
    /// no other. The parameters are those of `Device.load`.
    public func load(
        kinds: [String] = [], keys: [Key] = [], follow: [String] = [], whole: Bool = false, partial: Bool = false
    ) async throws -> [String: Result<View, BigipError>] {
        try await loadKept(
            kinds: kinds, keys: keys, follow: follow, whole: whole, partial: partial, maxAgeMilliseconds: 0)
    }

    /// As ``load(kinds:keys:follow:whole:partial:)``, and permits kept answers by the rule of `Device.loadKept`.
    public func loadKept(
        kinds: [String] = [], keys: [Key] = [], follow: [String] = [], whole: Bool = false,
        partial: Bool = false, maxAgeMilliseconds: UInt64
    ) async throws -> [String: Result<View, BigipError>] {
        let estate = handle
        return try await offThePool { call in
            let load = try NativeLoad(kinds: kinds, keys: keys, follow: follow, whole: whole, partial: partial)
            let views = try load.make(call: call) {
                bigip_estate_load_kept(estate.pointer, $0, maxAgeMilliseconds, $1, $2)
            }
            defer { bigip_estate_views_free(views) }
            var results: [String: Result<View, BigipError>] = [:]
            for index in 0..<bigip_estate_views_count(views) {
                guard let authority = text(bigip_estate_views_authority_at(views, index)) else { continue }
                if let view = bigip_estate_views_take(views, index) {
                    results[authority] = .success(View(taking: view))
                } else if let error = bigip_estate_views_error_at(views, index) {
                    results[authority] = .failure(BigipError(ErrorDetail(borrowing: error)))
                }
            }
            return results
        }
    }

    /// Defines what the coordinator does if a later participant fails.
    public enum FailurePolicy: String, Sendable {
        /// Attempt to reverse earlier changes under the normal revert guards.
        case revert
        /// Retain earlier changes for inspection and recovery.
        case hold
        /// Prepare the refused participant again and switch it.
        case retry
    }

    /// Drafts a stage in the supplied authority order. No device I/O.
    public func stage(
        release: String, name: String, authorities: [String], onFailure: FailurePolicy = .revert
    ) throws(BigipError) -> EstateStage {
        guard !release.utf8.contains(0), !name.utf8.contains(0), authorities.allSatisfy({ !$0.utf8.contains(0) }) else {
            throw BigipError.invalidArgument("estate stage names and authorities must not contain NUL")
        }
        let arena = Arena()
        let names = arena.strings(authorities)
        defer { withExtendedLifetime(arena) {} }
        let stage = try make {
            bigip_estate_transaction(
                handle.pointer, release, name, names, authorities.count, onFailure.rawValue, $0, $1)
        }
        return EstateStage(handle: Handle(stage, free: bigip_estate_transaction_free))
    }

    /// Reads the stage from the journal. An unknown ID gives a native error.
    public func status(_ id: String) async throws -> EstateStageStatus {
        guard !id.utf8.contains(0) else {
            throw BigipError.invalidArgument("an estate stage ID must not contain NUL")
        }
        return try await offThePool { call in
            try stageJSON { bigip_estate_status(self.handle.pointer, id, call, $0, $1) }
        }
    }

    /// Continues unfinished stages in this journal. Recovery can contact devices.
    /// Reopen the adaptor with the same journal and drivers before calling this
    /// in a new process. Wait for the earlier coordinator to stop first.
    public func recover() async throws -> [EstateStageStatus] {
        try await offThePool { call in
            try stageJSON { bigip_estate_recover(self.handle.pointer, call, $0, $1) }
        }
    }

    /// Reads workload relationships scoped to the adaptor's registered authorities.
    ///
    /// The resolver returns independent source observations. An empty array indicates
    /// no source coverage. Cancelling the Swift wait requests cancellation of the
    /// resolver task. Only the SDK may publish the report, and association evidence
    /// grants no write authority.
    public func workloadAssociations(
        _ lookup: WorkloadAssociations.Lookup, resolver: @escaping WorkloadAssociations.Resolver
    ) async throws -> WorkloadAssociations.Report {
        try await resolveWorkloadAssociations(handle, lookup, resolver)
    }
}

/// The draft of a single multi-device change. Save its ID before preparation.
public final class EstateStage: Sendable {
    private let handle: Handle

    fileprivate init(handle: Handle) { self.handle = handle }

    /// The stable journal lookup ID. No device I/O.
    public var id: String { text(bigip_estate_transaction_id(handle.pointer)) ?? "" }

    /// Copies an unsubmitted device draft into the stage. No device I/O.
    public func use(_ draft: Transaction) throws(BigipError) {
        try attempt { bigip_estate_transaction_use_draft(handle.pointer, draft.handle.pointer, $0) }
    }

    /// Reads the participants and returns the checked plans and traffic guarantee as JSON.
    public func preview() async throws -> String {
        try await offThePool { call in
            try stageText { bigip_estate_transaction_preview(self.handle.pointer, call, $0, $1) }
        }
    }

    /// Reads the configured paths and identifies each live and idle cohort.
    /// It reads device evidence and does not send a change or admit a run.
    public func cohorts() async throws -> [ServingCohorts] {
        try await offThePool { call in
            try stageJSON { bigip_estate_transaction_cohorts(self.handle.pointer, call, $0, $1) }
        }
    }

    /// Binds one writer and its reviewed prior revision to this draft. Give the
    /// traffic group for a failover pair and `nil` for sync-only devices.
    /// A receiving peer can save its configuration during a subsequent stage
    /// execution. Supply `acceptReceivingSave` only when that effect is approved.
    /// Declaration performs no device I/O and sends no push.
    public func declareSyncGroup(
        writer: String, baseline: ConfigSyncBaseline, trafficGroup: String? = nil, acceptReceivingSave: Bool
    ) throws {
        guard !writer.utf8.contains(0), trafficGroup?.utf8.contains(0) != true else {
            throw BigipError.invalidArgument("ConfigSync writer and traffic group must not contain NUL")
        }
        let audit = try JSONEncoder().encode(baseline)
        let json = String(decoding: audit, as: UTF8.self)
        try attempt {
            bigip_estate_transaction_sync_group(handle.pointer, writer, json, trafficGroup, acceptReceivingSave, $0)
        }
    }

    /// Reads the current prior evidence of the declared ConfigSync peers. The
    /// native JSON is keyed by writer. An empty object means no groups were
    /// declared. This call does not send a push or admit a run.
    public func previewSyncGroups() async throws -> String {
        try await offThePool { call in
            try stageText { bigip_estate_transaction_sync_preview(self.handle.pointer, call, $0, $1) }
        }
    }

    /// Prepares the participants and stops before the durable decision. Native
    /// preparation can contact devices. An interrupted wait can leave a stage
    /// in the journal. Check the original ID before planning another change.
    public func prepare() async throws -> PreparedEstateStage {
        try await offThePool { call in
            let prepared = try make { bigip_estate_transaction_prepare(self.handle.pointer, call, $0, $1) }
            return PreparedEstateStage(handle: Handle(prepared, free: bigip_prepared_estate_free))
        }
    }
}

/// An estate stage ready for a decision. A native commit or stop consumes the
/// prepared state. Dropping this handle leaves the journal for recovery.
public final class PreparedEstateStage: Sendable {
    private let handle: Handle

    fileprivate init(handle: Handle) { self.handle = handle }

    /// The same ID as the draft. No device I/O.
    public var id: String { text(bigip_prepared_estate_id(handle.pointer)) ?? "" }

    /// Makes the decision durable and switches the participants. A cancelled
    /// wait can leave this operation running. Inspect the original stage ID and
    /// recover from its journal if the result is uncertain.
    public func commit() async throws -> [EstateStageOutcome] {
        try await offThePool { call in
            try stageJSON { bigip_prepared_estate_commit(self.handle.pointer, call, $0, $1) }
        }
    }

    /// Aborts before the durable decision. Cancellation can end the wait while
    /// the abort continues. Inspect the journal before retrying an operation.
    public func stop() async throws -> EstateStageStatus {
        try await offThePool { call in
            try stageJSON { bigip_prepared_estate_stop(self.handle.pointer, call, $0, $1) }
        }
    }
}

/// A snapshot of the durable stage record. `decided` records a commit decision.
/// Read `state` and the participant phases to check the resulting progress.
public struct EstateStageStatus: Decodable, Equatable, Sendable {
    public struct Participant: Decodable, Equatable, Sendable {
        public let name: String
        public let phase: String
    }

    public struct Failure: Decodable, Equatable, Sendable {
        public let name: String
        public let code: String
        public let message: String
    }

    public let id: String
    public let state: String
    public let epoch: UInt64
    public let decided: Bool
    public let participants: [Participant]
    public let firstFailure: Failure?
}

/// A participant result from the switch, in the order the switch ran.
public struct EstateStageOutcome: Decodable, Equatable, Sendable {
    public let name: String
    public let run: String
    public let committed: Bool
    public let attempt: String?
}

private func stageJSON<Value: Decodable>(
    _ body: (UnsafeMutablePointer<UnsafeMutablePointer<CChar>?>, UnsafeMutablePointer<OpaquePointer?>) -> bigip_result
) throws -> Value {
    let source = try stageText(body)
    let decoder = JSONDecoder()
    decoder.keyDecodingStrategy = .convertFromSnakeCase
    return try decoder.decode(Value.self, from: Data(source.utf8))
}

private func stageText(
    _ body: (UnsafeMutablePointer<UnsafeMutablePointer<CChar>?>, UnsafeMutablePointer<OpaquePointer?>) -> bigip_result
) throws -> String {
    var result: UnsafeMutablePointer<CChar>?
    try attempt { body(&result, $0) }
    guard let result else {
        throw BigipError.internal(
            ErrorDetail(
                code: "bigip.swift.no-stage-result", errorClass: "internal", message: "the estate call gave no result"))
    }
    defer { bigip_text_free(result) }
    return String(cString: result)
}
