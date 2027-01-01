// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.driver;

import java.time.Duration;
import java.util.Iterator;
import java.util.List;
import java.util.Objects;
import java.util.Optional;
import java.util.concurrent.CompletableFuture;
import java.util.function.LongUnaryOperator;
import io.github.bitwisecook.bigip.NativeLibrary;
import io.github.bitwisecook.bigip.NativeText;
import io.github.bitwisecook.bigip.adaptor.Providers;
import io.github.bitwisecook.bigip.adaptor.RawRequest;
import io.github.bitwisecook.bigip.transport.Connection;
import io.github.bitwisecook.bigip.transport.NativeHandle;

/**
 * A driver of the adaptor. Create a leaf over a {@link Connection}, or use
 * {@link #ordered(List)} to combine drivers as one managed driver. Give one driver,
 * or a legacy list of drivers in order, for each authority to
 * {@link io.github.bitwisecook.bigip.adaptor.Adaptor#open Adaptor.open}. A driver is the list of
 * itself, so a map can hold a driver or a list. Each {@code with} method
 * gives a new driver.
 *
 * <p>The other methods of {@link RestDriver} and {@link TmshDriver} are the raw layer: they send one
 * request to the device, with no preview, journal or outcome. Each one blocks, and a virtual thread
 * parks. An interrupt cancels it, keeps the interrupt flag and throws
 * {@link java.util.concurrent.CancellationException}. A failure is an unchecked
 * {@link io.github.bitwisecook.bigip.errors.BigipException}.
 *
 * <h2 id="java-driver-composition">Register one driver and choose the read age</h2>
 * <p>Register the result once for its authority. The outer cache owns its child. A retained
 * adaptor keeps the composition after the local handles close.
 *
 * {@snippet :
 * try (var ordered = Driver.ordered(List.of(rest, tmsh));
 *      var cache = ordered.cached(Duration.ofMinutes(1), 1_000_000);
 *      var adaptor = Adaptor.open(Map.of("east-a", cache))) {
 *     var device = adaptor.device("east-a");
 *     var earlier = device.loadKept(options, Duration.ofMinutes(1));
 *     var current = device.load(options);
 * }
 * }
 *
 * <p><a href="../../../../../../docs/design/api/adaptor.html#driver-composition-diagram">Ordered driver and cache diagram</a> ·
 * <a href="../../../../../../bindings/java/docs/getting-started.html#read-a-saved-listener-and-tls-association">Run the saved listener exercise</a>
 */
public abstract sealed class Driver implements Iterable<Driver> permits RestDriver, TmshDriver, TmctlDriver, ArchiveDriver, Driver.Composed {
    private final Connection connection;
    private final Optional<String> name;
    private final NativeHandle handle;

    Driver(Connection connection, Optional<String> name, LongUnaryOperator make) {
        this.connection = Objects.requireNonNull(connection, "connection");
        this.name = name;
        handle = own(this, use(connection, make));
        name.ifPresent(this::setName);
    }

    private Driver(long pointer) {
        this.connection = null;
        this.name = Optional.empty();
        handle = own(this, pointer);
    }

    /**
     * Returns the connection of a leaf driver.
     * @return the connection
     * @throws UnsupportedOperationException for a composed driver
     */
    public final Connection connection() {
        if (connection == null) throw new UnsupportedOperationException("The composed driver has no direct connection");
        return connection;
    }

    /**
     * {@return the name that {@code withName} of a leaf driver gave, or empty. Without a name, the source
     * of a fact is the type of the driver, such as {@code rest}. A composed driver has no name}
     */
    public final Optional<String> name() { return name; }

    private void setName(String name) {
        long driver = borrow();
        try {
            Native.setName(driver, NativeText.encode(name, "driver name"));
        } finally {
            giveBack();
        }
    }

