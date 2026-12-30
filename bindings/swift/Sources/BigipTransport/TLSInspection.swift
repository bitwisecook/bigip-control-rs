// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipErrors
import CBigip
import Dispatch
import Foundation
import Synchronization

extension TLSHandshake {
    /// An actual endpoint of the verified socket.
    public struct SocketAddress: Sendable, Hashable {
        public let ip: String
        public let port: UInt16
        /// An IPv6 interface scope ID, or zero. Supply the BIG-IP route domain independently.
        public let scopeID: UInt32

        fileprivate init(_ address: bigip_tls_socket_endpoint) throws(BigipError) {
            guard let ip = text(address.ip), address.port != 0 else { throw TLSHandshake.missingEvidence() }
            self.ip = ip
            port = address.port
            scopeID = address.scope_id
        }
    }

    /// A verified socket available for the lifetime of the inspection closure.
    ///
    /// Socket operations run on its owning native thread. Await each operation
    /// before starting another. The owned evidence can outlive the socket.
    public struct Connection: Sendable {
        public let handshake: Observation
        public let local: SocketAddress
        public let peer: SocketAddress
        fileprivate let enqueue: @Sendable (TLSRequest) -> Void

        /// The positive remaining time, rounded down to whole milliseconds.
        public func remaining() async throws -> Duration {
            let milliseconds = try await perform(remainingMilliseconds)
            return .seconds(Int64(milliseconds / 1000)) + .milliseconds(Int64(milliseconds % 1000))
        }

        /// Read up to 65536 bytes within the original deadline. Empty data indicates end of stream.
        public func read(upTo capacity: Int) async throws -> Data {
            try validTLSSize(capacity)
            return try await perform { token in
                var bytes = Data(count: capacity)
                let count = try bytes.withUnsafeMutableBytes { buffer in
                    var count = 0
                    try attempt {
                        bigip_tls_inspection_read(token, buffer.bindMemory(to: UInt8.self).baseAddress,
                                                  buffer.count, &count, $0)
                    }
                    return count
                }
                bytes.count = count
                return bytes
            }
        }

        /// Write 1 through 65536 bytes once. The count may be short.
        ///
        /// On write failure, some data may already have reached the peer.
        public func write(_ data: Data) async throws -> Int {
            try validTLSSize(data.count)
            return try await perform { token in
                try data.withUnsafeBytes { buffer in
                    var count = 0
                    let bytes = bigip_bytes(data: buffer.bindMemory(to: UInt8.self).baseAddress, length: buffer.count)
                    try attempt { bigip_tls_inspection_write(token, bytes, &count, $0) }
                    return count
                }
            }
        }

        /// Flush TLS output within the original deadline.
        public func flush() async throws {
            try await perform { token in try attempt { bigip_tls_inspection_flush(token, $0) } }
        }

        package func setServingAttribution(member: String?, selectorDigest: String?) async throws {
            guard member?.utf8.contains(0) != true, selectorDigest?.utf8.contains(0) != true else {
                throw BigipError.argument("TLS serving attribution cannot contain NUL")
            }
            try await perform { token in
                let arena = Arena()
                let member = member.map { arena.cString($0) }
                let digest = selectorDigest.map { arena.cString($0) }
                try withExtendedLifetime(arena) {
                    try attempt { bigip_tls_serving_set_attribution(token, member, digest, $0) }
                }
            }
        }

        private func perform<Value: Sendable>(
            _ operation: @escaping @Sendable (UInt64) throws -> Value
        ) async throws -> Value {
            try Task.checkCancellation()
            return try await withCheckedThrowingContinuation { continuation in
                enqueue(TLSRequest(execute: { token in
                    let result = Result { try operation(token) }
                    return { continuation.resume(with: result) }
                }, reject: { continuation.resume(throwing: $0) }))
            }
        }
    }

    /// The owned handshake evidence and the result of the inspection closure.
    public struct Inspection<Value: Sendable>: Sendable {
        public let handshake: Observation
        public let result: Value
    }

    /// Verify one connection and invoke the closure while its socket is still open.
    ///
    /// The timeout covers both handshake and inspection. Use the connection's
    /// remaining budget for external lookups. Certificate refusal skips the closure.
    /// The socket closes before this method returns, and the closure's errors
    /// propagate unchanged. Task cancellation ends an active inspection after any
    /// current socket operation. A handshake already in progress uses its own deadline.
    public static func inspect<Value: Sendable>(
        _ endpoint: String, verificationName: String, sni: SNI, caPEM: Data, timeout: Duration,
        _ inspect: @escaping @Sendable (Connection) async throws -> Value
    ) async throws -> Inspection<Value> {
        let milliseconds = try validatedTimeout(endpoint, verificationName: verificationName, timeout: timeout)
        let (handshake, result) = try await inspectUsing(inspect) { callback, context in
            let handle = try caPEM.withUnsafeBytes { buffer in
                Result { () throws(BigipError) in
                    let roots = bigip_bytes(data: buffer.bindMemory(to: UInt8.self).baseAddress, length: buffer.count)
                    return try make {
                        bigip_tls_inspect_handshake(endpoint, verificationName, sni.native, roots,
                                                   milliseconds, callback, context, $0, $1)
                    }
                }
            }.get()
            defer { bigip_tls_handshake_free(handle) }
            var summary = bigip_tls_handshake_summary()
            guard bigip_tls_handshake_get_summary(handle, &summary) else { throw missingEvidence() }
            return try copy(summary, sni: sni)
        }
        return Inspection(handshake: handshake, result: result)
    }

