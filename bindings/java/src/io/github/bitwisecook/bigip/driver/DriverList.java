// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.driver;

import java.util.List;

/**
 * Makes one driver from drivers that reach the same device, in order. A read uses the first driver
 * that answers, and the next one gives the fields that the first does not give. A write goes through
 * the first driver that can carry it. The list makes sure that all of them reach one device.
 *
 * <pre>{@code
 * var both = new DriverList(rest, tmsh);
 * }</pre>
 */
public final class DriverList extends Driver {
    private final List<Driver> drivers;

    /**
     * Makes a list.
     *
     * @param drivers drivers in order, also caches or other lists
     * @throws IllegalArgumentException if there is no driver
     */
    public DriverList(Driver... drivers) { this(List.of(drivers)); }

    /**
     * Makes a list.
     *
     * @param drivers drivers in order, also caches or other lists
     * @throws IllegalArgumentException if there is no driver
     */
    public DriverList(List<? extends Driver> drivers) {
        // The copy comes first, so that another thread cannot change the list during the native call.
        this(List.<Driver>copyOf(drivers), true);
    }

    private DriverList(List<Driver> drivers, boolean copied) {
        super(make(drivers));
        this.drivers = drivers;
    }

    private static long make(List<Driver> drivers) {
        if (drivers.isEmpty()) throw new IllegalArgumentException("A list of drivers needs a driver");
        var pointers = new long[drivers.size()];
        int borrowed = 0;
        try {
            for (var driver : drivers) {
                pointers[borrowed] = driver.borrow();
                borrowed++;
            }
            return Native.list(pointers);
        } finally {
            for (var driver : drivers.subList(0, borrowed)) driver.giveBack();
        }
    }

    /** {@return the drivers in order} */
    public List<Driver> drivers() { return drivers; }
}
