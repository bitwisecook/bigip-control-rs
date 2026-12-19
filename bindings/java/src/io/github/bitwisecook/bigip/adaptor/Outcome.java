// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.util.Optional;

/** The outcome of a run. */
public final class Outcome {
    private final AsyncOutcome outcome;

    Outcome(AsyncOutcome outcome) { this.outcome = outcome; }

    /** {@return true when the run committed, false when the device already had the values} */
    public boolean committed() { return outcome.committed(); }

    /** {@return the attempt that committed} */
    public Optional<String> attempt() { return outcome.attempt(); }

    /** {@return the run of the outcome} */
    public Run run() { return new Run(outcome.run()); }

    /** Accepts the steps of the revert that have no inverse. No I/O. */
    public void acceptIrreversible() { outcome.acceptIrreversible(); }

    /** Accepts a revert that runs as ordered groups. No I/O. */
    public void acceptOrdered() { outcome.acceptOrdered(); }

    /** Refuses each step of the revert that has no inverse, also after an accept. No I/O. */
    public void forbidIrreversible() { outcome.forbidIrreversible(); }

    /**
     * Restores the values before the run, in a new transaction, and waits for its outcome.
     *
     * @return the outcome of the revert
     * @throws io.github.bitwisecook.bigip.errors.BigipException with {@code bigip.revert.irreversible}
     *     if the run wrote a secret
     */
    public Outcome revert() { return new Outcome(NativeCall.await(outcome.revert())); }

    @Override
    public String toString() { return "Outcome[committed=" + committed() + ']'; }
}
