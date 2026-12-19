// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.driver;

import java.util.Objects;
import io.github.bitwisecook.bigip.transport.Connection;
import io.github.bitwisecook.bigip.transport.NativeHandle;

/**
 * The tmui driver over an HTTPS connection, for the items that only the Configuration utility
 * writes. It is not a driver of an authority: give it to {@link RestDriver#withTmui} or
 * {@link TmshDriver#withTmui}.
 */
public final class TmuiDriver {
    private final Connection connection;
    private final NativeHandle handle;

    /**
     * Makes the driver.
     *
     * @param connection HTTPS connection
     * @throws io.github.bitwisecook.bigip.errors.BigipException if the connection does not carry it
     */
    public TmuiDriver(Connection connection) {
        this.connection = Objects.requireNonNull(connection, "connection");
        handle = Driver.own(this, Driver.use(connection, Driver.Native::tmui));
    }

    /** {@return the connection of the driver} */
    public Connection connection() { return connection; }

    long borrow() { return handle.borrow(); }

    void giveBack() { handle.returnBorrow(); }
}
