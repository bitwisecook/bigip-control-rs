// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.util.List;
import java.util.Map;
import io.github.bitwisecook.bigip.driver.Driver;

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
 * var https = Connection.https("bigip.example:443", "admin");
 * var providers = Providers.inMemory().credentials((authority, account) -> Optional.of(vault.password(account)));
 * try (var adaptor = Adaptor.open(Map.of("east-a", new RestDriver(https)), providers);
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
     * @param drivers for each authority, one driver or a list of drivers in order
     * @return the adaptor
     * @throws io.github.bitwisecook.bigip.errors.BigipException if the drivers are not valid
     */
    public static Adaptor open(Map<String, ? extends Iterable<? extends Driver>> drivers) {
        return open(drivers, Providers.inMemory());
    }

    /**
     * Opens an adaptor. A list of drivers reaches one device through each driver, in order, such as
     * {@code List.of(new TmshDriver(ssh), new RestDriver(https))}. A read uses the next driver only
     * when the one before it did not send. A write goes through the first driver that carries the
     * whole change. When no driver carries it, it runs as the ordered groups that
     * {@link Preview#groups} lists, which need {@link Draft#acceptOrdered}. A list takes only REST
     * and tmsh drivers.
     *
     * @param drivers for each authority, one driver or a list of drivers in order
     * @param providers journal, secrets and credentials
     * @return the adaptor
     * @throws io.github.bitwisecook.bigip.errors.BigipException with the code
     *     {@code bigip.adaptor.drivers} if the drivers of an authority do not go together
     */
    public static Adaptor open(Map<String, ? extends Iterable<? extends Driver>> drivers, Providers providers) {
        return new Adaptor(new AsyncAdaptor(AsyncAdaptor.openNative(drivers, providers), NativeCall.DIRECT));
    }

    /**
     * Returns the device of an authority. No I/O.
     *
     * @param authority authority of the drivers
     * @return the device
     * @throws io.github.bitwisecook.bigip.errors.BigipException if the adaptor has no drivers for it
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
