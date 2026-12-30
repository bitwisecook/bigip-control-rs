// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.lang.ref.Cleaner;
import java.util.List;
import java.util.concurrent.CompletableFuture;
import io.github.bitwisecook.bigip.NativeLibrary;
import io.github.bitwisecook.bigip.NativeText;

/** A fixed capture plan and the REST connection to its verified physical member. */
public final class InventorySet implements AutoCloseable {
    /**
     * One exact collection in the original plan.
     * @param kind catalogue kind
     * @param partition exact partition
     */
    public record Scope(String kind, String partition) {}

    private final NativeMemory handle;
    private final Cleaner.Cleanable cleanable;

    private InventorySet(long pointer) {
        handle = new NativeMemory("inventory set", pointer, Native::setFree);
        cleanable = NativeMemory.own(this, handle);
    }

    /**
     * Rereads selected collections with their original projections and budgets.
     * A failed or cancelled native wait leaves the previous revision intact.
     * An empty selection makes no device request. Concurrent calls may receive
     * a busy error while refresh is in progress.
     * @param scopes collections affected by the refresh
     * @return a future completed when the refresh has settled
     */
    public CompletableFuture<Void> refresh(List<Scope> scopes) {
        var selection = List.copyOf(scopes);
        var encoded = new byte[Math.multiplyExact(selection.size(), 2)][];
        for (int i = 0; i < selection.size(); i++) {
            var scope = selection.get(i);
            encoded[2 * i] = NativeText.encode(scope.kind(), "inventory kind");
            encoded[2 * i + 1] = NativeText.encode(scope.partition(), "inventory partition");
        }
        return NativeCall.start(NativeCall.DIRECT, call -> handle.use(pointer -> {
            Native.refresh(pointer, encoded, call);
            return null;
        }));
    }

    /**
     * Opens a pinned snapshot for local queries, without contacting the device.
     * @return an owned snapshot that can outlive the set
     */
    public CompletableFuture<InventorySnapshot> snapshot() {
        return NativeCall.start(NativeCall.DIRECT,
            call -> handle.use(pointer -> Native.snapshot(pointer, call)), InventorySnapshot::close);
    }

    /**
     * Copies one collection's retained observations and capture time without contacting the device.
     * @param scope exact scope of a captured collection
     * @return the owned collection evidence
     */
    public RestInventory projection(Scope scope) {
        var kind = NativeText.encode(scope.kind(), "inventory kind");
        var partition = NativeText.encode(scope.partition(), "inventory partition");
        return handle.use(pointer -> Native.projection(pointer, kind, partition));
    }

    /** Releases the set. Existing snapshots and projections remain usable. */
    @Override public void close() { cleanable.clean(); }

    static final class Native {
        static { NativeLibrary.load(); }

        static native void setFree(long pointer);
        static native void refresh(long set, byte[][] scopes, long call);
        static native InventorySnapshot snapshot(long set, long call);
        static native RestInventory projection(long set, byte[] kind, byte[] partition);
    }
}
