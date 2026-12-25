// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.driver;

import java.util.Objects;
import java.util.Optional;
import java.util.function.LongUnaryOperator;
import io.github.bitwisecook.bigip.NativeText;
import io.github.bitwisecook.bigip.adaptor.Providers;
import io.github.bitwisecook.bigip.adaptor.RawRequest;
import io.github.bitwisecook.bigip.transport.Connection;

/**
 * A driver over a {@link Connection}: {@link RestDriver}, {@link TmshDriver}, {@link TmctlDriver} or
 * {@link ArchiveDriver}.
 *
 * <p>The other methods of {@link RestDriver} and {@link TmshDriver} are the raw layer: they send one
 * request to the device, with no preview, journal or outcome. Each one blocks, and a virtual thread
 * parks. An interrupt cancels it, keeps the interrupt flag and throws
 * {@link java.util.concurrent.CancellationException}. A failure is an unchecked
 * {@link io.github.bitwisecook.bigip.errors.BigipException}.
 */
public abstract sealed class ConnectedDriver extends Driver permits RestDriver, TmshDriver, TmctlDriver, ArchiveDriver {
    private final Connection connection;
    private final Optional<String> name;

    ConnectedDriver(Connection connection, Optional<String> name, LongUnaryOperator make) {
        super(use(Objects.requireNonNull(connection, "connection"), make));
        this.connection = connection;
        this.name = name;
        name.ifPresent(this::setName);
    }

    /** {@return the connection of the driver} */
    public final Connection connection() { return connection; }

    /** {@return the name from {@code withName}, or empty for the name of the type, such as {@code rest}} */
    public final Optional<String> name() { return name; }

    /**
     * Returns a copy with another name. A device cannot have two drivers with one name. The name is
     * the source of each fact, and the journal keeps it for a recovery.
     *
     * @param name name
     * @return the new driver
     */
    public abstract ConnectedDriver withName(String name);

    private void setName(String name) {
        long driver = borrow();
        try {
            Native.setName(driver, NativeText.encode(name, "driver name"));
        } finally {
            giveBack();
        }
    }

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
}
