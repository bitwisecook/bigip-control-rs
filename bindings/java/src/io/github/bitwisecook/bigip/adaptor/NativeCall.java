// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.time.Duration;
import java.util.concurrent.CancellationException;
import java.util.concurrent.CompletionException;
import java.util.concurrent.ExecutionException;
import java.util.concurrent.Executor;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.concurrent.Future;
import java.util.concurrent.RejectedExecutionException;
import java.util.function.Consumer;
import java.util.function.LongFunction;
import io.github.bitwisecook.bigip.transport.Callbacks;

/**
 * The native call of one wait. A cancel ends the wait: work before the admission stops, and a
 * run that was admitted continues. The worker frees it when the native call returns.
 */
final class NativeCall {
    /** Completes a future on the thread that does the native call, for the blocking API. */
    static final Executor DIRECT = Runnable::run;

    /**
     * Platform threads for the native calls. A virtual thread in a native call stays on its carrier,
     * so each wait is in Java and each native call is on one of these threads.
     */
    private static final ExecutorService WORKERS = Executors.newCachedThreadPool(
        Thread.ofPlatform().daemon(true).name("bigip-native-", 0).factory());

    private long pointer;

    private NativeCall(long timeoutMillis) {
        pointer = timeoutMillis == 0 ? Native.callNew() : Native.callNewFor(timeoutMillis);
        if (pointer == 0) throw new IllegalStateException("The native library gave no call");
    }

    synchronized long pointer() {
        if (pointer == 0) throw new IllegalStateException("The call is freed");
        return pointer;
    }

    /** Ends the wait. It does nothing after the native call returns. */
    synchronized void cancel() {
        if (pointer != 0) Native.callCancel(pointer);
    }

    synchronized void free() {
        if (pointer != 0) Native.callFree(pointer);
        pointer = 0;
    }

    /**
     * Runs a native call on a worker thread, and completes the future on the executor. The work
     * gets the pointer of its call. When the future completes first, by a cancel, a timeout or a
     * value of the program, the call is cancelled.
     */
    static <T> BigipFuture<T> start(Executor completion, LongFunction<T> work) {
        return start(completion, work, value -> {});
    }

    /** Releases an owned result if cancellation or timeout won the race to complete the future. */
    static <T> BigipFuture<T> start(Executor completion, LongFunction<T> work, Consumer<T> discard) {
        return start(completion, work, discard, 0);
    }

    static <T> BigipFuture<T> start(Executor completion, LongFunction<T> work, Consumer<T> discard,
                                   int timeoutMilliseconds) {
        return start(completion, work, discard, new NativeCall(timeoutMilliseconds), true);
    }

    static UcsDownload startUcs(Executor completion, Duration timeout, LongFunction<EncryptedUcsReceipt> work) {
        if (timeout.isNegative() || timeout.compareTo(Duration.ofMillis(0xffff_ffffL)) > 0) {
            throw new IllegalArgumentException("The UCS timeout is outside the native millisecond range");
        }
        var call = new NativeCall(timeout.isZero() ? 0 : Math.max(1, timeout.toMillis()));
        return new UcsDownload(start(completion, work, value -> {}, call, false), call);
    }

    private static <T> BigipFuture<T> start(Executor completion, LongFunction<T> work, Consumer<T> discard,
                                           NativeCall call, boolean cancelOnCompletion) {
        var future = new BigipFuture<T>(completion);
        if (cancelOnCompletion) future.whenComplete((value, failure) -> call.cancel());
        WORKERS.execute(() -> {
            T value = null;
            Throwable failure = null;
            var cause = Callbacks.enter();
            try {
                value = work.apply(call.pointer());
            } catch (Throwable thrown) {
                failure = thrown;
            } finally {
                call.free();
                failure = Callbacks.leave(cause, failure);
            }
            final T result = value;
            final Throwable error = failure;
            Runnable settle = () -> {
                if (error != null) future.completeExceptionally(error);
                else if (!future.complete(result)) discard.accept(result);
            };
            try {
                completion.execute(settle);
            } catch (RejectedExecutionException closed) {
                settle.run();
            }
        });
        return future;
    }

    /**
     * Waits with {@code get}, so a virtual thread parks. It removes the {@link ExecutionException}.
     * An interrupt cancels the call, keeps the interrupt flag and throws {@link CancellationException}.
     */
    static <T> T await(Future<T> future) {
        return await(future, "The wait stopped. A run that was admitted continues: Transaction.run() gives it."
            + " A request without a run stopped before the admission");
    }

    /** Waits, and gives the exception of an interrupt this message. */
    static <T> T await(Future<T> future, String interruption) {
        try {
            return future.get();
        } catch (InterruptedException interrupted) {
            future.cancel(false);
            Thread.currentThread().interrupt();
            var stopped = new CancellationException(interruption);
            stopped.initCause(interrupted);
            throw stopped;
        } catch (ExecutionException failed) {
            var cause = failed.getCause();
            if (cause instanceof RuntimeException unchecked) throw unchecked;
            if (cause instanceof Error error) throw error;
            throw new CompletionException(cause);
        }
    }
}
