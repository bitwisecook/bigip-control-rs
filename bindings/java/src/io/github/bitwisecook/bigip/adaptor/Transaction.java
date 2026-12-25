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
    public Optional<Run> run() { return runOn(NativeCall.DIRECT).map(Run::new); }

    /** Reads the baseline of each object that the edits name. */
    public void load() { NativeCall.await(loadOn(NativeCall.DIRECT)); }

    /**
     * Compares each AS3 tenant with the device, and reads the baselines as {@link #load} does. AS3
     * makes and removes objects of its own for a comparison, and a protected input goes to the device.
     * So the account needs permission to change it.
     */
    public void compare() { NativeCall.await(compareOn(NativeCall.DIRECT)); }

    /** {@return the preview after a new read of the footprint and a check. No effect} */
    public Preview qualify() { return NativeCall.await(qualifyOn(NativeCall.DIRECT)); }

    /** {@return the run after the qualify and the admission with the request ID, without a wait} */
    public Run submit() { return new Run(NativeCall.await(submitOn(NativeCall.DIRECT))); }

    /** {@return the outcome after the submit and a wait} */
    public Outcome commit() { return new Outcome(NativeCall.await(commitOn(NativeCall.DIRECT))); }

    /**
     * Locks, runs each step before the switch, and stops before it. The prepared transaction
     * renews the locks until its commit, its stop, its close or the hold limit.
     *
     * @return the prepared transaction
     */
    public Prepared prepare() { return new Prepared(NativeCall.await(prepareOn(NativeCall.DIRECT))); }
}
