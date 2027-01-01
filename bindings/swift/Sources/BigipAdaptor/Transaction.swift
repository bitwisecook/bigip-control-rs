// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipErrors
import BigipSecret
import BigipTransport
import CBigip

/// A change draft for one device.
///
/// Use one owner. A conflicting concurrent operation can fail with `bigip.transaction.busy`.
/// Dropping the draft before admission discards it. After admission, use ``run`` to get
/// the recorded handle. Dropping the draft after admission does not stop that run.
///
/// ## Check and admit a change
///
/// Edits and ``preview()`` are synchronous and do no device I/O. Await ``load()`` to read
/// the baseline. Await ``qualify()`` to check the proposal against current device evidence.
///
/// The in-memory pool example checks one planned change.
///
/// ```swift
/// try await tx.load()
/// let proposal = try tx.preview()
/// precondition(proposal.isReady && proposal.changes.count == 1 && tx.run == nil)
/// ```
///
/// Await ``submit()`` to get the admitted run. Await ``commit()`` to also get the outcome.
///
/// [Complete pool example](https://bitwisecook.github.io/bigip-control-rs/bindings/swift/docs/core-workflow.html#run-the-fixture)
/// · [Admission and evidence](https://bitwisecook.github.io/bigip-control-rs/docs/design/execution-timelines.html#admit-and-commit)
/// · [Preview](https://bitwisecook.github.io/bigip-control-rs/python-api/glossary.html#term-Preview)
public final class Transaction: Sendable {
    package let handle: Handle
    let device: Device

    init(handle: Handle, device: Device) {
        self.handle = handle
        self.device = device
    }

    /// The request ID. Save it before submission. This property is synchronous.
    public var requestID: String { text(bigip_transaction_request_id(handle.pointer)) ?? "" }

    /// Returns an owned run handle after admission, or `nil` if admission has not completed.
    /// This property is synchronous and does no device I/O. The handle can outlive the draft.
    public var run: Run? {
        var run: OpaquePointer?
        guard bigip_transaction_run(handle.pointer, &run), let run else { return nil }
        return Run(handle: Handle(run, free: bigip_run_free))
    }

    // Edits: sync, no I/O.

    /// Sets a field. The path names the field, such as `["members", "/Common/web1:80", "ratio"]`.
    public func set(_ key: Key, _ path: [String], to value: Value) throws(BigipError) {
        let arena = Arena()
        defer { withExtendedLifetime(arena) {} }
        var data = arena.data(value)
        let names = arena.strings(path)
        try device.withKey(key) { (c) throws(BigipError) in
            try attempt { bigip_transaction_set(handle.pointer, c, names, path.count, &data, $0) }
        }
    }

    /// Gives a field back its default.
    public func clear(_ key: Key, _ path: [String]) throws(BigipError) {
        let arena = Arena()
        defer { withExtendedLifetime(arena) {} }
        let names = arena.strings(path)
        try device.withKey(key) { (c) throws(BigipError) in
            try attempt { bigip_transaction_clear(handle.pointer, c, names, path.count, $0) }
        }
    }

    /// A value that another resource gives later. Qualify refuses until a later edit gives it.
    public func pending(_ key: Key, _ path: [String], source: String) throws(BigipError) {
        let arena = Arena()
        defer { withExtendedLifetime(arena) {} }
        let names = arena.strings(path)
        try device.withKey(key) { (c) throws(BigipError) in
            try attempt { bigip_transaction_pending(handle.pointer, c, names, path.count, source, $0) }
        }
    }

    /// Creates an object with these fields.
    public func add(_ key: Key, _ fields: [String: Value]) throws(BigipError) {
        let arena = Arena()
        defer { withExtendedLifetime(arena) {} }
        let list = arena.fields(fields.mapValues(Desired.value))
        let pointer = arena.buffer(list)
        try device.withKey(key) { (c) throws(BigipError) in
            try attempt { bigip_transaction_add(handle.pointer, c, pointer, list.count, $0) }
        }
    }

    /// Deletes an object.
    public func delete(_ key: Key) throws(BigipError) {
        try device.withKey(key) { (c) throws(BigipError) in
            try attempt { bigip_transaction_delete(handle.pointer, c, $0) }
        }
    }

    /// Sets how the change of an owner that traffic uses, a WAF policy or an access profile, goes
    /// into effect: `copy` or `in-place`. With `in-place` the store and the apply run before the
    /// switch, and `Preview.inPlace` lists the owner. Another mode throws `invalid`, and an
    /// activation for another kind is the blocker `bigip.activation.kind`. No I/O.
    public func activation(_ key: Key, _ mode: String) throws(BigipError) {
        try device.withKey(key) { (c) throws(BigipError) in
            try attempt { bigip_transaction_activation(handle.pointer, c, mode, $0) }
        }
    }

