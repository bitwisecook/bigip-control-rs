// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.lang.ref.Cleaner;
import java.util.List;
import java.util.Objects;
import java.util.concurrent.Executor;
import io.github.bitwisecook.bigip.NativeText;

/**
 * The async form of {@link Device}. {@link #key} and {@link #transaction} do no I/O, so they are
 * sync. More than one thread can use a device.
 */
public final class AsyncDevice {
    final Front.Handle handle;
    private final Cleaner.Cleanable cleanable;
    private final String authority;
    final Executor executor;

    AsyncDevice(long pointer, String authority, Executor executor) {
        handle = new Front.Handle("device", pointer, Front.Native::deviceFree);
        cleanable = Front.own(this, handle);
        this.authority = authority;
        this.executor = executor;
    }

    /** {@return the authority} */
    public String authority() { return authority; }

    /**
     * Returns the key of an object. No I/O.
     *
     * @param kind catalogue kind, such as {@code ltm/pool}
     * @param path full name, such as {@code /Common/web}
     * @return the key
     * @throws io.github.bitwisecook.bigip.errors.InvalidException if the catalogue has no such kind
     */
    public Key key(String kind, String path) {
        var kindText = NativeText.encode(kind, "kind");
        var pathText = NativeText.encode(path, "path");
        var parts = handle.use(pointer -> Front.Native.deviceKey(pointer, kindText, pathText));
        return new Key(Front.text(parts[0]), Front.text(parts[1]));
    }

    /**
     * Loads objects into a view.
     *
     * @param options what to read
     * @return the view
     */
    public BigipFuture<View> load(LoadOptions options) {
        Objects.requireNonNull(options, "options");
        var kind = options.kind().map(text -> NativeText.encode(text, "kind")).orElse(null);
        var kinds = Front.texts(options.keys().stream().map(Key::kind).toList(), "kind");
        var names = Front.texts(options.keys().stream().map(Key::name).toList(), "name");
        var follow = Front.texts(options.follow(), "link path");
        boolean whole = options.whole();
        return Front.start(executor, call -> Front.view(
            handle.use(pointer -> Front.Native.deviceLoad(pointer, kind, kinds, names, follow, whole, call))));
    }

    /**
     * Loads every object of a kind.
     *
     * @param kind catalogue kind
     * @return the view
     */
    public BigipFuture<View> load(String kind) { return load(LoadOptions.kind(kind)); }

    /**
     * Loads objects by key.
     *
     * @param keys keys
     * @return the view
     */
    public BigipFuture<View> load(Key... keys) { return load(LoadOptions.keys(List.of(keys))); }

    /** {@return a new transaction with a new request ID. No I/O} */
    public AsyncTransaction transaction() { return new AsyncTransaction(this, open(null)); }

    /**
     * Returns a new transaction. No I/O.
     *
     * @param requestId request ID. A second submit with the same ID finds the same run
     * @return the transaction
     */
    public AsyncTransaction transaction(String requestId) {
        return new AsyncTransaction(this, open(NativeText.encode(requestId, "request ID")));
    }

    /**
     * Returns a transaction from the stored form of a preview. Qualify reads again.
     *
     * @param stored stored form, from {@link Draft#stored}
     * @return the transaction
     */
    public AsyncTransaction restore(String stored) { return new AsyncTransaction(this, restoreNative(stored)); }

    long open(byte[] requestId) { return handle.use(pointer -> Front.Native.deviceTransaction(pointer, requestId)); }

    long restoreNative(String stored) {
        var text = NativeText.encode(stored, "stored preview");
        return handle.use(pointer -> Front.Native.deviceRestore(pointer, text));
    }
}
