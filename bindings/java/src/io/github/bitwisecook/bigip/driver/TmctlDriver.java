// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.driver;

import java.util.Objects;
import java.util.Optional;
import io.github.bitwisecook.bigip.transport.Connection;

/** The tmctl statistics driver. Use alongside a REST or tmsh configuration driver. */
public final class TmctlDriver extends ConnectedDriver {
    /**
     * Makes the driver.
     *
     * @param connection shell connection, such as SSH or the shell over REST
     */
    public TmctlDriver(Connection connection) { this(connection, Optional.empty()); }

    private TmctlDriver(Connection connection, Optional<String> name) { super(connection, name, Native::tmctl); }

    @Override
    public TmctlDriver withName(String name) {
        return new TmctlDriver(connection(), Optional.of(Objects.requireNonNull(name, "name")));
    }
}
