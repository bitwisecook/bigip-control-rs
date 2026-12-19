// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import CBigip

/// A handle of the library. The library makes each handle safe to share between threads.
final class Handle: @unchecked Sendable {
    let pointer: OpaquePointer
    private let free: (OpaquePointer) -> Void

    init(_ pointer: OpaquePointer, free: @escaping (OpaquePointer) -> Void) {
        self.pointer = pointer
        self.free = free
    }

    deinit {
        free(pointer)
    }
}

/// An open adaptor. Close it by dropping the last reference.
public final class Adaptor: Sendable {
    let handle: Handle

    private init(handle: Handle) {
        self.handle = handle
    }

    /// Opens an adaptor for the profiles, keyed by authority.
    public static func open(profiles: [String: Profile], providers: Providers = .inMemory)
        async throws -> Adaptor
    {
        try await offThePool { call in
            let profileHandle = Handle(bigip_profiles_new(), free: bigip_profiles_free)
            for authority in profiles.keys.sorted() {
                let profile = profiles[authority]!
                if case .archive(let name, let content) = profile.source {
                    try content.withUnsafeBufferPointer { buffer throws(BigipError) in
                        let bytes = bigip_bytes(data: buffer.baseAddress, length: buffer.count)
                        try attempt { bigip_profiles_add_archive(profileHandle.pointer, authority, name, bytes, $0) }
                    }
                } else {
                    let c = try cProfile(profile, authority: authority)
                    try withExtendedLifetime(c) { () throws(BigipError) in
                        try attempt { bigip_profiles_add(profileHandle.pointer, authority, c.pointer, $0) }
                    }
                }
            }
            let providerHandle: Handle
            if let directory = providers.directory {
                providerHandle = Handle(
                    try make { bigip_providers_journal(directory, $0, $1) }, free: bigip_providers_free)
            } else {
                providerHandle = Handle(bigip_providers_in_memory(), free: bigip_providers_free)
            }
            if let resolver = providers.resolver {
                let c = try cResolver(resolver)
                defer { bigip_secret_resolver_free(c) }
                guard bigip_providers_set_secrets(providerHandle.pointer, c) else {
                    throw BigipError.argument("the providers refused the resolver")
                }
            }
            let adaptor = try make { bigip_adaptor_open(profileHandle.pointer, providerHandle.pointer, call, $0, $1) }
            return Adaptor(handle: Handle(adaptor, free: bigip_adaptor_free))
        }
    }

    /// The device of an authority. No I/O.
    public func device(_ authority: String) throws(BigipError) -> Device {
        let device = try make { bigip_adaptor_device(handle.pointer, authority, $0, $1) }
        return Device(handle: Handle(device, free: bigip_device_free))
    }

    /// Finds a run by its ID, from this or another process.
    public func run(_ id: String) async throws -> Run {
        let handle = self.handle
        return try await offThePool { call in
            Run(handle: Handle(try make { bigip_adaptor_run(handle.pointer, id, call, $0, $1) }, free: bigip_run_free))
        }
    }

    /// Continues each run of the journal that has no final outcome.
    public func recover() async throws -> [RunStatus] {
        let handle = self.handle
        return try await offThePool { call in
            let statuses = try make { bigip_adaptor_recover(handle.pointer, call, $0, $1) }
            defer { bigip_run_statuses_free(statuses) }
            return (0..<bigip_run_statuses_count(statuses)).compactMap { index in
                bigip_run_statuses_at(statuses, index).map { RunStatus(borrowing: $0) }
            }
        }
    }
}

/// The C value of a profile that is not an archive. An ordered profile holds only REST and
/// tmsh profiles.
private func cProfile(_ profile: Profile, authority: String) throws(BigipError) -> Handle {
    switch profile.source {
    case .fixture(let device):
        return Handle(try make { bigip_profile_fixture(device.handle, $0, $1) }, free: bigip_profile_free)
    case .tmsh(let device):
        return Handle(try make { bigip_profile_fixture_tmsh(device.handle, $0, $1) }, free: bigip_profile_free)
    case .rest(let driver):
        let c = try cDriver(driver)
        defer { bigip_rest_driver_free(c) }
        return Handle(try make { bigip_profile_driver(c, $0, $1) }, free: bigip_profile_free)
    case .ordered(let parts):
        let handles = try parts.map { (part) throws(BigipError) -> Handle in
            switch part.source {
            case .archive, .ordered:
                throw BigipError.invalid(ErrorDetail(
                    code: "bigip.profile.drivers", errorClass: "invalid",
                    message: "an ordered profile of \(authority) holds only REST and tmsh profiles"))
            default:
                return try cProfile(part, authority: authority)
            }
        }
        let pointers: [OpaquePointer?] = handles.map(\.pointer)
        let ordered = try withExtendedLifetime(handles) { () throws(BigipError) in
            try pointers.withUnsafeBufferPointer { buffer throws(BigipError) in
                try make { bigip_profile_ordered(buffer.baseAddress, buffer.count, $0, $1) }
            }
        }
        return Handle(ordered, free: bigip_profile_free)
    case .archive:
        throw BigipError.argument("an archive profile has no C profile value")
    }
}

