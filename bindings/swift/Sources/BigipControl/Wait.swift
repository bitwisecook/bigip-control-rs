// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import Dispatch
import Foundation
import Synchronization

/// One wait of an async call. The first of the result and the cancellation resumes it.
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

    /// Gives the result to the waiter. After a cancellation, the result is dropped and freed.
    func finish(_ result: Result<T, any Error>) {
        let continuation = state.withLock { state -> CheckedContinuation<T, any Error>? in
            guard case .waiting(let continuation) = state else { return nil }
            state = .done
            return continuation
        }
        continuation?.resume(with: result)
    }

    /// Ends the wait with `CancellationError`. The call continues on its thread.
    func cancel() {
        let continuation = state.withLock { state -> CheckedContinuation<T, any Error>? in
            switch state {
            case .waiting(let continuation):
                state = .cancelled
                return continuation
            case .idle:
                state = .cancelled
                return nil
            case .cancelled, .done:
                return nil
            }
        }
        continuation?.resume(throwing: CancellationError())
    }
}

/// Size of the stack of a thread of a wait. The library uses more than the default of a thread.
let waitStackSize = 8 << 20

/// Runs a sync call of the C ABI on its own thread, never on the cooperative pool. A
/// cancellation of the task ends the wait at once and throws `CancellationError`. The call
/// continues on its thread: an admitted run continues, and `Transaction.run` has it.
func offThePool<T: Sendable>(_ work: @escaping @Sendable () throws -> T) async throws -> T {
    let waiter = Waiter<T>()
    return try await withTaskCancellationHandler {
        try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<T, any Error>) in
            guard waiter.start(continuation) else { return }
            let thread = Thread {
                waiter.finish(Result { try work() })
            }
            thread.name = "bigip-swift-wait"
            thread.stackSize = waitStackSize
            thread.start()
        }
    } onCancel: {
        waiter.cancel()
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
func callback<T: Sendable>(_ body: @escaping @Sendable () async throws -> T) -> Result<T, any Error> {
    let slot = Slot<T>()
    let done = DispatchSemaphore(value: 0)
    Task.detached {
        do {
            slot.set(.success(try await body()))
        } catch {
            slot.set(.failure(error))
        }
        done.signal()
    }
    done.wait()
    return slot.take()
}
