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
import io.github.bitwisecook.bigip.transport.Callbacks;

/**
 * The async form of {@link Adaptor}: each call that does I/O returns a {@link BigipFuture} at once.
 * The futures complete on the {@link Executor} of the adaptor, by default a new virtual thread for
 * each task. {@link #device} does no I/O, so it is sync.
 *
 * <pre>{@code
 * try (var adaptor = AsyncAdaptor.open(Map.of("east-a", profile))) {
 *     var tx = adaptor.device("east-a").transaction();
 *     tx.set(pool, List.of("members", "/Common/web1:80", "ratio"), 5);
 *     tx.load().thenCompose(loaded -> tx.commit()).thenAccept(outcome -> log(outcome.committed()));
 * }
 * }</pre>
 */
public final class AsyncAdaptor implements AutoCloseable {
    private final Front.Handle handle;
    private final Cleaner.Cleanable cleanable;
    private final Executor executor;

    AsyncAdaptor(long pointer, Executor executor) {
        handle = new Front.Handle("adaptor", pointer, Front.Native::adaptorFree);
        cleanable = Front.own(this, handle);
        this.executor = Objects.requireNonNull(executor, "executor");
    }

    /**
     * Opens an adaptor with a journal in memory.
     *
     * @param profiles profile of each authority
     * @return the adaptor
     * @throws io.github.bitwisecook.bigip.errors.BigipException if a profile is not valid
     */
    public static AsyncAdaptor open(Map<String, Profile> profiles) { return open(profiles, Providers.inMemory()); }

    /**
     * Opens an adaptor.
     *
     * @param profiles profile of each authority
     * @param providers journal and secrets
     * @return the adaptor
     * @throws io.github.bitwisecook.bigip.errors.BigipException if a profile is not valid
     */
    public static AsyncAdaptor open(Map<String, Profile> profiles, Providers providers) {
        return open(profiles, providers, Callbacks.VIRTUAL);
    }

    /**
     * Opens an adaptor whose futures complete on an executor that you give.
     *
     * @param profiles profile of each authority
     * @param providers journal and secrets
     * @param executor where each future completes
     * @return the adaptor
     * @throws io.github.bitwisecook.bigip.errors.BigipException if a profile is not valid
     */
    public static AsyncAdaptor open(Map<String, Profile> profiles, Providers providers, Executor executor) {
        return new AsyncAdaptor(openNative(profiles, providers), executor);
    }

    /** Opens the native adaptor. */
    static long openNative(Map<String, Profile> profiles, Providers providers) {
        Objects.requireNonNull(providers, "providers");
        long natives = Front.Native.profilesNew();
        try {
            for (var entry : profiles.entrySet()) {
                Objects.requireNonNull(entry.getValue(), "profile")
                    .addTo(natives, NativeText.encode(entry.getKey(), "authority"));
            }
            long provided = providers.open();
            try {
                return Front.Native.adaptorOpen(natives, provided);
            } finally {
                Front.Native.providersFree(provided);
            }
        } finally {
            Front.Native.profilesFree(natives);
        }
    }

    Executor executor() { return executor; }

    /**
     * Returns the device of an authority. No I/O.
     *
     * @param authority authority of a profile
     * @return the device
     * @throws io.github.bitwisecook.bigip.errors.BigipException if the adaptor has no such profile
     */
    public AsyncDevice device(String authority) {
        var name = NativeText.encode(authority, "authority");
        return new AsyncDevice(handle.use(pointer -> Front.Native.adaptorDevice(pointer, name)), authority, executor);
    }

    /**
     * Finds a run by its ID, from this or another process.
     *
     * @param id run ID
     * @return the run
     */
    public BigipFuture<AsyncRun> run(String id) {
        var name = NativeText.encode(id, "run ID");
        return Front.start(executor, call -> new AsyncRun(
            handle.use(pointer -> Front.Native.adaptorRun(pointer, name, call)), executor));
    }

    /**
     * Continues each run of the journal that has no final outcome.
     *
     * @return the status of each run that it continued
     */
    public BigipFuture<List<RunStatus>> recover() {
        return Front.start(executor, call -> {
            var statuses = new ArrayList<RunStatus>();
            for (var tree : handle.use(pointer -> Front.Native.adaptorRecover(pointer, call))) {
                statuses.add(Front.status(tree));
            }
            return List.copyOf(statuses);
        });
    }

    /** Frees the adaptor. A device, a transaction or a run that it gave stays usable. */
    @Override
    public void close() { cleanable.clean(); }
}
