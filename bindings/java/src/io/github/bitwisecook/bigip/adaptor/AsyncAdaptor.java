// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.lang.ref.Cleaner;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import java.util.Objects;
import java.util.concurrent.Executor;
import io.github.bitwisecook.bigip.NativeText;
import io.github.bitwisecook.bigip.driver.Driver;
import io.github.bitwisecook.bigip.errors.BigipException;
import io.github.bitwisecook.bigip.transport.Callbacks;

/**
 * The async form of {@link Adaptor}: each call that does I/O returns a {@link BigipFuture} at once.
 * The futures complete on the {@link Executor} of the adaptor, by default a new virtual thread for
 * each task. {@link #device} does no I/O, so it is sync.
 *
 * <pre>{@code
 * try (var adaptor = AsyncAdaptor.open(Map.of("east-a", new RestDriver(connection)))) {
 *     var tx = adaptor.device("east-a").transaction();
 *     tx.set(pool, List.of("members", "/Common/web1:80", "ratio"), 5);
 *     tx.load().thenCompose(loaded -> tx.commit()).thenAccept(outcome -> log(outcome.committed()));
 * }
 * }</pre>
 */
public final class AsyncAdaptor implements AutoCloseable {
    private final NativeMemory handle;
    private final Cleaner.Cleanable cleanable;
    private final Executor executor;

    AsyncAdaptor(long pointer, Executor executor) {
        handle = new NativeMemory("adaptor", pointer, Native::adaptorFree);
        cleanable = NativeMemory.own(this, handle);
        this.executor = Objects.requireNonNull(executor, "executor");
    }

    /**
     * Opens an adaptor with a journal in memory.
     *
     * @param drivers for each authority, one driver or a list of drivers in order
     * @return the adaptor
     * @throws io.github.bitwisecook.bigip.errors.BigipException if the drivers are not valid
     */
    public static AsyncAdaptor open(Map<String, ? extends Iterable<? extends Driver>> drivers) {
        return open(drivers, Providers.inMemory());
    }

    /**
     * Opens an adaptor.
     *
     * @param drivers for each authority, one driver or a list of drivers in order
     * @param providers journal, secrets and credentials
     * @return the adaptor
     * @throws io.github.bitwisecook.bigip.errors.BigipException if the drivers are not valid
     */
    public static AsyncAdaptor open(Map<String, ? extends Iterable<? extends Driver>> drivers, Providers providers) {
        return open(drivers, providers, Callbacks.VIRTUAL);
    }

    /**
     * Opens an adaptor whose futures complete on an executor that you give.
     *
     * @param drivers for each authority, one driver or a list of drivers in order
     * @param providers journal, secrets and credentials
     * @param executor where each future completes
     * @return the adaptor
     * @throws io.github.bitwisecook.bigip.errors.BigipException if the drivers are not valid
     */
    public static AsyncAdaptor open(Map<String, ? extends Iterable<? extends Driver>> drivers, Providers providers,
                                    Executor executor) {
        return new AsyncAdaptor(openNative(drivers, providers), executor);
    }

    /** Opens the native adaptor. */
    static long openNative(Map<String, ? extends Iterable<? extends Driver>> drivers, Providers providers) {
        Objects.requireNonNull(providers, "providers");
        long natives = openDrivers(drivers);
        try {
            long provided = providers.open();
            try {
                return Native.adaptorOpen(natives, provided);
            } finally {
                Native.providersFree(provided);
            }
        } finally {
            Native.driversFree(natives);
        }
    }

    /** Makes the native drivers, which the caller frees. */
    static long openDrivers(Map<String, ? extends Iterable<? extends Driver>> drivers) {
        long natives = Native.driversNew();
        try {
            for (var entry : drivers.entrySet()) {
                var authority = NativeText.encode(entry.getKey(), "authority");
                boolean none = true;
                for (var driver : Objects.requireNonNull(entry.getValue(), "drivers")) {
                    long pointer = Objects.requireNonNull(driver, "driver").borrow();
                    try {
                        Native.driversAdd(natives, authority, pointer);
                    } finally {
                        driver.giveBack();
                    }
                    none = false;
                }
                // The same refusal as the core gives for an empty list.
                if (none) {
                    throw BigipException.fromRecord("{\"kind\":\"error\",\"code\":\"bigip.adaptor.drivers\","
                        + "\"class\":\"invalid\",\"message\":\"an authority has an empty list of drivers\"}");
                }
            }
            return natives;
        } catch (RuntimeException | Error failure) {
            Native.driversFree(natives);
            throw failure;
        }
    }

    Executor executor() { return executor; }

    /**
     * Returns the device of an authority. No I/O.
     *
     * @param authority authority of the drivers
     * @return the device
     * @throws io.github.bitwisecook.bigip.errors.BigipException if the adaptor has no drivers for it
     */
    public AsyncDevice device(String authority) {
        var name = NativeText.encode(authority, "authority");
        return new AsyncDevice(handle.use(pointer -> Native.adaptorDevice(pointer, name)), authority, executor);
    }

    /**
     * Opens a checked estate over this adaptor's authorities and journal. No I/O.
     *
     * @return the owned estate handle
     */
    public AsyncEstate estate() { return new AsyncEstate(handle.use(Native::estateOpen), executor); }

    /**
     * Finds a run by its ID, from this or another process.
     *
     * @param id run ID
     * @return the run
     */
    public BigipFuture<AsyncRun> run(String id) {
        var name = NativeText.encode(id, "run ID");
        return NativeCall.start(executor, call -> new AsyncRun(
            handle.use(pointer -> Native.adaptorRun(pointer, name, call)), executor));
    }

    /**
     * Continues each run of the journal that has no final outcome.
     *
     * @return the status of each run that it continued
     */
    public BigipFuture<List<RunStatus>> recover() {
        return NativeCall.start(executor, call -> {
            var statuses = new ArrayList<RunStatus>();
            for (var tree : handle.use(pointer -> Native.adaptorRecover(pointer, call))) {
                statuses.add(FromNative.status(tree));
            }
            return List.copyOf(statuses);
        });
    }

    /** Frees the adaptor. A device, a transaction or a run that it gave stays usable. */
    @Override
    public void close() { cleanable.clean(); }
}