    /**
     * Creates one managed driver without contacting a source. A primary read tries the next driver
     * only after a failure that proves the request was not sent. A later driver can supplement
     * a successful answer. A write uses the first route that carries the whole change.
     * If only ordered groups can carry it, the draft must accept them.
     * The result owns native references to the children.
     *
     * @param children drivers in order
     * @return one driver to register for an authority
     * @throws IllegalArgumentException if the list is empty
     */
    public static Composed ordered(List<? extends Driver> children) {
        var ordered = List.copyOf(children);
        if (ordered.isEmpty()) throw new IllegalArgumentException("Give at least one driver");
        long[] pointers = new long[ordered.size()];
        int borrowed = 0;
        try {
            for (; borrowed < pointers.length; borrowed++) pointers[borrowed] = ordered.get(borrowed).borrow();
            return new Composed(Native.ordered(pointers));
        } finally {
            while (borrowed > 0) ordered.get(--borrowed).giveBack();
        }
    }

    /**
     * Wraps this driver in an observation cache. The returned driver keeps its own reference
     * to this driver's native state. Default loads and checked changes use fresh evidence.
     * Use {@link io.github.bitwisecook.bigip.adaptor.Device#loadKept loadKept} to opt in on a read.
     *
     * @param maxAge oldest allowed answer, rounded down to milliseconds
     * @param maxBytes approximate byte limit, or zero to keep no answers
     * @return one cached driver to register for an authority
     * @throws IllegalArgumentException if either limit is negative
     */
    public final Composed cached(Duration maxAge, long maxBytes) {
        if (maxAge.isNegative() || maxBytes < 0) throw new IllegalArgumentException("Cache limits cannot be negative");
        long ageMillis = maxAge.toMillis();
        long pointer = borrow();
        try {
            return new Composed(Native.cached(pointer, ageMillis, maxBytes));
        } finally {
            giveBack();
        }
    }

    /**
     * An owning managed driver. Register it as one entry in the adaptor's authority map.
     * Closing it releases this handle. The adaptor and any other composition that retained it
     * can still use their native references.
     */
    public static final class Composed extends Driver implements AutoCloseable {
        private Composed(long pointer) { super(pointer); }

        @Override public void close() { super.handle.run(); }
    }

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
        return RawRequest.run(Objects.requireNonNull(providers, "providers"), usingDriver(work));
    }

    /** Starts a read with cancellation through the native call. */
    final <T> CompletableFuture<T> requestAsync(Providers providers, Request<T> work) {
        return RawRequest.start(Objects.requireNonNull(providers, "providers"), usingDriver(work));
    }

    /** Starts a read that gives an owned result. */
    final <T> CompletableFuture<T> requestAsync(Providers providers, Request<T> work,
                                                java.util.function.Consumer<T> discard) {
        return RawRequest.start(Objects.requireNonNull(providers, "providers"), usingDriver(work), discard);
    }

    private <T> RawRequest.Work<T> usingDriver(Request<T> work) {
        return (provided, call) -> {
            long driver = borrow();
            try {
                return work.run(driver, provided, call);
            } finally {
                giveBack();
            }
        };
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
        static native void setName(long driver, byte[] name);
        static native long ordered(long[] drivers);
        static native long cached(long driver, long maxAgeMillis, long maxBytes);
        static native void setTmui(long driver, long tmui);
        static native void setAsm(long driver, long carrier);
        static native void setShell(long driver, long shell);
        static native void free(long driver);

        /** Returns the status as a Long, the body, and then the name and the value of each header. */
        static native Object[] inspect(long driver, long providers, int method, byte[] route, byte[][] parameters,
                                       byte[][] query, long call);
        static native io.github.bitwisecook.bigip.adaptor.RestInventory inventory(
            long driver, long providers, byte[] authority, byte[] kind, byte[] partition,
            byte[][] fields, int pageSize, int maxRows, long call);

        static native Object[] rrdHistory(long driver, long providers, int dataset, long start,
                                          long end, long resolution, long call);
        static native io.github.bitwisecook.bigip.adaptor.InventorySnapshot inventorySnapshot(
            long driver, long providers, byte[][][] projections, int[] limits, long call);

        static native io.github.bitwisecook.bigip.adaptor.InventorySet inventorySet(
            long driver, long providers, byte[][][] projections, int[] limits, long call);

        static native byte[] requestTarget(byte[] route, byte[][] parameters, byte[][] query);
    }
}
