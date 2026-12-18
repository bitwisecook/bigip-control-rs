// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.util.List;

/** A device of an adaptor. More than one thread can use it. */
public final class Device {
    private final AsyncDevice device;

    Device(AsyncDevice device) { this.device = device; }

    /** {@return the authority} */
    public String authority() { return device.authority(); }

    /**
     * Returns the key of an object. No I/O.
     *
     * @param kind catalogue kind, such as {@code ltm/pool}
     * @param path full name, such as {@code /Common/web}
     * @return the key
     * @throws io.github.bitwisecook.bigip.errors.InvalidException if the catalogue has no such kind
     */
    public Key key(String kind, String path) { return device.key(kind, path); }

    /**
     * Loads objects into a view.
     *
     * @param options what to read
     * @return the view
     */
    public View load(LoadOptions options) { return Front.await(device.load(options)); }

    /**
     * Loads every object of a kind.
     *
     * @param kind catalogue kind
     * @return the view
     */
    public View load(String kind) { return load(LoadOptions.kind(kind)); }

    /**
     * Loads objects by key.
     *
     * @param keys keys
     * @return the view
     */
    public View load(Key... keys) { return load(LoadOptions.keys(List.of(keys))); }

    /** {@return a new transaction with a new request ID. No I/O} */
    public Transaction transaction() { return new Transaction(device, device.open(null)); }

    /**
     * Returns a new transaction. No I/O.
     *
     * @param requestId request ID. A second submit with the same ID finds the same run
     * @return the transaction
     */
    public Transaction transaction(String requestId) {
        return new Transaction(device, device.open(io.github.bitwisecook.bigip.NativeText.encode(requestId,
            "request ID")));
    }

    /**
     * Returns a transaction from the stored form of a preview. Qualify reads again.
     *
     * @param stored stored form, from {@link Draft#stored}
     * @return the transaction
     */
    public Transaction restore(String stored) { return new Transaction(device, device.restoreNative(stored)); }
}