    /// Lets an edit of an original change the copy that a switch put in its place. Without it, such a
    /// change is the blocker `bigip.copy.superseded`. `load` gives the edits the names of the copy, and
    /// the preview has the warning `bigip.copy.followed`. No I/O.
    public func followCopies() throws(BigipError) {
        try attempt { bigip_transaction_follow_copies(handle.pointer, $0) }
    }

    /// Makes each managed field have its desired value. A managed field with no desired value
    /// is cleared, and a field that is not managed does not change. Nil `managed` manages
    /// exactly the fields given.
    public func converge(_ key: Key, _ fields: [String: Desired], managed: [String]? = nil)
        throws(BigipError)
    {
        let arena = Arena()
        defer { withExtendedLifetime(arena) {} }
        let list = arena.fields(fields)
        let pointer = arena.buffer(list)
        let names = managed.flatMap { arena.strings($0) }
        try device.withKey(key) { (c) throws(BigipError) in
            try attempt {
                bigip_transaction_converge(
                    handle.pointer, c, pointer, list.count, names, managed?.count ?? 0, $0)
            }
        }
    }

    /// Sets a field for a secret to a token. Only the driver gets the value, from the resolver
    /// of the providers, just before the send.
    public func secret(_ key: Key, _ path: [String], _ token: SecretToken) throws(BigipError) {
        let arena = Arena()
        defer { withExtendedLifetime(arena) {} }
        let names = arena.strings(path)
        var c = bigip_secret_token(
            secret: arena.cString(token.secret), source: arena.optionalCString(token.source),
            version: arena.optionalCString(token.version))
        try device.withKey(key) { (k) throws(BigipError) in
            try attempt { bigip_transaction_secret(handle.pointer, k, names, path.count, &c, $0) }
        }
    }

    /// Applies edits in order. It stops at the first edit that fails.
    public func edit(@EditBuilder _ edits: () -> [Edit]) throws(BigipError) {
        for edit in edits() {
            switch edit {
            case .set(let key, let path, let value): try set(key, path, to: value)
            case .clear(let key, let path): try clear(key, path)
            case .pending(let key, let path, let source): try pending(key, path, source: source)
            case .add(let key, let fields): try add(key, fields)
            case .delete(let key): try delete(key)
            case .converge(let key, let fields, let managed): try converge(key, fields, managed: managed)
            case .secret(let key, let path, let token): try secret(key, path, token)
            }
        }
    }

    /// Stored form of the preview, as JSON with no secret. No I/O.
    public func stored() throws(BigipError) -> String {
        var stored: UnsafeMutablePointer<CChar>?
        try attempt { bigip_transaction_stored(handle.pointer, &stored, $0) }
        defer { bigip_text_free(stored) }
        return stored.map { String(cString: $0) } ?? ""
    }

    /// Synchronously returns planned changes and blockers from the loaded baseline.
    /// It makes no device request and admits no run. Await ``load()`` to read the baseline first.
    ///
    /// [Preview one pool member change](https://bitwisecook.github.io/bigip-control-rs/bindings/swift/docs/core-workflow.html#preview-pool-ratio).
    public func preview() throws(BigipError) -> Preview {
        Preview(taking: try make { bigip_transaction_preview(handle.pointer, $0, $1) })
    }

    /// Every reason why the end result of the edits is not valid. No I/O.
    public func check() throws(BigipError) -> [BigipError] {
        let errors = try make { bigip_transaction_check(handle.pointer, $0, $1) }
        defer { bigip_errors_free(errors) }
        return (0..<bigip_errors_count(errors)).compactMap { index in
            bigip_errors_at(errors, index).map { BigipError(ErrorDetail(borrowing: $0)) }
        }
    }

    /// Accepts the steps that have no inverse, which `Preview.irreversible` lists. Without this,
    /// submit and commit refuse such a plan with `bigip.qualify.irreversible`. No I/O.
    public func acceptIrreversible() throws(BigipError) {
        try attempt { bigip_transaction_accept_irreversible(handle.pointer, $0) }
    }

    /// Refuses every step that has no inverse, also after an accept, with
    /// `bigip.call.irreversible`. No I/O.
    public func forbidIrreversible() throws(BigipError) {
        try attempt { bigip_transaction_forbid_irreversible(handle.pointer, $0) }
    }

    /// Accepts an ordered plan: a change that no single driver carries runs as ordered groups,
    /// each in its own native transaction, not as one switch. `Preview.groups` lists them.
    /// Without this, submit, commit and prepare refuse such a plan with `bigip.plan.ordered`.
    /// No I/O.
    public func acceptOrdered() throws(BigipError) {
        try attempt { bigip_transaction_accept_ordered(handle.pointer, $0) }
    }

    // I/O: async, off the cooperative pool. A cancellation of the task ends the wait, and
    // before the admission the request.

    /// Reads the baseline of each object that the edits name.
    public func load() async throws {
        let handle = self.handle
        try await offThePool { call in try attempt { bigip_transaction_load(handle.pointer, call, $0) } }
    }

