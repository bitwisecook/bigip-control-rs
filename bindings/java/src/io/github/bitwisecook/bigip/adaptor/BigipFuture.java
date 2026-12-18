// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.util.Objects;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.Executor;

/**
 * The future of one wait of the async API. {@link #cancel} stops this wait only: the work continues,
 * and a run that was admitted continues. {@code Run.stop()} stops a run, and
 * {@code AsyncTransaction.run()} gives it.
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
