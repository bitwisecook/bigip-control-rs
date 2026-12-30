// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.time.Duration;
import java.util.Objects;
import java.util.concurrent.CompletableFuture;
import java.util.function.Consumer;

/** Runs one raw request of a driver. Only the packages of this binding use it. */
public final class RawRequest {
    private RawRequest() {}

    /**
     * Native work of one request.
     *
     * @param <T> type of the result
     */
    @FunctionalInterface
    public interface Work<T> {
        /**
         * Does the native call.
         *
         * @param providers native providers
         * @param call native call, which an interrupt of the program cancels
         * @return the result
         */
        T run(long providers, long call);
    }

    /**
     * Runs the work on a thread of the binding, and waits for it.
     *
     * @param <T> type of the result
     * @param providers secrets and credentials. The request uses no journal
     * @param work native work
     * @return the result
     */
    public static <T> T run(Providers providers, Work<T> work) {
        return NativeCall.await(start(providers, work),
            "The wait stopped. If the request is a change that was sent, it can still occur");
    }

    /**
     * Starts one request. Cancelling the returned future cancels the native wait.
     *
     * @param <T> result type
     * @param providers secrets and credentials
     * @param work native work
     * @return the request completion
     */
    public static <T> CompletableFuture<T> start(Providers providers, Work<T> work) {
        return start(providers, work, value -> {});
    }

    /**
     * Starts a request with an owned result.
     * @param <T> result type
     * @param providers secrets and credentials
     * @param work native work
     * @param discard releases a result when cancellation wins the race
     * @return the request completion
     */
    public static <T> CompletableFuture<T> start(Providers providers, Work<T> work, Consumer<T> discard) {
        return start(providers, 0, work, discard);
    }

    /**
     * Starts one cancellable request with a native deadline.
     * @param <T> result type
     * @param providers secrets and credentials
     * @param timeout positive limit, rounded down to milliseconds
     * @param work native work
     * @return the request completion
     */
    public static <T> CompletableFuture<T> start(Providers providers, Duration timeout, Work<T> work) {
        Objects.requireNonNull(timeout, "timeout");
        long count;
        try {
            count = timeout.toMillis();
        } catch (ArithmeticException overflow) {
            throw new IllegalArgumentException("The timeout exceeds the millisecond range", overflow);
        }
        if (count < 1 || count > 0xffff_ffffL) {
            throw new IllegalArgumentException("The timeout must fit a positive unsigned 32-bit millisecond value");
        }
        return start(providers, (int)count, work, value -> {});
    }

    private static <T> CompletableFuture<T> start(Providers providers, int milliseconds, Work<T> work,
                                                  Consumer<T> discard) {
        return NativeCall.start(NativeCall.DIRECT, call -> {
            long pointer = providers.openWithoutJournal();
            try {
                return work.run(pointer, call);
            } finally {
                Native.providersFree(pointer);
            }
        }, discard, milliseconds);
    }
}
