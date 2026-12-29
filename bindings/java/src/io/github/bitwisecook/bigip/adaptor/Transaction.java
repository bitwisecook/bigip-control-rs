// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.util.Optional;

/**
 * Drafts a checked change for one device and its journal.
 *
 * <p>Use {@link Device#transaction(String)} with a stable request ID. An edit changes the
 * draft locally. {@link #load()} reads the baseline. {@link Draft#preview()} returns the
 * plan and blockers from current evidence. {@link #qualify()} can read the footprint
 * again before admission.
 *
 * <p>{@link #submit()} waits for qualification and admission, then returns a {@link Run}.
 * {@link #commit()} also waits for its {@link Outcome}. An interrupt after admission ends
 * the caller wait. {@link #run()} can still give you the continuing run. For
 * {@link BigipFuture} waits, use {@link AsyncTransaction}.
 *
 * <p id="transaction-execution-diagram">
 * <a href="../../../../../../bindings/java/docs/errors.html#java-execution-flow">
 * <img src="../../../../../../docs/guides/execution-flow.svg" alt="A checked transaction admits a run, which records an attempt">
 * </a></p>
 *
 * <p><a href="../../../../../../python-api/glossary.html#term-Preview">Preview</a> ·
 * <a href="../../../../../../docs/design/async-calls.html#run-admission-and-caller-waits">Admission and caller waits</a></p>
 *
 * <h2 id="transaction-draft-example">Load the baseline for a fixture change</h2>
 * <p>This excerpt drafts a member ratio and loads its baseline. The fixture still has ratio 2.
 * <a href="../../../../../../bindings/java/docs/errors.html#recover-after-a-lost-commit-reply">Run the complete Java example</a>.</p>
 *
 * {@snippet file="adaptor/BigipRecoverReply.java" region="editAndLoad"}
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