/// A device of an adaptor.
public final class Device: Sendable {
    let handle: Handle

    init(handle: Handle) {
        self.handle = handle
    }

    public var authority: String { text(bigip_device_authority(handle.pointer)) ?? "" }

    /// The key of an object of a catalogue kind, such as `ltm/pool`. No I/O.
    public func key(kind: String, path: String) throws(BigipError) -> Key {
        let key = try make { bigip_device_key(handle.pointer, kind, path, $0, $1) }
        defer { bigip_key_free(key) }
        return Key(borrowing: key)
    }

    /// Calls a function with the C handle of a key. No I/O.
    func withKey<R>(_ key: Key, _ body: (OpaquePointer) throws(BigipError) -> R) throws(BigipError) -> R {
        let c = try make { bigip_device_key(handle.pointer, key.kind, key.name, $0, $1) }
        defer { bigip_key_free(c) }
        return try body(c)
    }

    /// Loads objects into a view: every object of a kind, or the keys, or both, and each
    /// object that a link path reaches.
    /// - Parameter whole: The account sees every partition, so a missing object is absent.
    public func load(kind: String? = nil, keys: [Key] = [], follow: [String] = [], whole: Bool = false)
        async throws -> View
    {
        let handle = self.handle
        let keyHandles = try keys.map { key throws(BigipError) in
            Handle(try make { bigip_device_key(handle.pointer, key.kind, key.name, $0, $1) }, free: bigip_key_free)
        }
        return try await offThePool { call in
            let arena = Arena()
            defer { withExtendedLifetime(arena) {} }
            var options = bigip_load_options()
            options.kind = arena.optionalCString(kind)
            options.keys = arena.buffer(keyHandles.map { Optional($0.pointer) })
            options.key_count = keyHandles.count
            options.follow = arena.strings(follow)
            options.follow_count = follow.count
            options.whole = whole
            options.call = call
            let view = try withExtendedLifetime((arena, keyHandles)) { () throws(BigipError) in
                try make { bigip_device_load(handle.pointer, &options, $0, $1) }
            }
            return View(taking: view)
        }
    }

    /// A transaction on the device. No I/O. With an owner, it changes objects for that owner,
    /// and a claim of another owner is a blocker. Without one, it changes only objects that have
    /// no claim.
    public func transaction(requestID: String? = nil, owner: String? = nil) throws(BigipError) -> Transaction {
        let tx = Handle(
            try make { bigip_device_transaction(handle.pointer, requestID, $0, $1) }, free: bigip_transaction_free)
        if let owner {
            try attempt { bigip_transaction_set_owner(tx.pointer, owner, $0) }
        }
        return Transaction(handle: tx, device: self)
    }

    /// A transaction from the stored form of a preview. Qualify reads again. No I/O.
    public func restore(_ stored: String) throws(BigipError) -> Transaction {
        let tx = try make { bigip_device_restore(handle.pointer, stored, $0, $1) }
        return Transaction(handle: Handle(tx, free: bigip_transaction_free), device: self)
    }

    /// Records an ownership claim of each object in the journal, with no change to its fields.
    /// With `expected`, each object must be as that view read it: otherwise `bigip.adopt.changed`.
    /// All claims are written, or none.
    /// - Parameter managed: The managed fields. None is the full object.
    public func adopt(
        _ keys: [Key], owner: String, managed: [String] = [], actor: String, approval: String,
        expected: View? = nil
    ) async throws -> [Claim] {
        try await ownership(keys, owner: owner, managed: managed, actor: actor, approval: approval,
                            expected: expected) { device, keys, count, adoption, out, error in
            bigip_device_adopt(device, keys, count, adoption, out, error)
        }
    }

    /// The ownership claim of each key, or nil. It reads the journal only.
    public func claims(_ keys: [Key]) async throws -> [Claim?] {
        let handle = self.handle
        let keyHandles = try keyHandles(keys)
        return try await offThePool { _ in
            let arena = Arena()
            let claims = try withExtendedLifetime((arena, keyHandles)) { () throws(BigipError) in
                try make {
                    bigip_device_claims(
                        handle.pointer, arena.buffer(keyHandles.map { Optional($0.pointer) }), keyHandles.count, $0, $1)
                }
            }
            return Claim.taking(claims)
        }
    }

