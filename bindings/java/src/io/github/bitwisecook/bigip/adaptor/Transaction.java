// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.util.Optional;

/**
 * A transaction: a draft bound to a device and its journal. The edits do no I/O. Each call that
 * does I/O blocks. An interrupt ends the wait, and ends the request if it was not admitted, as
 * {@link Adaptor} says.
 */
public final class Transaction extends Draft {
    Transaction(AsyncDevice device, long pointer) { super(device, pointer); }

    /** {@return the run, from admission. It stays after an interrupt of a wait} */
    public Optional<Run> run() { return runOn(Front.DIRECT).map(Run::new); }

    /** Reads the baseline of each object that the edits name. */
    public void load() { Front.await(loadOn(Front.DIRECT)); }

    /** {@return the preview after a new read of the footprint and a check. No effect} */
    public Preview qualify() { return Front.await(qualifyOn(Front.DIRECT)); }

    /** {@return the run after the qualify and the admission with the request ID, without a wait} */
    public Run submit() { return new Run(Front.await(submitOn(Front.DIRECT))); }

    /** {@return the outcome after the submit and a wait} */
    public Outcome commit() { return new Outcome(Front.await(commitOn(Front.DIRECT))); }

    /**
     * Locks, runs each step before the switch, and stops before it. The prepared transaction
     * renews the locks until its commit, its stop, its close or the hold limit.
     *
     * @return the prepared transaction
     */
    public Prepared prepare() { return new Prepared(Front.await(prepareOn(Front.DIRECT))); }
}
