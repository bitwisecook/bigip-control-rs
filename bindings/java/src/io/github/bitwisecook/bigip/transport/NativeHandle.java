// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.transport;

import java.lang.ref.Cleaner;
import java.util.function.LongConsumer;

/** Native memory that a call can borrow. Only the packages of this binding use it. */
public final class NativeHandle implements Runnable {
    /** Frees the native memory of handles that nothing uses. Only the packages of this binding use it. */
    public static final Cleaner CLEANER = Cleaner.create();

    private final LongConsumer release;
    /** The native pointer, or zero after the handle is freed. */
    public long pointer;
    private long deferred;
    private int borrowers;

    /**
     * Takes the pointer and the function that frees it.
     *
     * @param pointer native pointer
     * @param release function that frees the pointer
     */
    public NativeHandle(long pointer, LongConsumer release) {
        this.pointer = pointer;
        this.release = release;
    }

    /**
     * Lends the pointer until {@link #returnBorrow}. The handle frees it after the last return.
     *
     * @return the native pointer
     * @throws IllegalStateException if the handle is freed
     */
    public synchronized long borrow() {
        if (pointer == 0) throw new IllegalStateException("The native memory is freed");
        borrowers++;
        return pointer;
    }

    /** Ends a loan of the pointer. */
    public synchronized void returnBorrow() {
        borrowers--;
        if (borrowers == 0 && deferred != 0) {
            release.accept(deferred);
            deferred = 0;
        }
    }

    @Override public synchronized void run() {
        if (pointer == 0) return;
        if (borrowers == 0) release.accept(pointer);
        else deferred = pointer;
        pointer = 0;
    }
}
