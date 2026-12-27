// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.util.Objects;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.Executor;

/**
 * The future of one wait of the async API. {@link #cancel} ends the wait, and so does a timeout of
 * {@code orTimeout}. Before the admission, this also ends the request: the core sends no change, and
 * there is no run. After the admission, the run continues: {@code AsyncTransaction.run()} gives it,
 * and {@code Run.stop()} requests a safe stop. Read the returned state to see the result.
 *
 * <p>The future completes on the {@link Executor} of its adaptor, so a dependent stage of the program
 * never runs on a thread of the core. {@code orTimeout} gives the JDK
 * {@link java.util.concurrent.TimeoutException}, which says nothing about the run. A failure is a
 * {@link io.github.bitwisecook.bigip.errors.BigipException}.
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
