// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.util.Optional;

/**
 * The async form of {@link Transaction}. The edits do no I/O, so they are sync. Each wait returns
 * a {@link BigipFuture}. Its {@code cancel} ends that wait, and ends the request if it was not
 * admitted.
 */
public final class AsyncTransaction extends Draft {
    AsyncTransaction(AsyncDevice device, long pointer) { super(device, pointer); }

    /** {@return the run, from admission. A cancelled wait does not change it} */
    public Optional<AsyncRun> run() { return runOn(device.executor); }

    /** {@return a future that completes when the baseline of each object that the edits name is read} */
    public BigipFuture<Void> load() { return loadOn(device.executor); }

    /** {@return the preview after a new read of the footprint and a check. No effect} */
    public BigipFuture<Preview> qualify() { return qualifyOn(device.executor); }

    /** {@return the run after the qualify and the admission with the request ID, without a wait} */
    public BigipFuture<AsyncRun> submit() { return submitOn(device.executor); }

    /** {@return the outcome after the submit and a wait} */
    public BigipFuture<AsyncOutcome> commit() { return commitOn(device.executor); }

    /** {@return the run after it stages and locks, before the switch} */
    public BigipFuture<AsyncRun> prepare() { return prepareOn(device.executor); }
}
