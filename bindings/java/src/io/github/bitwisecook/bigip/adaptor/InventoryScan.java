// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.lang.ref.Cleaner;
import java.util.Arrays;
import java.util.List;
import java.util.Map;
import java.util.Objects;
import java.util.Optional;
import java.util.concurrent.CompletableFuture;
import io.github.bitwisecook.bigip.NativeLibrary;

/** An owned, local query over a pinned view. */
public final class InventoryScan implements AutoCloseable {
    /**
     * A selection against one snapshot.
     * @param kind catalogue kind
     * @param partition partition selector, or empty to include all observed partitions
     * @param fields empty optional for all observed fields, or an empty list for identity and provenance only
     */
    public record Query(String kind, Optional<String> partition, Optional<List<String>> fields) {
        /** Keeps an immutable copy of the selection. */
        public Query {
            Objects.requireNonNull(kind, "kind");
            Objects.requireNonNull(partition, "partition");
            fields = fields.map(List::copyOf);
        }

        /**
         * A query for all observed fields and partitions of a kind.
         * @param kind catalogue kind
         */
        public Query(String kind) { this(kind, Optional.empty(), Optional.empty()); }
    }

    /** A continuation tied to exactly one scan. */
    public static final class Cursor implements AutoCloseable {
        private final NativeMemory handle;
        private final Cleaner.Cleanable cleanable;

        private Cursor(long pointer) {
            handle = new NativeMemory("inventory cursor", pointer, Native::cursorFree);
            cleanable = NativeMemory.own(this, handle);
        }

        /** Releases the continuation. */
        @Override public void close() { cleanable.clean(); }
    }

    /**
     * Owned observations and a continuation.
     * @param rows observations copied from the page
     * @param next empty when the local scan is exhausted
     */
    public record Page(List<Observation> rows, Optional<Cursor> next) implements AutoCloseable {
        /** Keeps an immutable copy of the observations. */
        public Page { rows = List.copyOf(rows); }
        /** Releases the continuation. Rows stay readable. */
        @Override public void close() { next.ifPresent(Cursor::close); }
    }

    private final NativeMemory handle;
    private final Cleaner.Cleanable cleanable;

    InventoryScan(long pointer) {
        handle = new NativeMemory("inventory scan", pointer, Native::scanFree);
        cleanable = NativeMemory.own(this, handle);
    }

    /** {@return whether the source proved coverage of this query} */
    public boolean hasCoverage() { return handle.use(Native::hasCoverage); }

    /**
     * Compares pinned revisions. A cursor can only resume its original scan.
     * @param other scan to compare
     * @return whether the two scans see the same revision
     */
    public boolean sharesRevision(InventoryScan other) {
        return handle.use(first -> other.handle.use(second -> Native.sharesRevision(first, second)));
    }

    /**
     * Reads the first page without contacting the device.
     * @param limit positive maximum number of rows
     * @return the page
     */
    public CompletableFuture<Page> page(int limit) { return page(limit, null); }

    /**
     * Continues a scan. A failed or cancelled wait leaves the cursor usable for retry.
     * @param limit positive maximum number of rows
     * @param after cursor for this scan, or null to start at the beginning
     * @return the page
     */
    public CompletableFuture<Page> page(int limit, Cursor after) {
        if (limit <= 0) throw new IllegalArgumentException("An inventory page limit must be positive");
        return NativeCall.start(NativeCall.DIRECT, call -> handle.use(pointer ->
            after == null ? Native.page(pointer, limit, 0, call)
                : after.handle.use(cursor -> Native.page(pointer, limit, cursor, call))), Page::close);
    }

    private static Page decode(Object[] rows, long continuation) {
        var observations = Arrays.stream(rows).map(row -> FromNative.observation(row, Map.of())).toList();
        return new Page(observations, continuation == 0 ? Optional.empty() : Optional.of(new Cursor(continuation)));
    }

    /** Releases the scan. Copied rows stay readable. */
    @Override public void close() { cleanable.clean(); }

    static final class Native {
        static { NativeLibrary.load(); }

        static native void scanFree(long pointer);
        static native void cursorFree(long pointer);
        static native boolean hasCoverage(long pointer);
        static native boolean sharesRevision(long first, long second);
        static native Page page(long scan, int limit, long after, long call);
    }
}
