// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.util.List;
import java.util.Map;

/**
 * The front door: open an adaptor, get the device of an authority, load objects into a view, and
 * change them through a transaction, which gives a durable run and its outcome.
 *
 * <p>Each call that does I/O blocks, which suits virtual threads. The wait is in Java: the native
 * call runs on a platform thread of the binding, and this thread waits with {@code get}, so a
 * virtual thread parks. An interrupt ends the wait, keeps the interrupt flag and throws the JDK
 * {@link java.util.concurrent.CancellationException}. Before the admission, it also ends the
 * request: the core sends no change, and there is no run. A run that was admitted continues:
 * {@link Transaction#run()} gives it. A failure is an unchecked
 * {@link io.github.bitwisecook.bigip.errors.BigipException}.
 *
 * <pre>{@code
 * try (var adaptor = Adaptor.open(Map.of("east-a", Profile.driver(driver)));
 *      var tx = adaptor.device("east-a").transaction("change-1")) {
 *     var pool = adaptor.device("east-a").key("ltm/pool", "/Common/web");
 *     tx.set(pool, List.of("members", "/Common/web1:80", "ratio"), 5);
 *     tx.load();
 *     var outcome = tx.commit();
 * }
 * }</pre>
 */
public final class Adaptor implements AutoCloseable {
    private final AsyncAdaptor adaptor;

    private Adaptor(AsyncAdaptor adaptor) { this.adaptor = adaptor; }

    /**
     * Opens an adaptor with a journal in memory.
     *
     * @param profiles profile of each authority
     * @return the adaptor
     * @throws io.github.bitwisecook.bigip.errors.BigipException if a profile is not valid
     */
    public static Adaptor open(Map<String, Profile> profiles) { return open(profiles, Providers.inMemory()); }

    /**
     * Opens an adaptor.
     *
     * @param profiles profile of each authority
     * @param providers journal and secrets
     * @return the adaptor
     * @throws io.github.bitwisecook.bigip.errors.BigipException if a profile is not valid
     */
    public static Adaptor open(Map<String, Profile> profiles, Providers providers) {
        return new Adaptor(new AsyncAdaptor(AsyncAdaptor.openNative(profiles, providers), NativeCall.DIRECT));
    }

    /**
     * Returns the device of an authority. No I/O.
     *
     * @param authority authority of a profile
     * @return the device
     * @throws io.github.bitwisecook.bigip.errors.BigipException if the adaptor has no such profile
     */
    public Device device(String authority) { return new Device(adaptor.device(authority)); }

    /**
     * Finds a run by its ID, from this or another process.
     *
     * @param id run ID
     * @return the run
     */
    public Run run(String id) { return new Run(NativeCall.await(adaptor.run(id))); }

    /** {@return the status of each run of the journal that had no final outcome, after it continues it} */
    public List<RunStatus> recover() { return NativeCall.await(adaptor.recover()); }

    /** Frees the adaptor. A device, a transaction or a run that it gave stays usable. */
    @Override
    public void close() { adaptor.close(); }
}
