// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipErrors
import BigipSecret
import BigipTransport
import CBigip

/// The status of a run, from the journal.
public struct RunStatus: Sendable, Hashable {
    public let id: String
    /// State, such as `admitted`, `committed`, `satisfied` or `in-doubt`.
    public let state: String
    public let attempts: UInt32
    /// Why the run did not commit or is in doubt, or what a revert did not find.
    public let cause: BigipError?

    init(borrowing status: OpaquePointer) {
        id = text(bigip_run_status_id(status)) ?? ""
        state = text(bigip_run_status_state(status)) ?? ""
        attempts = bigip_run_status_attempts(status)
        cause = bigip_run_status_cause(status).map { BigipError(ErrorDetail(borrowing: $0)) }
    }

    init(taking status: OpaquePointer) {
        defer { bigip_run_status_free(status) }
        self.init(borrowing: status)
    }
}

/// A durable run. Dropping it does not stop it.
public final class Run: Sendable {
    let handle: Handle

    init(handle: Handle) {
        self.handle = handle
    }

    /// Run ID. `Adaptor.run(_:)` finds it from another process.
    public var id: String { text(bigip_run_id(handle.pointer)) ?? "" }

    /// The status. It reads only the journal.
    public func status() async throws -> RunStatus {
        let handle = self.handle
        return try await offThePool { call in
            RunStatus(taking: try make { bigip_run_status_of(handle.pointer, call, $0, $1) })
        }
    }

    /// Continues the run until it has an outcome or is in doubt. A cancellation ends the wait only.
    public func outcome() async throws -> Outcome {
        let handle = self.handle
        return try await offThePool { call in
            Outcome(handle: Handle(
                try make { bigip_run_outcome(handle.pointer, call, $0, $1) }, free: bigip_outcome_free))
        }
    }

    /// Asks the core to stop the run at the next safe point.
    public func stop() async throws -> RunStatus {
        let handle = self.handle
        return try await offThePool { call in
            RunStatus(taking: try make { bigip_run_stop(handle.pointer, call, $0, $1) })
        }
    }
}

/// The outcome of a run.
public final class Outcome: Sendable {
    let handle: Handle

    init(handle: Handle) {
        self.handle = handle
    }

    /// True when the run committed. False when the device already had the values.
    public var committed: Bool { bigip_outcome_committed(handle.pointer) }

    /// Attempt that committed.
    public var attempt: String? { text(bigip_outcome_attempt(handle.pointer)) }

    /// The run of the outcome.
    public var run: Run? {
        var run: OpaquePointer?
        guard bigip_outcome_run(handle.pointer, &run), let run else { return nil }
        return Run(handle: Handle(run, free: bigip_run_free))
    }

    /// Accepts the steps of the revert that have no inverse. No I/O.
    public func acceptIrreversible() { bigip_outcome_accept_irreversible(handle.pointer) }

    /// Refuses every step of the revert that has no inverse, also after an accept. No I/O.
    public func forbidIrreversible() { bigip_outcome_forbid_irreversible(handle.pointer) }

    /// Accepts a revert that runs as ordered groups. No I/O.
    public func acceptOrdered() { bigip_outcome_accept_ordered(handle.pointer) }

    /// A new transaction that restores the values before the run, and its outcome.
    public func revert() async throws -> Outcome {
        let handle = self.handle
        return try await offThePool { call in
            Outcome(handle: Handle(
                try make { bigip_outcome_revert(handle.pointer, call, $0, $1) }, free: bigip_outcome_free))
        }
    }
}
