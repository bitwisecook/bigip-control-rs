// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.lang.ref.Cleaner;
import java.util.function.LongConsumer;
import java.util.function.LongFunction;

/** Native memory that a call can borrow. A close during a call frees it after the call. */
final class NativeMemory implements Runnable {
    /** Frees the native memory of objects that nothing uses. */
    static final Cleaner CLEANER = Cleaner.create();

    /** Owns a native pointer, and frees it when its owner is closed or unreachable. */
    static Cleaner.Cleanable own(Object owner, NativeMemory handle) { return CLEANER.register(owner, handle); }

    private final String what;
    private final LongConsumer free;
    private long pointer;
    private int borrowers;
    private boolean closed;

    NativeMemory(String what, long pointer, LongConsumer free) {
        if (pointer == 0) throw new IllegalStateException("The native library gave no " + what);
        this.what = what;
        this.pointer = pointer;
        this.free = free;
    }

    synchronized long borrow() {
        if (closed) throw new IllegalStateException("The " + what + " is closed");
        borrowers++;
        return pointer;
    }

    synchronized void giveBack() {
        if (--borrowers == 0 && closed) release();
    }

    <T> T use(LongFunction<T> work) {
        long borrowed = borrow();
        try {
            return work.apply(borrowed);
        } finally {
            giveBack();
        }
    }

    private void release() {
        if (pointer != 0) free.accept(pointer);
        pointer = 0;
    }

    @Override
    public synchronized void run() {
        if (closed) return;
        closed = true;
        if (borrowers == 0) release();
    }
}
