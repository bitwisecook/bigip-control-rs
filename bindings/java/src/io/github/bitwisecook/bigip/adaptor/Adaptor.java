// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.util.List;
import java.util.Map;
import io.github.bitwisecook.bigip.driver.Driver;

/**
 * Opens drivers for one or more authorities and gives access to their devices and recorded runs.
 *
 * <p>Use {@link #open(Map)} to supply a driver map. {@link #device(String)} selects an
 * <a href="../../../../../../python-api/glossary.html#term-Authority">authority</a> without a device request.
 * {@link Device#load} reads objects into a {@link View}, and {@link Device#transaction(String)}
 * creates a local draft. Configure a durable journal with {@link Providers#journal} if another
 * process must reopen a run using {@link #run(String)}.
 *
 * <p>Operations that do I/O block the caller. A virtual thread parks while the native work
 * proceeds. An interrupt ends the caller wait, keeps its interrupt flag and throws
 * {@link java.util.concurrent.CancellationException}. Before admission, that also cancels the
 * request. After admission, use {@link Transaction#run()} to inspect the continuing run.
 * {@link AsyncAdaptor} exposes the asynchronous form.
 *
 * <p id="adaptor-layers-diagram">
 * <a href="../../../../../../docs/design/layers.html#control-layer-diagram">
 * <img src="../../../../../../docs/guides/control-layers.svg" alt="The adaptor connects the model to its driver and transport">
 * </a></p>
 *
 * <p><a href="../../../../../../docs/design/layers.html#the-adaptor">Adaptor architecture</a> ·
 * <a href="../../../../../../bindings/java/docs/index.html#open-the-front-door">Java adaptor manual</a></p>
 *
 * <h2 id="adaptor-recovery-example">Reopen the run that lost its reply</h2>
 * <p>The complete fixture sends one native commit request and continues that same run.
 * <a href="../../../../../../bindings/java/docs/errors.html#recover-after-a-lost-commit-reply">Run the complete Java example</a>.</p>
 *
 * {@snippet file="adaptor/BigipRecoverReply.java" region="recoverNamed"}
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
     * Opens a checked estate over this adaptor's authorities and journal. No I/O.
     *
     * @return the owned estate handle
     */
    public CheckedEstate estate() { return new CheckedEstate(adaptor.estate()); }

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
