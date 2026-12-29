// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.driver;

import io.github.bitwisecook.bigip.transport.Connection;

/** The tmctl statistics driver. Use alongside a REST or tmsh configuration driver. */
public final class TmctlDriver extends Driver {
    /**
     * Makes the driver.
     *
     * @param connection shell connection, such as SSH or the shell over REST
     */
    public TmctlDriver(Connection connection) { super(connection, Native::tmctl); }
}
