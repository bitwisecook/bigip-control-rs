// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.driver;

import java.util.Objects;
import java.util.Optional;
import io.github.bitwisecook.bigip.transport.Connection;

/**
 * The iControl REST driver over a connection, for reads and writes.
 *
 * <pre>{@code
 * var https = Connection.https("bigip.example:443", "admin");
 * var rest = new RestDriver(https).withTmui(new TmuiDriver(https));
 * }</pre>
 */
public final class RestDriver extends Driver {
    private final Optional<TmuiDriver> tmui;

    /**
     * Makes the driver.
     *
     * @param connection connection with iControl REST, such as HTTPS, an exchange or the fixture
     * @throws io.github.bitwisecook.bigip.errors.BigipException if the connection does not carry it
     */
    public RestDriver(Connection connection) { this(connection, Optional.empty()); }

    private RestDriver(Connection connection, Optional<TmuiDriver> tmui) {
        super(connection, Native::rest);
        this.tmui = tmui;
        tmui.ifPresent(this::set);
    }

    /**
     * Returns a copy with the tmui driver of the same device, for the items that only the
     * Configuration utility writes.
     *
     * @param tmui tmui driver
     * @return the new driver
     */
    public RestDriver withTmui(TmuiDriver tmui) {
        return new RestDriver(connection(), Optional.of(Objects.requireNonNull(tmui, "tmui")));
    }

    /** {@return the tmui driver, if there is one} */
    public Optional<TmuiDriver> tmui() { return tmui; }
}
