// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import BigipErrors
import CBigip
import Dispatch
import Foundation
import Synchronization

/// One wait of an async call. A cancellation before the start stops the call from starting.
final class Waiter<T: Sendable>: Sendable {
    private enum State {
        case idle
        case waiting(CheckedContinuation<T, any Error>)
        case cancelled
        case done
    }

    private let state = Mutex<State>(.idle)

    /// Keeps the continuation. False if the task was already cancelled: the call then does not start.
    func start(_ continuation: CheckedContinuation<T, any Error>) -> Bool {
        let cancelled = state.withLock { state -> Bool in
            if case .cancelled = state { return true }
            state = .waiting(continuation)
            return false
        }
        if cancelled { continuation.resume(throwing: CancellationError()) }
        return !cancelled
    }

    /// Gives the result to the waiter.
    func finish(_ result: Result<T, any Error>) {
        let continuation = state.withLock { state -> CheckedContinuation<T, any Error>? in
            guard case .waiting(let continuation) = state else { return nil }
            state = .done
            return continuation
        }
        continuation?.resume(with: result)
    }

    /// Stops a call that has not started. A call in progress ends through its `NativeCall`.
    func cancel() {
        state.withLock { state in
            if case .idle = state { state = .cancelled }
        }
    }
}

/// The C call of one wait: `bigip_call_cancel` ends the wait from any thread. The last
/// reference frees it, after the C function has returned.
final class NativeCall: @unchecked Sendable {
    // The library makes a call safe to share between threads.
    let pointer: OpaquePointer

    init(timeoutMilliseconds: UInt32) throws(BigipError) {
        guard let pointer = bigip_call_new(timeoutMilliseconds) else {
            throw BigipError.internal(ErrorDetail(
                code: "bigip.swift.no-handle", errorClass: "internal", message: "the library gave no call"))
        }
        self.pointer = pointer
    }

    func cancel() {
        bigip_call_cancel(pointer)
    }

    deinit {
        bigip_call_free(pointer)
    }
}

/// The error of a wait that the cancellation of its task ended is `CancellationError`, as the
/// usual cancellation of Swift. An admitted run continues, and `Transaction.run` has it.
func swiftError(_ error: any Error) -> any Error {
    if case BigipError.cancelled(let detail) = error, detail.code == "bigip.wait.cancelled" {
        return CancellationError()
    }
    return error
}

/// Size of the stack of a thread of a wait. The library uses more than the default of a thread.
let waitStackSize = 8 << 20

/// Runs a sync call of the C ABI on its own thread, never on the cooperative pool. The work
/// gets the C call of the wait. A cancellation of the task cancels the C call, so the wait
/// ends at once and throws `CancellationError`. Before the admission, the request ends, and
/// nothing is sent. After the admission, the run continues, and `Transaction.run` has it.
package func offThePool<T: Sendable>(
    timeoutMilliseconds: UInt32 = 0, _ work: @escaping @Sendable (OpaquePointer) throws -> T
) async throws -> T {
    let call = try NativeCall(timeoutMilliseconds: timeoutMilliseconds)
    return try await onWaitThread({ try work(call.pointer) }, onCancel: { call.cancel() })
}

/// Runs a native call that has its own deadline and no cancellation handle.
/// Cancellation prevents a queued call from starting. A running call finishes on its deadline.
package func offThePool<T: Sendable>(_ work: @escaping @Sendable () throws -> T) async throws -> T {
    try await onWaitThread(work, onCancel: {})
}

private func onWaitThread<T: Sendable>(
    _ work: @escaping @Sendable () throws -> T, onCancel: @escaping @Sendable () -> Void
) async throws -> T {
    let waiter = Waiter<T>()
    return try await withTaskCancellationHandler {
        try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<T, any Error>) in
            guard waiter.start(continuation) else { return }
            let thread = Thread {
                waiter.finish(Result { try work() }.mapError(swiftError))
            }
            thread.name = "bigip-swift-wait"
            thread.stackSize = waitStackSize
            thread.start()
        }
    } onCancel: {
        waiter.cancel()
        onCancel()
    }
}

/// A result that one thread sets and another takes.
private final class Slot<T: Sendable>: Sendable {
    private let value = Mutex<Result<T, any Error>?>(nil)

    func set(_ result: Result<T, any Error>) {
        value.withLock { $0 = result }
    }

    func take() -> Result<T, any Error> {
        value.withLock { $0.take() } ?? .failure(CancellationError())
    }
}

/// Runs a function of the program for a callback of the library. The thread of the library
/// waits; the function runs as a task on the global concurrent executor. The library calls a
/// callback only on a thread of a wait or of the library, never on the cooperative pool, so
/// this wait does not hold a thread of the pool.
package func callback<T: Sendable>(
    whileActive: (() -> Bool)? = nil, _ body: @escaping @Sendable () async throws -> T
) -> Result<T, any Error> {
    if whileActive?() == false { return .failure(CancellationError()) }
    let slot = Slot<T>()
    let done = DispatchSemaphore(value: 0)
    let task = Task.detached {
        do {
            try Task.checkCancellation()
            slot.set(.success(try await body()))
        } catch {
            slot.set(.failure(error))
        }
        done.signal()
    }
    if let whileActive {
        // Check the borrowed C answer only on its native thread. An uncooperative
        // resolver can finish later, but it no longer has a path to that answer.
        while whileActive() {
            if done.wait(timeout: .now() + .milliseconds(10)) == .success {
                return slot.take()
            }
        }
        task.cancel()
        return .failure(CancellationError())
    }
    done.wait()
    return slot.take()
}
