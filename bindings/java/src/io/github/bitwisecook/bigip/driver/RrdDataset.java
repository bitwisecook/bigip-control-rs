// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.driver;

/** One fixed BIG-IP round-robin database (RRD). */
public enum RrdDataset {
    /** CPU ratio and idle time. */
    CPU(0),
    /** TMM memory size and use. */
    MEMORY(1),
    /** Inbound and outbound throughput. */
    THROUGHPUT(2),
    /** Client- and server-side connections. */
    CONNECTIONS(3);

    private final int code;

    RrdDataset(int code) { this.code = code; }

    int code() { return code; }
}
