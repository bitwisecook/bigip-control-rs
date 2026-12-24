// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.driver;

import java.util.Iterator;
import java.util.List;
import java.util.Objects;
import java.util.function.LongUnaryOperator;
import io.github.bitwisecook.bigip.NativeLibrary;
import io.github.bitwisecook.bigip.adaptor.Providers;
import io.github.bitwisecook.bigip.adaptor.RawRequest;
import io.github.bitwisecook.bigip.transport.Connection;
import io.github.bitwisecook.bigip.transport.NativeHandle;

/**
 * A driver of the adaptor over a {@link Connection}: {@link RestDriver}, {@link TmshDriver}, {@link TmctlDriver} or
 * {@link ArchiveDriver}. Give one driver, or a list of drivers in order, for each authority to
 * {@link io.github.bitwisecook.bigip.adaptor.Adaptor#open Adaptor.open}. A driver is the list of
 * itself, so a map can hold a driver or a list. The value never changes: each {@code with} method
 * gives a new driver.
 *
 * <p>The other methods of {@link RestDriver} and {@link TmshDriver} are the raw layer: they send one
 * request to the device, with no preview, journal or outcome. Each one blocks, and a virtual thread
 * parks. An interrupt cancels it, keeps the interrupt flag and throws
 * {@link java.util.concurrent.CancellationException}. A failure is an unchecked
 * {@link io.github.bitwisecook.bigip.errors.BigipException}.
 */
public abstract sealed class Driver implements Iterable<Driver> permits RestDriver, TmshDriver, TmctlDriver, ArchiveDriver {
    private final Connection connection;
    private final NativeHandle handle;

    Driver(Connection connection, LongUnaryOperator make) {
        this.connection = Objects.requireNonNull(connection, "connection");
        handle = own(this, use(connection, make));
    }

    /** {@return the connection of the driver} */
    public final Connection connection() { return connection; }

    /** {@return a list of this driver only} */
    @Override
    public final Iterator<Driver> iterator() { return List.<Driver>of(this).iterator(); }

    /**
     * Returns the native driver for one call. Only the packages of this binding use it. Give it
     * back with {@link #giveBack}.
     *
     * @return the native pointer
     */
    public final long borrow() { return handle.borrow(); }

    /** Ends a loan of {@link #borrow}. Only the packages of this binding use it. */
    public final void giveBack() { handle.returnBorrow(); }

    /** Native work of one raw request. */
    @FunctionalInterface
    interface Request<T> {
        T run(long driver, long providers, long call);
    }

    /** Runs one raw request, and waits for it. */
    final <T> T request(Providers providers, Request<T> work) {
        return RawRequest.run(Objects.requireNonNull(providers, "providers"), (provided, call) -> {
            long driver = borrow();
            try {
                return work.run(driver, provided, call);
            } finally {
                giveBack();
            }
        });
    }

    /** Frees the native driver when nothing uses the owner. */
    static NativeHandle own(Object owner, long pointer) {
        var handle = new NativeHandle(pointer, Native::free);
        NativeHandle.CLEANER.register(owner, handle);
        return handle;
    }

    /** Lends the native connection to one call. */
    static long use(Connection connection, LongUnaryOperator work) {
        long pointer = connection.borrow();
        try {
            return work.applyAsLong(pointer);
        } finally {
            connection.giveBack();
        }
    }

    /** Changes the native driver with an option that a connection gives. */
    final void set(Connection option, Native.Setter setter) {
        long driver = borrow();
        try {
            use(option, pointer -> {
                setter.set(driver, pointer);
                return 0;
            });
        } finally {
            giveBack();
        }
    }

    /** Gives the native driver the tmui driver. */
    final void set(TmuiDriver tmui) {
        long driver = borrow();
        try {
            long pointer = tmui.borrow();
            try {
                Native.setTmui(driver, pointer);
            } finally {
                tmui.giveBack();
            }
        } finally {
            giveBack();
        }
    }

    static final class Native {
        static { NativeLibrary.load(); }

        /** An option of a driver that a connection gives. */
        @FunctionalInterface
        interface Setter {
            void set(long driver, long connection);
        }

        static native long rest(long connection);
        static native long tmsh(long connection);
        static native long tmctl(long connection);
        static native long archive(long connection, byte[] format, byte[] secret, byte[] source, byte[] version);
        static native long tmui(long connection);
        static native void setTmui(long driver, long tmui);
        static native void setAsm(long driver, long carrier);
        static native void setShell(long driver, long shell);
        static native void free(long driver);

        /** Returns the status as a Long, the body, and then the name and the value of each header. */
        static native Object[] inspect(long driver, long providers, int method, byte[] route, byte[][] parameters,
                                       byte[][] query, long call);
        static native byte[] requestTarget(byte[] route, byte[][] parameters, byte[][] query);
    }
}