    /// Runs AS3 comparison, then loads the baseline. AS3 can record state on the
    /// device during comparison. The account needs write permission.
    public func compare() async throws {
        let handle = self.handle
        try await offThePool { call in try attempt { bigip_transaction_compare(handle.pointer, call, $0) } }
    }

    /// Reads the scope of the proposal again. Checks the baseline, capabilities and route
    /// without writing to the device.
    public func qualify() async throws -> Preview {
        let handle = self.handle
        return try await offThePool { call in
            Preview(taking: try make { bigip_transaction_qualify(handle.pointer, call, $0, $1) })
        }
    }

    /// Checks the proposal and records the admitted run with the request ID.
    /// The call returns before driving the run to an outcome. Use ``Run/outcome()`` to do that.
    public func submit() async throws -> Run {
        let handle = self.handle
        return try await offThePool { call in
            Run(handle: Handle(
                try make { bigip_transaction_submit(handle.pointer, call, $0, $1) }, free: bigip_run_free))
        }
    }

    /// Submits, then drives the admitted run to an outcome.
    ///
    /// Task cancellation ends this wait with `CancellationError`. If cancellation takes
    /// effect before admission, the request ends. If admission completed, ``run`` returns its
    /// handle. Use ``Run/outcome()`` from a task that is still active to continue the run.
    ///
    /// [Cancel a wait and resume the same run](https://bitwisecook.github.io/bigip-control-rs/bindings/swift/docs/errors-and-recovery.html#cancel-the-wait-after-admission)
    /// · [Run the pool commit and inverse fixture](https://bitwisecook.github.io/bigip-control-rs/bindings/swift/docs/core-workflow.html#run-the-fixture).
    public func commit() async throws -> Outcome {
        let handle = self.handle
        return try await offThePool { call in
            Outcome(handle: Handle(
                try make { bigip_transaction_commit(handle.pointer, call, $0, $1) }, free: bigip_outcome_free))
        }
    }

    /// Locks, runs each step before the switch, and stops before it. The handle renews the
    /// locks until `Prepared.commit()`, `Prepared.stop()` or the hold limit.
    public func prepare() async throws -> Prepared {
        let handle = self.handle
        return try await offThePool { call in
            try Prepared(handle: Handle(
                try make { bigip_transaction_prepare(handle.pointer, call, $0, $1) }, free: bigip_prepared_free))
        }
    }

    /// Sets how long a prepared transaction waits for the program before it aborts. The
    /// library counts whole seconds, so a part of a second counts as one second. No I/O.
    public func setHoldLimit(_ limit: Duration) throws(BigipError) {
        let (seconds, attoseconds) = limit.components
        guard seconds >= 0, attoseconds >= 0 else {
            throw BigipError.argument("the hold limit is negative")
        }
        let whole = UInt64(seconds) + (attoseconds > 0 ? 1 : 0)
        try attempt { bigip_transaction_set_hold_limit(handle.pointer, whole, $0) }
    }
}

/// A transaction that ran each step before its switch and holds its locks. The handle renews
/// the locks until `commit()`, `stop()` or the hold limit. Commit or stop uses the handle up: a
/// second use gives `bigip.prepare.done`. Dropping it without a commit or a stop lets the locks
/// expire, and the hold limit then aborts the run.
public final class Prepared: Sendable {
    let handle: Handle
    /// The run. Its state is `prepared` until a commit or a stop.
    public let run: Run
    /// The qualified preview that the run prepared.
    public let preview: Preview

    init(handle: Handle) throws(BigipError) {
        var run: OpaquePointer?
        var preview: OpaquePointer?
        guard bigip_prepared_run(handle.pointer, &run), let run else {
            throw BigipError.internal(ErrorDetail(
                code: "bigip.swift.no-handle", errorClass: "internal",
                message: "the prepared transaction gave no run"))
        }
        let runHandle = Handle(run, free: bigip_run_free)
        guard bigip_prepared_preview(handle.pointer, &preview), let preview else {
            throw BigipError.internal(ErrorDetail(
                code: "bigip.swift.no-handle", errorClass: "internal",
                message: "the prepared transaction gave no preview"))
        }
        self.handle = handle
        self.run = Run(handle: runHandle)
        self.preview = Preview(taking: preview)
    }

    /// Sends the switch, then waits for the outcome. A cancellation ends the wait only.
    public func commit() async throws -> Outcome {
        let handle = self.handle
        return try await offThePool { call in
            Outcome(handle: Handle(
                try make { bigip_prepared_commit(handle.pointer, call, $0, $1) }, free: bigip_outcome_free))
        }
    }

    /// Aborts before the switch and gives up the locks.
    public func stop() async throws -> RunStatus {
        let handle = self.handle
        return try await offThePool { call in
            RunStatus(taking: try make { bigip_prepared_stop(handle.pointer, call, $0, $1) })
        }
    }
}
