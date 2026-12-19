// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.driver;

import io.github.bitwisecook.bigip.transport.Connection;

/**
 * The archive driver over a connection: a UCS, an SCF or a QKView. It is read-only, and it is not
 * part of a list of drivers.
 *
 * <pre>{@code
 * var archive = new ArchiveDriver(Connection.file(Path.of("east-a.ucs")));
 * }</pre>
 */
public final class ArchiveDriver extends Driver {
    /**
     * Makes the driver.
     *
     * @param connection a file or bytes
     * @throws io.github.bitwisecook.bigip.errors.BigipException if the connection does not carry it
     */
    public ArchiveDriver(Connection connection) { super(connection, Native::archive); }
}
