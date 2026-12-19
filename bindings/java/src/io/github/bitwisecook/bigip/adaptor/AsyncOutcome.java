// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.lang.ref.Cleaner;
import java.util.Optional;
import java.util.concurrent.Executor;

/** The async form of {@link Outcome}: the outcome of a run. */
public final class AsyncOutcome {
    private final NativeMemory handle;
    private final Cleaner.Cleanable cleanable;
    private final Executor executor;
    private final boolean committed;
    private final Optional<String> attempt;

    AsyncOutcome(long pointer, Executor executor) {
        handle = new NativeMemory("outcome", pointer, Native::outcomeFree);
        cleanable = NativeMemory.own(this, handle);
        this.executor = executor;
        committed = handle.use(Native::outcomeCommitted);
        attempt = Optional.ofNullable(FromNative.text(handle.use(Native::outcomeAttempt)));
    }

    /** {@return true when the run committed, false when the device already had the values} */
    public boolean committed() { return committed; }

    /** {@return the attempt that committed} */
    public Optional<String> attempt() { return attempt; }

    /** {@return the run of the outcome} */
    public AsyncRun run() { return new AsyncRun(handle.use(Native::outcomeRun), executor); }

    /** Accepts the steps of the revert that have no inverse. No I/O. */
    public void acceptIrreversible() {
        handle.use(outcome -> {
            Native.outcomeAcceptIrreversible(outcome);
            return null;
        });
    }

    /** Accepts a revert that runs as ordered groups. No I/O. */
    public void acceptOrdered() {
        handle.use(outcome -> {
            Native.outcomeAcceptOrdered(outcome);
            return null;
        });
    }

    /** Refuses each step of the revert that has no inverse, also after an accept. No I/O. */
    public void forbidIrreversible() {
        handle.use(outcome -> {
            Native.outcomeForbidIrreversible(outcome);
            return null;
        });
    }

    /**
     * Restores the values before the run, in a new transaction.
     *
     * @return the outcome of the revert. It fails with {@code bigip.revert.irreversible} if the run
     *     wrote a secret
     */
    public BigipFuture<AsyncOutcome> revert() {
        return NativeCall.start(executor, call -> new AsyncOutcome(
            handle.use(outcome -> Native.outcomeRevert(outcome, call)), executor));
    }

    @Override
    public String toString() { return "AsyncOutcome[committed=" + committed + ']'; }
}
