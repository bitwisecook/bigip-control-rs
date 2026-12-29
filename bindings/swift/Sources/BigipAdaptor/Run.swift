// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipErrors
import BigipSecret
import BigipTransport
import CBigip

/// An owned snapshot of the run's journal state. Read it again with ``Run/status()``
/// to see later attempts or an updated run state.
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

/// A handle to an admitted run.
///
/// ``id`` is synchronous and returns a Swift string that can outlive the handle.
/// Dropping the handle does not stop the admitted run. Save the ID and reopen the run
/// with ``Adaptor/run(_:)``. In a new process, configure the same persistent journal
/// and authority.
///
/// ## Read or continue a run
///
/// Await ``status()`` to read the journal. Await ``outcome()`` to continue the run or
/// read its recorded outcome. After a lost reply, keep the same run ID.
///
/// ```swift
/// let original = try await adaptor.run(runID)
/// let recorded = try await original.status()
/// let settled = try await original.outcome()
/// ```
///
/// [Complete lost-reply example](https://bitwisecook.github.io/bigip-control-rs/bindings/swift/docs/errors-and-recovery.html#rehearse-a-lost-reply)
/// · [Recovery sequence](https://bitwisecook.github.io/bigip-control-rs/docs/design/execution-timelines.html#recover-an-uncertain-result)
/// · [Journal](https://bitwisecook.github.io/bigip-control-rs/python-api/glossary.html#term-Journal)
public final class Run: Sendable {
    let handle: Handle

    init(handle: Handle) {
        self.handle = handle
    }

    /// The durable run ID. Reading this property does no device I/O.
    public var id: String { text(bigip_run_id(handle.pointer)) ?? "" }

    /// Await this call to read the recorded state, attempt count and cause from the journal.
    /// It makes no device request. The returned snapshot can outlive this handle.
    ///
    /// [Read the original run after a lost reply](https://bitwisecook.github.io/bigip-control-rs/bindings/swift/docs/errors-and-recovery.html#reopen-the-admitted-run).
    public func status() async throws -> RunStatus {
        let handle = self.handle
        return try await offThePool { call in
            RunStatus(taking: try make { bigip_run_status_of(handle.pointer, call, $0, $1) })
        }
    }

    /// Await the recorded outcome or continue this run. An unfinished run can contact the device.
    /// The run can remain in doubt. Task cancellation ends the wait. Resume from an active task.
    ///
    /// [Cancel and rejoin an outcome wait](https://bitwisecook.github.io/bigip-control-rs/bindings/swift/docs/errors-and-recovery.html#cancel-the-wait-after-admission)
    /// · [Run the lost-reply fixture](https://bitwisecook.github.io/bigip-control-rs/bindings/swift/docs/errors-and-recovery.html#rehearse-a-lost-reply).
    public func outcome() async throws -> Outcome {
        let handle = self.handle
        return try await offThePool { call in
            Outcome(handle: Handle(
                try make { bigip_run_outcome(handle.pointer, call, $0, $1) }, free: bigip_outcome_free))
        }
    }

    /// Requests a stop at a safe point. After a possible submission, the call can return
    /// the existing status for recovery.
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

    /// Returns an owned handle for the associated run, if present. This property is synchronous.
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

    /// Starts a separate checked inverse and waits for its outcome. Use the inverse
    /// outcome and a fresh observation to verify restoration.
    public func revert() async throws -> Outcome {
        let handle = self.handle
        return try await offThePool { call in
            Outcome(handle: Handle(
                try make { bigip_outcome_revert(handle.pointer, call, $0, $1) }, free: bigip_outcome_free))
        }
    }
}
