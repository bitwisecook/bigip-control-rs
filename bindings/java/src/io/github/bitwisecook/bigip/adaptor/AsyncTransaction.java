// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.util.Optional;

/**
 * Drafts a checked change with asynchronous waits.
 *
 * <p>The edit methods inherited from {@link Draft} are synchronous and local.
 * {@link #load()} and {@link #qualify()} read the baseline or footprint and return
 * a {@link BigipFuture}. {@link #submit()} completes at admission with an {@link AsyncRun}.
 * {@link #commit()} returns a {@code BigipFuture<AsyncOutcome>} that completes with the outcome.
 *
 * <p>Cancelling the future or applying {@link java.util.concurrent.CompletableFuture#orTimeout(long,java.util.concurrent.TimeUnit)}
 * ends its wait. Before admission, that can end the request. After admission, the run continues.
 * {@link #run()} is synchronous and returns the admitted run when available. Use
 * {@link AsyncRun#status()} for its recorded state or {@link AsyncRun#outcome()} to continue it.
 *
 * <p id="async-transaction-execution-diagram">
 * <a href="../../../../../../bindings/java/docs/errors.html#java-execution-flow">
 * <img src="../../../../../../docs/guides/execution-flow.svg" alt="The future controls the caller wait, with the run retained after admission">
 * </a></p>
 *
 * <p><a href="../../../../../../docs/design/async-calls.html#java">Java call and cancellation design</a> ·
 * <a href="../../../../../../bindings/java/docs/errors.html#handle-a-stopped-wait">Inspect a run after the wait ends</a> ·
 * {@link Transaction blocking transaction}</p>
 *
 * <h2 id="async-transaction-run-example">Read the run after the wait ends</h2>
 * <p>After cancellation, inspect the admitted run if one is available. The status
 * itself completes asynchronously. This excerpt has no device write.</p>
 *
 * {@snippet :
 * var active = transaction.run(); // @link substring="transaction.run()" target="#run()"
 * if (active.isPresent()) {
 *     var state = active.orElseThrow().status().thenApply(RunStatus::state); // @link substring="status()" target="AsyncRun#status()"
 *     state.thenAccept(System.out::println);
 * }
 * }
 */
public final class AsyncTransaction extends Draft {
    AsyncTransaction(AsyncDevice device, long pointer) { super(device, pointer); }

    /** {@return the run, from admission. A cancelled wait does not change it} */
    public Optional<AsyncRun> run() { return runOn(device.executor); }

    /** {@return a future that completes when the baseline of each object that the edits name is read} */
    public BigipFuture<Void> load() { return loadOn(device.executor); }

    /**
     * Compares each AS3 tenant with the device, and reads the baselines as {@link #load} does. AS3
     * makes and removes objects of its own for a comparison, and a protected input goes to the device.
     * So the account needs permission to change it.
     *
     * @return the end of the comparison
     */
    public BigipFuture<Void> compare() { return compareOn(device.executor); }

    /** {@return the preview after a new read of the footprint and a check. No effect} */
    public BigipFuture<Preview> qualify() { return qualifyOn(device.executor); }

    /** {@return the run after the qualify and the admission with the request ID, without a wait} */
    public BigipFuture<AsyncRun> submit() { return submitOn(device.executor); }

    /** {@return the outcome after the submit and a wait} */
    public BigipFuture<AsyncOutcome> commit() { return commitOn(device.executor); }

    /**
     * Locks, runs each step before the switch, and stops before it. The prepared transaction
     * renews the locks until its commit, its stop, its close or the hold limit.
     *
     * @return the prepared transaction
     */
    public BigipFuture<AsyncPrepared> prepare() { return prepareOn(device.executor); }
}
