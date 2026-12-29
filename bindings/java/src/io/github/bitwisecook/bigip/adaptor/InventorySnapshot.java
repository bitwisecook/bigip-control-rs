// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.lang.ref.Cleaner;
import java.time.Instant;
import java.util.Map;
import java.util.Optional;
import java.util.concurrent.CompletableFuture;
import io.github.bitwisecook.bigip.NativeLibrary;
import io.github.bitwisecook.bigip.NativeText;

/** One immutable discovery snapshot. A scan can outlive the snapshot. */
public final class InventorySnapshot implements AutoCloseable {
    private final String authority;
    private final String member;
    private final String version;
    private final String build;
    private final Instant readAt;
    private final NativeMemory handle;
    private final Cleaner.Cleanable cleanable;

    private InventorySnapshot(long pointer, Object[] identity) {
        authority = FromNative.text(identity[0]);
        member = FromNative.text(identity[1]);
        version = FromNative.text(identity[2]);
        build = FromNative.text(identity[3]);
        readAt = Instant.ofEpochMilli(FromNative.number(identity[4]));
        handle = new NativeMemory("inventory snapshot", pointer, Native::snapshotFree);
        cleanable = NativeMemory.own(this, handle);
    }

    /** {@return the configuration authority} */
    public String authority() { return authority; }
    /** {@return the verified physical member} */
    public String member() { return member; }
    /** {@return the verified software version} */
    public String version() { return version; }
    /** {@return the verified software build} */
    public String build() { return build; }
    /** {@return the start time of the oldest capture} */
    public Instant readAt() { return readAt; }

    /**
     * Looks up an exact observation without contacting the device.
     * @param key object or part key
     * @return the observation if captured
     */
    public Optional<Observation> observation(Key key) {
        var bytes = ToNative.key(key);
        return handle.use(pointer -> Optional.ofNullable(Native.observation(pointer, bytes))
            .map(row -> FromNative.observation(row, Map.of())));
    }

    /** State of a direct configuration link in the captured view. */
    public enum LinkState {
        /** The target is present. */ RESOLVED,
        /** The field is unset. */ NOT_CONFIGURED,
        /** The target is known to be absent. */ NOT_FOUND,
        /** Insufficient evidence to resolve the link. */ NOT_LOADED
    }

    /**
     * A direct link result.
     * @param state evidence state
     * @param target captured target
     */
    public record Link(LinkState state, Optional<Observation> target) {}

    /**
     * Follows a direct configuration link without contacting the device.
     * @param key source key
     * @param field field of the source
     * @return target evidence
     */
    public Link link(Key key, String field) {
        var bytes = ToNative.key(key);
        var name = NativeText.encode(field, "inventory link field");
        return handle.use(pointer -> {
            var result = Native.link(pointer, bytes, name);
            return new Link(LinkState.values()[(int) FromNative.number(result[0])],
                Optional.ofNullable(result[1]).map(row -> FromNative.observation(row, Map.of())));
        });
    }

    /**
     * Indexes a local query without contacting the device.
     * @param query selection against this snapshot
     * @return an owned scan
     */
    public CompletableFuture<InventoryScan> scan(InventoryScan.Query query) {
        var kind = NativeText.encode(query.kind(), "inventory kind");
        var partition = query.partition().map(value -> NativeText.encode(value, "inventory partition")).orElse(null);
        var fields = query.fields().map(names -> names.stream()
            .map(name -> NativeText.encode(name, "inventory field")).toArray(byte[][]::new)).orElse(null);
        return NativeCall.start(NativeCall.DIRECT, call -> handle.use(pointer ->
            new InventoryScan(Native.scan(pointer, kind, partition, fields, call))), InventoryScan::close);
    }

    /**
     * Searches this revision locally. The returned scan owns its continuation scope.
     * @param query typed predicates over pinned observations
     * @return an owned scan
     */
    public CompletableFuture<InventoryScan> search(InventorySearch query) {
        var document = query.encode();
        return NativeCall.start(NativeCall.DIRECT, call -> handle.use(pointer ->
            new InventoryScan(Native.search(pointer, document, call))), InventoryScan::close);
    }

    /** Releases the snapshot. */
    @Override public void close() { cleanable.clean(); }

    static final class Native {
        static { NativeLibrary.load(); }

        static native void snapshotFree(long pointer);
        static native Object observation(long snapshot, byte[][] key);
        static native Object[] link(long snapshot, byte[][] key, byte[] field);
        static native long search(long snapshot, byte[] document, long call);
        static native long scan(long snapshot, byte[] kind, byte[] partition, byte[][] fields, long call);
    }
}