    /// The C entry point owns the socket. Read and free its result inside the native closure.
    package static func inspectUsing<Value: Sendable, Output: Sendable>(
        _ inspect: @escaping @Sendable (Connection) async throws -> Value,
        native: @escaping @Sendable (bigip_tls_inspect_function, UnsafeMutableRawPointer) throws -> Output
    ) async throws -> (Output, Value) {
        let scope = InspectionScope(inspect)
        return try await withTaskCancellationHandler {
            try await offThePool { try scope.run(native) }
        } onCancel: {
            scope.cancel()
        }
    }
}

private func validTLSSize(_ size: Int) throws(BigipError) {
    guard (1...65_536).contains(size) else {
        throw .argument("the TLS inspection I/O size must be from 1 through 65536 bytes")
    }
}

private func remainingMilliseconds(_ token: UInt64) throws(BigipError) -> UInt64 {
    var milliseconds: UInt64 = 0
    try attempt { bigip_tls_inspection_remaining_ms(token, &milliseconds, $0) }
    return milliseconds
}

private struct TLSRequest: Sendable {
    /// Complete only after the native thread clears its active operation.
    let execute: @Sendable (UInt64) -> (@Sendable () -> Void)
    let reject: @Sendable (any Error) -> Void
}

/// A non-generic trampoline for the synchronous C callback.
private final class InspectionCallback {
    let inspect: (UInt64, bigip_tls_inspection_summary) -> Bool

    init(_ inspect: @escaping (UInt64, bigip_tls_inspection_summary) -> Bool) {
        self.inspect = inspect
    }
}

private final class InspectionScope<Value: Sendable>: Sendable {
    private struct State: Sendable {
        var pending: TLSRequest?
        var executing = false
        var outcome: Result<Value, any Error>?
    }

    private let body: @Sendable (TLSHandshake.Connection) async throws -> Value
    private let state = Mutex(State())
    private let changed = DispatchSemaphore(value: 0)

    init(_ body: @escaping @Sendable (TLSHandshake.Connection) async throws -> Value) {
        self.body = body
    }

    func cancel() { finish(.failure(CancellationError())) }

    private func finish(_ outcome: Result<Value, any Error>, expired: Bool = false) {
        let pending = state.withLock { state -> TLSRequest? in
            if let previous = state.outcome {
                // A deadline observed on the socket withholds a concurrent
                // success, but does not replace an earlier callback error.
                guard expired, case .success = previous else { return nil }
            }
            state.outcome = outcome
            return state.pending.take()
        }
        if let pending {
            switch outcome {
            case .success: pending.reject(BigipError.argument("the TLS inspection is inactive"))
            case .failure(let error): pending.reject(error)
            }
        }
        changed.signal()
    }

    private func enqueue(_ request: TLSRequest) {
        let refusal = state.withLock { state -> BigipError? in
            guard state.outcome == nil else { return .argument("the TLS inspection is inactive") }
            guard state.pending == nil, !state.executing else {
                return .argument("the TLS inspection already has an operation in progress")
            }
            state.pending = request
            return nil
        }
        if let refusal { request.reject(refusal) } else { changed.signal() }
    }

    private func inspect(_ token: UInt64, _ raw: bigip_tls_inspection_summary) -> Bool {
        guard state.withLock({ $0.outcome == nil }) else { return false }
        let connection: TLSHandshake.Connection
        do {
            let sni: TLSHandshake.SNI
            switch raw.handshake.sni {
            case BIGIP_TLS_SNI_SEND.rawValue: sni = .send
            case BIGIP_TLS_SNI_OMIT.rawValue: sni = .omit
            default: throw TLSHandshake.missingEvidence()
            }
            connection = try TLSHandshake.Connection(handshake: TLSHandshake.copy(raw.handshake, sni: sni),
                                                     local: .init(raw.local), peer: .init(raw.peer), enqueue: enqueue)
        } catch {
            finish(.failure(error))
            return false
        }
        let task = Task.detached { [self] in
            do {
                try Task.checkCancellation()
                finish(.success(try await body(connection)))
            } catch {
                finish(.failure(error))
            }
        }
        defer { task.cancel() }

        // Only the thread on which the C ABI issued the token uses it.
        while true {
            switch state.withLock({ $0.outcome }) {
            case .success?: return true
            case .failure?: return false
            case nil: break
            }
            do {
                let milliseconds = min(try remainingMilliseconds(token), 3_600_000)
                _ = changed.wait(timeout: .now() + .milliseconds(Int(milliseconds)))
            } catch {
                finish(.failure(error), expired: true)
                return false
            }
            let request = state.withLock { state -> TLSRequest? in
                guard state.outcome == nil, let pending = state.pending.take() else { return nil }
                state.executing = true
                return pending
            }
            if let request {
                let complete = request.execute(token)
                state.withLock { $0.executing = false }
                complete()
            }
        }
    }

    func run<Output>(
        _ native: (bigip_tls_inspect_function, UnsafeMutableRawPointer) throws -> Output
    ) throws -> (Output, Value) {
        if case .failure(let error)? = state.withLock({ $0.outcome }) { throw error }
        let callback = InspectionCallback { token, summary in self.inspect(token, summary) }
        let result = Result {
            try withExtendedLifetime(callback) {
                try native({ context, token, input in
                    guard let context, let input else { return false }
                    return Unmanaged<InspectionCallback>.fromOpaque(context).takeUnretainedValue()
                        .inspect(token, input.pointee)
                }, Unmanaged.passUnretained(callback).toOpaque())
            }
        }
        let outcome = state.withLock { $0.outcome }
        let output = try result.mapError { error -> any Error in
            if case .failure(let original)? = outcome { return original }
            return error
        }.get()
        guard let outcome else { throw TLSHandshake.missingEvidence() }
        return try (output, outcome.get())
    }
}
