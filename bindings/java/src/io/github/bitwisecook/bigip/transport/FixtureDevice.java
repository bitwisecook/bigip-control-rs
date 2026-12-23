// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.transport;

import java.lang.ref.Cleaner;
import java.nio.charset.StandardCharsets;
import java.util.Arrays;
import java.util.Map;
import java.util.Objects;
import java.util.OptionalLong;
import io.github.bitwisecook.bigip.NativeLibrary;
import io.github.bitwisecook.bigip.NativeText;

/**
 * A device in memory, for tests. It has one pool, and it answers iControl REST as the device does.
 * Give it to {@link Connection#fixture}, or forward the requests of your own exchange to {@link #answer}.
 * Close it, or a cleaner frees it.
 */
public final class FixtureDevice implements AutoCloseable {
    private final NativeHandle handle;
    private final Cleaner.Cleanable cleanable;

    private FixtureDevice(long pointer) {
        handle = new NativeHandle(pointer, Native::free);
        cleanable = NativeHandle.CLEANER.register(this, handle);
    }

    /**
     * Makes a fixture with one pool.
     *
     * @param pool full name of the pool, such as {@code /Common/web}
     * @param members ratio of each member, by full name such as {@code /Common/web1:80}, in order
     * @return the fixture
     * @throws io.github.bitwisecook.bigip.errors.BigipException if a name is not valid
     */
    public static FixtureDevice pool(String pool, Map<String, Long> members) {
        var names = new byte[members.size()][];
        var ratios = new long[members.size()];
        int i = 0;
        for (var member : members.entrySet()) {
            names[i] = NativeText.encode(member.getKey(), "member");
            ratios[i++] = Objects.requireNonNull(member.getValue(), "ratio");
        }
        return new FixtureDevice(Native.pool(NativeText.encode(pool, "pool"), names, ratios));
    }

    /**
     * Returns the native fixture for one call. Only the packages of this binding use it. Give it
     * back with {@link #giveBack}.
     *
     * @return the native pointer
     * @throws IllegalStateException if the fixture is closed
     */
    public long borrow() {
        try {
            return handle.borrow();
        } catch (IllegalStateException closed) {
            throw new IllegalStateException("The fixture device is closed");
        }
    }

    /** Ends a loan of {@link #borrow}. Only the packages of this binding use it. */
    public void giveBack() { handle.returnBorrow(); }

    private <T> T use(java.util.function.LongFunction<T> work) {
        long pointer = borrow();
        try {
            return work.apply(pointer);
        } finally {
            giveBack();
        }
    }

    /**
     * Returns a copy that verifies its transport, so it carries secrets. The copy shares the state
     * of this fixture.
     *
     * @return the copy
     */
    public FixtureDevice verified() { return new FixtureDevice(use(Native::verified)); }

    /**
     * Adds an HTTP monitor.
     *
     * @param name full name of the monitor
     * @param interval interval in seconds
     */
    public void addMonitor(String name, long interval) {
        if (!use(pointer -> Native.addMonitor(pointer, NativeText.encode(name, "monitor"), interval))) {
            throw new IllegalArgumentException("Cannot add the monitor " + name);
        }
    }

    /**
     * Adds an access profile, applied, with a policy of two items: {@code <profile>_ent} with the
     * caption {@code Start}, and {@code <profile>_end} with {@code Allow}. A change of an item is an
     * apply cycle, so with another change it makes a switch.
     *
     * @param profile full name of the access profile, such as {@code /Common/portal}
     */
    public void addPortal(String profile) {
        if (!use(pointer -> Native.addPortal(pointer, NativeText.encode(profile, "profile")))) {
            throw new IllegalArgumentException("Cannot add the portal " + profile);
        }
    }

    /**
     * Adds a virtual server that uses the profile, so traffic uses it.
     *
     * @param virtualServer full name of the virtual server
     * @param profile full name of the profile
     */
    public void serve(String virtualServer, String profile) {
        if (!use(pointer -> Native.serve(pointer, NativeText.encode(virtualServer, "virtual server"),
            NativeText.encode(profile, "profile")))) {
            throw new IllegalArgumentException("Cannot add the virtual server " + virtualServer);
        }
    }

    /**
     * Returns the number of profiles of a virtual server.
     *
     * @param virtualServer full name of the virtual server
     * @return the number of profiles, or 0 if there is no such virtual server
     */
    public long virtualProfiles(String virtualServer) {
        return use(pointer -> Native.virtualProfiles(pointer, NativeText.encode(virtualServer, "virtual server")));
    }

    /** {@return the number of lock and token data groups on the device} */
    public long locks() { return use(Native::locks); }

    /**
     * Returns the ratio of a pool member.
     *
     * @param pool full name of the pool
     * @param member full name of the member
     * @return the ratio, or empty if there is no such member
     */
    public OptionalLong ratio(String pool, String member) {
        long[] value = use(pointer -> Native.ratio(pointer, NativeText.encode(pool, "pool"),
            NativeText.encode(member, "member")));
        return value == null ? OptionalLong.empty() : OptionalLong.of(value[0]);
    }

    /**
     * Tells if a monitor has a password. The fixture never gives the value back.
     *
     * @param monitor full name of the monitor
     * @return true once the monitor has a password
     */
    public boolean hasPassword(String monitor) {
        return use(pointer -> Native.hasPassword(pointer, NativeText.encode(monitor, "monitor")));
    }

    /** {@return the number of commits} */
    public int commits() { return use(Native::commits); }

    /** {@return the number of requests that were not a GET} */
    public long writes() { return use(Native::writes); }

    /**
     * Answers one request that your exchange got from {@link Connection#exchange}. Return the
     * result from {@link Exchange#send}.
     *
     * @param request request that your exchange got
     * @return the response of the fixture, also for an HTTP error status
     * @throws io.github.bitwisecook.bigip.errors.BigipException if the fixture cannot answer
     */
    public RestResponse answer(RestRequest request) {
        Objects.requireNonNull(request, "request");
        var headers = request.headers().entrySet().stream()
            .flatMap(header -> header.getValue().stream().map(value -> new byte[][] {
                NativeText.encode(header.getKey(), "header"), value.getBytes(StandardCharsets.ISO_8859_1)}))
            .flatMap(Arrays::stream)
            .toArray(byte[][]::new);
        var method = NativeText.encode(request.method(), "method");
        var target = NativeText.encode(request.target(), "target");
        var reply = use(device -> Native.exchange(device, method, target, headers, request.body()));
        return new RestResponse((int) (long) (Long) reply[0], (byte[][]) reply[1], (byte[]) reply[2]);
    }

    /** Frees the native memory. */
    @Override
    public void close() { cleanable.clean(); }

    private static final class Native {
        static { NativeLibrary.load(); }

        private static native long pool(byte[] pool, byte[][] names, long[] ratios);
        private static native long verified(long device);
        private static native boolean addMonitor(long device, byte[] name, long interval);
        private static native long[] ratio(long device, byte[] pool, byte[] member);
        private static native boolean addPortal(long device, byte[] profile);
        private static native boolean serve(long device, byte[] virtualServer, byte[] profile);
        private static native long virtualProfiles(long device, byte[] virtualServer);
        private static native long locks(long device);
        private static native boolean hasPassword(long device, byte[] monitor);
        private static native int commits(long device);
        private static native long writes(long device);
        private static native Object[] exchange(long device, byte[] method, byte[] target, byte[][] headers,
                                                byte[] body);
        private static native void free(long device);
    }
}