    /// Ends the claims of an owner, and leaves the objects in place. Gives the claims that
    /// ended. An object without a claim gives `bigip.ownership.none`.
    public func relinquish(_ keys: [Key], owner: String, actor: String, approval: String) async throws -> [Claim] {
        try await ownership(keys, owner: owner, managed: [], actor: actor, approval: approval,
                            expected: nil) { device, keys, count, adoption, out, error in
            bigip_device_relinquish(device, keys, count, adoption, out, error)
        }
    }

    private func keyHandles(_ keys: [Key]) throws(BigipError) -> [Handle] {
        let handle = self.handle
        return try keys.map { key throws(BigipError) in
            Handle(try make { bigip_device_key(handle.pointer, key.kind, key.name, $0, $1) }, free: bigip_key_free)
        }
    }

    private func ownership(
        _ keys: [Key], owner: String, managed: [String], actor: String, approval: String, expected: View?,
        _ work: @escaping @Sendable (
            OpaquePointer, UnsafePointer<OpaquePointer?>?, Int, UnsafePointer<bigip_adoption>,
            UnsafeMutablePointer<OpaquePointer?>, UnsafeMutablePointer<OpaquePointer?>
        ) -> bigip_result
    ) async throws -> [Claim] {
        let handle = self.handle
        let keyHandles = try keyHandles(keys)
        let view = expected?.native.handle
        return try await offThePool { call in
            let arena = Arena()
            var adoption = bigip_adoption()
            adoption.owner = arena.cString(owner)
            adoption.managed = arena.strings(managed)
            adoption.managed_count = managed.count
            adoption.actor = arena.cString(actor)
            adoption.approval = arena.cString(approval)
            adoption.expected = view?.pointer
            adoption.call = call
            let keys = arena.buffer(keyHandles.map { Optional($0.pointer) })
            let claims = try withExtendedLifetime((arena, keyHandles, view)) { () throws(BigipError) in
                try make { work(handle.pointer, keys, keyHandles.count, &adoption, $0, $1) }
            }
            return Claim.taking(claims).compactMap { $0 }
        }
    }
}

/// One edit of a transaction, for `Transaction.edit { }`.
public enum Edit: Sendable {
    case set(Key, [String], Value)
    case clear(Key, [String])
    case pending(Key, [String], source: String)
    case add(Key, [String: Value])
    case delete(Key)
    case converge(Key, [String: Desired], managed: [String]? = nil)
    case secret(Key, [String], SecretToken)
}

/// Collects edits.
@resultBuilder
public enum EditBuilder {
    public static func buildExpression(_ edit: Edit) -> [Edit] { [edit] }
    public static func buildBlock(_ parts: [Edit]...) -> [Edit] { parts.flatMap { $0 } }
    public static func buildOptional(_ part: [Edit]?) -> [Edit] { part ?? [] }
    public static func buildEither(first part: [Edit]) -> [Edit] { part }
    public static func buildEither(second part: [Edit]) -> [Edit] { part }
    public static func buildArray(_ parts: [[Edit]]) -> [Edit] { parts.flatMap { $0 } }
}

/// A transaction: a draft bound to a device and its journal. It has one owner: a second
/// concurrent user gets `bigip.transaction.busy`. Dropping it before a submit discards the
/// draft; a submitted run continues.
public final class Transaction: Sendable {
    let handle: Handle
    let device: Device

    init(handle: Handle, device: Device) {
        self.handle = handle
        self.device = device
    }

    public var requestID: String { text(bigip_transaction_request_id(handle.pointer)) ?? "" }

    /// The run, from admission. Nil before it. No I/O.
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

    /// The pure preview. No I/O.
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

    /// Reads the footprint again and checks it. No effect.
    public func qualify() async throws -> Preview {
        let handle = self.handle
        return try await offThePool { call in
            Preview(taking: try make { bigip_transaction_qualify(handle.pointer, call, $0, $1) })
        }
    }

    /// Qualifies, admits with the request ID, and gives the run without a wait.
    public func submit() async throws -> Run {
        let handle = self.handle
        return try await offThePool { call in
            Run(handle: Handle(
                try make { bigip_transaction_submit(handle.pointer, call, $0, $1) }, free: bigip_run_free))
        }
    }

    /// Submits, then waits for the outcome. A cancellation ends the wait with
    /// `CancellationError`. Before the admission, it ends the request, and `run` stays nil.
    /// After the admission, the run continues, and `run` has it.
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

/// The status of a run, from the journal.
public struct RunStatus: Sendable, Hashable {
    public let id: String
    /// State, such as `admitted`, `committed`, `satisfied` or `in-doubt`.
    public let state: String
    public let attempts: UInt32

    init(borrowing status: OpaquePointer) {
        id = text(bigip_run_status_id(status)) ?? ""
        state = text(bigip_run_status_state(status)) ?? ""
        attempts = bigip_run_status_attempts(status)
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
