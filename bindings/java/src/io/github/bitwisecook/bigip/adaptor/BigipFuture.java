// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.util.Objects;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.Executor;

/**
 * The future for one asynchronous SDK call. It completes on the {@link Executor} of its adaptor.
 *
 * <h2 id="native-future-wait">Limit the caller's wait</h2>
 * <p>Apply {@link #cancel(boolean)} or {@link #orTimeout(long,java.util.concurrent.TimeUnit)} to
 * the future returned by the SDK. Cancelling a dependent stage cancels that stage only.
 * A timed {@link #get(long,java.util.concurrent.TimeUnit) get} can return a timeout while leaving
 * the SDK future active. A {@link java.util.concurrent.TimeoutException} describes
 * the wait. Inspect the original transaction or run for its execution state.
 *
 * <p>If cancellation ends a request before admission, the core sends no change. Once admitted,
 * the run can continue. Check {@link AsyncTransaction#run()} for the admitted handle.
 * If admission is still settling, keep the request ID and journal. Wait for admission to settle
 * before replacing the request. {@link AsyncRun#stop()} requests a safe stop.
 *
 * <p>The excerpt limits the wait for an already admitted run. Keep its ID so you can open the same run.
 *
 * {@snippet :
 * String originalId = admitted.id(); // @link substring="id()" target="AsyncRun#id()"
 * BigipFuture<AsyncOutcome> wait = admitted.outcome(); // @link substring="outcome()" target="AsyncRun#outcome()"
 * wait.orTimeout(1, java.util.concurrent.TimeUnit.SECONDS);
 * }
 *
 * <p><a href="../../../../../../bindings/java/docs/errors.html#handle-a-stopped-wait">Inspect a run after the wait ends</a> ·
 * <a href="../../../../../../docs/design/async-calls.html#run-admission-and-caller-waits">Admission and caller waits</a>
 *
 * @param <T> type of the result
 */
public final class BigipFuture<T> extends CompletableFuture<T> {
    private final Executor executor;

    BigipFuture(Executor executor) { this.executor = Objects.requireNonNull(executor, "executor"); }

    /** {@return the executor of the adaptor, for the async stages without an executor} */
    @Override
    public Executor defaultExecutor() { return executor; }

    /** {@return a new future with the same executor} */
    @Override
    public <U> CompletableFuture<U> newIncompleteFuture() { return new BigipFuture<>(executor); }
}
