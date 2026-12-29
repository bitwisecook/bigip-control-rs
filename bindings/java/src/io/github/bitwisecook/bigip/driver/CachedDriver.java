// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.driver;

import java.time.Duration;
import java.util.Objects;
import io.github.bitwisecook.bigip.NativeText;

/**
 * Keeps the answers of a driver, in memory only. A load can then give data that is not new, which is
 * your choice. It gives no kept answer to a transaction, a readback, an adoption or a recovery, and it
 * keeps no secret and no archive. A write of the adaptor empties it.
 *
 * <pre>{@code
 * var driver = new CachedDriver(new DriverList(rest, tmsh), Duration.ofMinutes(5));
 * }</pre>
 */
public final class CachedDriver extends Driver {
    /** The limit of the memory if you do not give one: 64 MiB. */
    public static final long DEFAULT_MAX_BYTES = 64L << 20;

    private final Driver driver;
    private final Duration maxAge;
    private final long maxBytes;

    /**
     * Makes a cache with a limit of 64 MiB.
     *
     * @param driver any driver, also a list or another cache
     * @param maxAge longest time to keep an answer
     * @throws IllegalArgumentException if the time is negative
     */
    public CachedDriver(Driver driver, Duration maxAge) { this(driver, maxAge, DEFAULT_MAX_BYTES); }

    /**
     * Makes a cache.
     *
     * @param driver any driver, also a list or another cache
     * @param maxAge longest time to keep an answer
     * @param maxBytes approximate limit of the memory. The oldest answers go first
     * @throws IllegalArgumentException if the time is negative or the limit is not positive
     */
    public CachedDriver(Driver driver, Duration maxAge, long maxBytes) {
        super(make(Objects.requireNonNull(driver, "driver"), NativeText.milliseconds(maxAge), maxBytes));
        this.driver = driver;
        this.maxAge = maxAge;
        this.maxBytes = maxBytes;
    }

    private static long make(Driver driver, long maxAge, long maxBytes) {
        if (maxBytes <= 0) throw new IllegalArgumentException("maxBytes must be positive");
        long pointer = driver.borrow();
        try {
            return Native.cached(pointer, maxAge, maxBytes);
        } finally {
            driver.giveBack();
        }
    }

    /** {@return the driver behind the cache} */
    public Driver driver() { return driver; }

    /** {@return the longest time to keep an answer} */
    public Duration maxAge() { return maxAge; }

    /** {@return the approximate limit of the memory, in bytes} */
    public long maxBytes() { return maxBytes; }
}
