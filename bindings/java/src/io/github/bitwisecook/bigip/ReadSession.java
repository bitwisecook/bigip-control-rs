// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip;

import java.io.IOException;
import java.lang.ref.Cleaner;
import java.math.BigInteger;
import java.nio.file.Path;
import java.util.Arrays;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.Objects;
import java.util.Optional;
import java.util.OptionalInt;
import java.util.TreeMap;

/** A read-only native management session. Use try-with-resources to release it. */
public final class ReadSession implements AutoCloseable, Estate.Reader {
    private final Archive.Handle handle;
    private final Cleaner.Cleanable cleanable;

    Archive.Handle estateHandle() { return handle; }

    /** Availability established by a managed driver. */
    public enum State {
        /** The driver could not establish the requested fields. */ UNKNOWN,
        /** The driver established the requested fields. */ PRESENT,
        /** The driver verified absence. */ ABSENT,
        /** The driver verified absence and an authoritative revision. */ VERSIONED_ABSENT;

        private static State decode(int state) throws IOException {
            return switch (state) {
                case 1 -> UNKNOWN;
                case 2 -> PRESENT;
                case 3 -> ABSENT;
                case 4 -> VERSIONED_ABSENT;
                default -> throw new IOException("Unexpected native observation state");
            };
        }
    }

    /**
     * A native observation whose Java values can outlive the session.
     * @param state availability established by the driver
     * @param value projected fields, if present
     * @param revision revision of a present or versioned absent result
     */
    public record Observation(State state, Optional<Archive.Fields> value, Optional<String> revision) {}

    private ReadSession(long pointer) {
        this.handle = new Archive.Handle(pointer, Archive.Native::freeSession);
        this.cleanable = Archive.CLEANER.register(this, handle);
    }

    /**
     * Bind a native read-only tmsh session. The connection opens on a read.
     * Save the complete example below as {@code BigipTmsh.java} and set
     * {@code BIGIP_HOST}, {@code BIGIP_USERNAME}, {@code BIGIP_PASSWORD} and
     * {@code BIGIP_KNOWN_HOSTS} to the SSH connection settings. Set
     * {@code BIGIP_SSH_PORT} for a custom port.
     * <pre>{@code
     * java --enable-native-access=ALL-UNNAMED -Djava.library.path=packages \
     *   -cp packages/bigip-control-0.1.0.jar BigipTmsh.java /Common/checkout
     * }</pre>
     *
     * {@snippet file="BigipTmsh.java"}
     *
     * @param host management address or hostname
     * @param username SSH account
     * @param password SSH password
     * @param knownHosts path to an OpenSSH known-hosts file
     * @param port SSH port, from 1 to 65535
     * @return the configured session
     * @throws IOException if the native session cannot be bound
     */
    public static ReadSession openSsh(String host, String username, String password, Path knownHosts, int port)
        throws IOException {
        if (port < 1 || port > 65535) throw new IllegalArgumentException("Invalid SSH port");
        byte[] secret = NativeText.encode(password, "password");
        try {
            long pointer = Archive.Native.openSsh(NativeText.encode(host, "host"),
                NativeText.encode(username, "username"), secret,
                NativeText.encode(knownHosts.toString(), "known-hosts path"), port);
            return own(pointer);
        } finally {
            Arrays.fill(secret, (byte) 0);
        }
    }

    private static ReadSession own(long pointer) {
        try {
            return new ReadSession(pointer);
        } catch (RuntimeException | Error failure) {
            Archive.Native.freeSession(pointer);
            throw failure;
        }
    }

    /**
     * Open a read-only iControl REST session with certificate verification.
     * Save the complete example below as {@code BigipRest.java} and set
     * {@code BIGIP_HOST}, {@code BIGIP_USERNAME} and {@code BIGIP_PASSWORD}.
     * Set {@code BIGIP_REST_PORT} for a custom HTTPS port.
     * <pre>{@code
     * java --enable-native-access=ALL-UNNAMED -Djava.library.path=packages \
     *   -cp packages/bigip-control-0.1.0.jar BigipRest.java /Common/checkout
     * }</pre>
     *
     * {@snippet file="BigipRest.java"}
     *
     * @param host management address or hostname
     * @param username HTTPS account
     * @param password HTTPS password
     * @param port HTTPS port, from 1 to 65535
     * @return the identified read-only session
     * @throws IOException if the session cannot establish a device identity
     */
    public static ReadSession openRest(String host, String username, String password, int port)
        throws IOException {
        return openRest(host, username, password, port, true);
    }

    /**
     * Open a read-only iControl REST session with an explicit TLS policy.
     * @param host management address or hostname
     * @param username HTTPS account
     * @param password HTTPS password
     * @param port HTTPS port, from 1 to 65535
     * @param verifyTls whether to verify the server certificate
     * @return the identified read-only session
     * @throws IOException if the session cannot establish a device identity
     */
    public static ReadSession openRest(String host, String username, String password, int port, boolean verifyTls)
        throws IOException {
        return openHttps(host, username, password, port, verifyTls, false);
    }

    /**
     * Open a read-only tmsh session over HTTPS with certificate verification.
     *
     * @param host management address or hostname
     * @param username HTTPS account
     * @param password HTTPS password
     * @param port HTTPS port, from 1 to 65535
     * @return the identified read-only session
     * @throws IOException if the session cannot establish a device identity
     */
    public static ReadSession openTmshOverRest(String host, String username, String password, int port)
        throws IOException {
        return openTmshOverRest(host, username, password, port, true);
    }

    /**
     * Open a read-only tmsh session over HTTPS with an explicit TLS policy.
     * Save this program as {@code BigipTmsh.java}, set
     * {@code BIGIP_HOST}, {@code BIGIP_USERNAME}, {@code BIGIP_PASSWORD} and
     * {@code BIGIP_TMSH_TRANSPORT=rest}, then run
     * <pre>{@code
     * java --enable-native-access=ALL-UNNAMED -Djava.library.path=packages \
     *   -cp packages/bigip-control-0.1.0.jar BigipTmsh.java /Common/checkout
     * }</pre>
     *
     * {@snippet file="BigipTmsh.java"}
     *
     * @param host management address or hostname
     * @param username HTTPS account
     * @param password HTTPS password
     * @param port HTTPS port, from 1 to 65535
     * @param verifyTls whether to verify the server certificate
     * @return the identified read-only session
     * @throws IOException if the session cannot establish a device identity
     */
    public static ReadSession openTmshOverRest(String host, String username, String password,
                                              int port, boolean verifyTls) throws IOException {
        return openHttps(host, username, password, port, verifyTls, true);
    }

    private static ReadSession openHttps(String host, String username, String password, int port,
                                         boolean verifyTls, boolean tmsh) throws IOException {
        if (port < 1 || port > 65535) throw new IllegalArgumentException("Invalid HTTPS port");
        byte[] address = NativeText.encode(host, "host");
        byte[] account = NativeText.encode(username, "username");
        byte[] secret = NativeText.encode(password, "password");
        try {
            return own(tmsh ? Archive.Native.openTmshOverRest(address, account, secret, port, verifyTls) :
                Archive.Native.openRest(address, account, secret, port, verifyTls));
        } finally {
            Arrays.fill(secret, (byte) 0);
        }
    }

    /** Read-only HTTP inspection methods. */
    public enum RestMethod {
        /** Fetch a response. */ GET(1),
        /** Fetch response headers. */ HEAD(2),
        /** Inspect advertised methods. */ OPTIONS(3);

        private final int code;
        RestMethod(int code) { this.code = code; }
    }

    /**
     * Inspect a v21 catalogue route. The result owns its headers and body.
     * @param method read-only HTTP method
     * @param route v21 catalogue route template
     * @param parameters unescaped template parameters in path order
     * @param query unescaped query keys and values
     * @return the native HTTP response, including HTTP error responses
     * @throws IOException if route binding, transport or peer verification fails
     * @throws IllegalStateException if the session has been closed
     */
    public RestResponse inspect(RestMethod method, String route, List<String> parameters,
                                Map<String, String> query) throws IOException {
        Objects.requireNonNull(method, "method");
        var arguments = encodeRequest(route, parameters, query);
        synchronized (handle) {
            if (handle.pointer == 0) throw new IllegalStateException("Read session is closed");
            long response = Archive.Native.inspectRest(handle.pointer, method.code,
                arguments.template(), arguments.keys(), arguments.query());
            try {
                return new RestResponse(Archive.Native.restStatus(response),
                    Archive.Native.restHeaders(response), Archive.Native.restBody(response));
            } finally {
                Archive.Native.freeRest(response);
            }
        }
    }

    /**
     * Sample timing on the appliance bound to this iControl REST session.
     *
     * {@snippet file="BigipSampleTiming.java"}
     *
     * @param rule qualified rule path
     * @return the verified device and owned counters
     * @throws TimingSample.ReadException if the read or appliance verification fails
     * @throws IllegalStateException if the session has been closed
     */
    public TimingSample sampleRuleTiming(String rule) throws TimingSample.ReadException {
        synchronized (handle) {
            if (handle.pointer == 0) throw new IllegalStateException("Read session is closed");
            return RuleTiming.sample(handle.pointer, rule);
        }
    }

    /**
     * Sample both legs of connections to a listener port using native REST.
     *
     * {@snippet file="BigipSampleConnections.java"}
     *
     * @param listenerPort listener port from 0 to 65535
     * @return the verified device and owned connection table
     * @throws ConnectionSample.ReadException if the read or appliance verification fails
     * @throws IllegalStateException if the session has been closed
     * @throws IllegalArgumentException if the listener port is outside the unsigned 16-bit range
     */
    public ConnectionSample sampleConnections(int listenerPort) throws ConnectionSample.ReadException {
        if (listenerPort < 0 || listenerPort > 65535) throw new IllegalArgumentException("Invalid listener port");
        synchronized (handle) {
            if (handle.pointer == 0) throw new IllegalStateException("Read session is closed");
            return ConnectionSample.read(handle.pointer, listenerPort);
        }
    }

    /**
     * Bind a v21 template and query to an encoded target without a connection.
     * Save the complete example as {@code BigipRestTarget.java} and run
     * it with the native library on {@code java.library.path}.
     * <pre>{@code
     * java --enable-native-access=ALL-UNNAMED -Djava.library.path=packages \
     *   -cp packages/bigip-control-0.1.0.jar BigipRestTarget.java /Common/app/pool
     * }</pre>
     *
     * {@snippet file="BigipRestTarget.java"}
     *
     * @param route v21 catalogue route template
     * @param parameters unescaped template parameters in path order
     * @param query unescaped query keys and values
     * @return the encoded origin-relative request target
     * @throws IOException if the template or parameters cannot be bound
     */
    public static String restRequestTarget(String route, List<String> parameters,
                                           Map<String, String> query) throws IOException {
        var arguments = encodeRequest(route, parameters, query);
        return NativeText.decode(Archive.Native.restRequestTarget(
            arguments.template(), arguments.keys(), arguments.query()));
    }

    private record RequestArguments(byte[] template, byte[][] keys, byte[][] query) {}

    private static RequestArguments encodeRequest(String route, List<String> parameters,
                                                   Map<String, String> query) {
        byte[] template = NativeText.encode(route, "route template");
        var keys = parameters.stream().map(value -> NativeText.encode(value, "route parameter"))
            .toArray(byte[][]::new);
        var entries = new byte[Math.multiplyExact(query.size(), 2)][];
        int i = 0;
        for (var entry : new TreeMap<>(query).entrySet()) {
            entries[i++] = NativeText.encode(entry.getKey(), "query name");
            entries[i++] = NativeText.encode(entry.getValue(), "query value");
        }
        return new RequestArguments(template, keys, entries);
    }

    /**
     * Read selected managed fields of one partition-qualified object.
     * @param kind object kind
     * @param name qualified object path
     * @param fields managed field names
     * @return observed fields, availability and revision
     * @throws IOException if the native read fails
     * @throws IllegalStateException if the session has been closed
     */
    public Observation observe(Archive.Kind kind, String name, String... fields) throws IOException {
        Objects.requireNonNull(kind, "kind");
        var selected = Archive.selectFields(fields);
        synchronized (handle) {
            if (handle.pointer == 0) throw new IllegalStateException("Read session is closed");
            long read = Archive.Native.readSession(handle.pointer, kind.code,
                NativeText.encode(name, "object path"), selected);
            try {
                return new Observation(State.decode(Archive.Native.state(read)),
                    Archive.readFields(read), Archive.readRevision(read));
            } finally {
                Archive.Native.freeRead(read);
            }
        }
    }

    /**
     * A configured member and its resolved endpoint, if available.
     * @param name fully qualified member name
     * @param endpoint endpoint with address, port and route domain when known
     */
    public record PoolMember(String name, Optional<Endpoint> endpoint) {}

    /**
     * Read the configured members of a qualified LTM pool. An empty list means
     * the driver verified that the pool has no members.
     * Save the complete example as {@code BigipPoolMembers.java}. Set
     * {@code BIGIP_HOST}, {@code BIGIP_USERNAME} and {@code BIGIP_PASSWORD} and run
     * <pre>{@code
     * java --enable-native-access=ALL-UNNAMED -Djava.library.path=packages \
     *   -cp packages/bigip-control-0.1.0.jar BigipPoolMembers.java /Tenant/Apps/backend
     * }</pre>
     *
     * {@snippet file="BigipPoolMembers.java"}
     *
     * @param name qualified pool path
     * @return the configured members in the order reported by the driver
     * @throws IOException if the driver cannot establish the member list
     * @throws IllegalStateException if the session has been closed
     */
    public List<PoolMember> poolMembers(String name) throws IOException {
        var observation = observe(Archive.Kind.POOL, name, "member_endpoints");
        var fields = observation.value().orElseThrow(() ->
            new IOException("Pool members are unavailable for " + name + " (" + observation.state() + ")"));
        return decodePoolMembers(fields.field("member_endpoints"));
    }

    /** Selection mode of the configured monitor policy. */
    public enum MonitorMode {
        /** Inherit the configured default. */ INHERIT,
        /** No monitors are configured. */ DISABLED,
        /** Every configured monitor is required. */ ALL_OF,
        /** A configured quorum of monitors is required. */ AT_LEAST
    }

    /**
     * Portable monitor policy.
     * @param mode how the policy selects monitors
     * @param minimum quorum when the mode is AT_LEAST
     * @param monitors ordered list of qualified monitor paths
     */
    public record PoolMonitorPolicy(MonitorMode mode, OptionalInt minimum, List<String> monitors) {
        /** Make an immutable list of monitor paths. */
        public PoolMonitorPolicy { monitors = List.copyOf(monitors); }
    }

    /**
     * Members, monitor policy and revision from one pool observation.
     * @param revision driver-confirmed observation revision
     * @param members configured pool members in reported order
     * @param monitorPolicy portable monitor policy
     */
    public record PoolReadback(String revision, List<PoolMember> members, PoolMonitorPolicy monitorPolicy) {
        /** Make an immutable list of pool members. */
        public PoolReadback { members = List.copyOf(members); }
    }

    /**
     * Read members and monitor policy together. The REST driver rechecks the
     * pool generation and policy around the paged members read. Run the
     * {@link #poolMembers(String) pool example} with {@code --with-monitor}.
     *
     * @param name qualified pool path
     * @return the configured members, monitor policy and revision
     * @throws IOException if the driver cannot establish the configuration
     * @throws IllegalStateException if the session has been closed
     */
    public PoolReadback poolConfiguration(String name) throws IOException {
        var observation = observe(Archive.Kind.POOL, name, "member_endpoints", "monitor_policy");
        if (observation.value().isEmpty() || observation.revision().isEmpty()) {
            throw new IOException("Pool configuration is unavailable for " + name + " (" + observation.state() + ")");
        }
        var fields = observation.value().orElseThrow();
        var policy = fields.field("monitor_policy").object();
        var mode = MonitorMode.valueOf(policy.field("mode").text().toUpperCase(Locale.ROOT));
        var minimum = policy.values().get("minimum");
        var monitors = policy.values().get("monitors");
        return new PoolReadback(observation.revision().orElseThrow(), decodePoolMembers(fields.field("member_endpoints")),
            new PoolMonitorPolicy(mode, minimum == null ? OptionalInt.empty() : OptionalInt.of(minimum.number().intValueExact()),
                monitors == null ? List.of() : monitors.elements().stream().map(Archive.Value::text).toList()));
    }

    private static List<PoolMember> decodePoolMembers(Archive.Value rows) {
        return rows.elements().stream().map(value -> {
            var member = value.object();
            var endpoint = member.field("endpoint");
            return new PoolMember(member.field("name").text(),
                endpoint == Archive.NullValue.INSTANCE ? Optional.empty() : Optional.of(Endpoint.parse(endpoint.text())));
        }).toList();
    }

    /**
     * Listener and qualified links from one virtual-server observation.
     * @param revision driver-confirmed observation revision
     * @param destination typed listener endpoint
     * @param pool qualified default pool path when configured
     * @param rules qualified iRule paths in attachment order
     */
    public record VirtualReadback(String revision, Endpoint destination, Optional<String> pool, List<String> rules) {
        /** Make an immutable list of iRule paths. */
        public VirtualReadback { rules = List.copyOf(rules); }
    }

    /**
     * Read the listener, default pool and ordered iRules with one revision.
     * Save this program as {@code BigipVirtualConfiguration.java}, set
     * {@code BIGIP_HOST}, {@code BIGIP_USERNAME} and {@code BIGIP_PASSWORD} and run
     * <pre>{@code
     * java --enable-native-access=ALL-UNNAMED -Djava.library.path=packages \
     *   -cp packages/bigip-control-0.1.0.jar BigipVirtualConfiguration.java /Common/frontend
     * }</pre>
     *
     * {@snippet file="BigipVirtualConfiguration.java"}
     *
     * @param name qualified virtual server path
     * @return the configured listener and links with their revision
     * @throws IOException if the driver cannot establish the configuration
     * @throws IllegalStateException if the session has been closed
     */
    public VirtualReadback virtualConfiguration(String name) throws IOException {
        var observation = observe(Archive.Kind.VIRTUAL_SERVER, name, "destination", "pool", "rule_paths");
        if (observation.value().isEmpty() || observation.revision().isEmpty()) {
            throw new IOException("Virtual configuration is unavailable for " + name + " (" + observation.state() + ")");
        }
        var values = observation.value().orElseThrow();
        var pool = values.field("pool");
        return new VirtualReadback(observation.revision().orElseThrow(),
            Endpoint.parse(values.field("destination").text()),
            pool == Archive.NullValue.INSTANCE ? Optional.empty() : Optional.of(pool.text()),
            values.field("rule_paths").elements().stream().map(Archive.Value::text).toList());
    }

    /**
     * Configured probe timing in seconds from one monitor observation.
     * @param revision driver-confirmed observation revision
     * @param interval configured probe interval
     * @param timeout configured failure timeout
     */
    public record MonitorTiming(String revision, BigInteger interval, BigInteger timeout) {}

    /**
     * Read a monitor's interval and timeout together. REST and tmsh support
     * qualified TCP monitors. The result retains both unsigned durations
     * at full width.
     * Save this program as {@code BigipMonitorTiming.java}, set
     * {@code BIGIP_HOST}, {@code BIGIP_USERNAME} and {@code BIGIP_PASSWORD} and run
     * <pre>{@code
     * java --enable-native-access=ALL-UNNAMED -Djava.library.path=packages \
     *   -cp packages/bigip-control-0.1.0.jar BigipMonitorTiming.java /Common/tcp-check
     * }</pre>
     *
     * {@snippet file="BigipMonitorTiming.java"}
     *
     * @param name qualified monitor path
     * @return the configured probe timing with its revision
     * @throws IOException if the driver cannot establish both durations
     * @throws IllegalStateException if the session has been closed
     */
    public MonitorTiming monitorTiming(String name) throws IOException {
        var observation = observe(Archive.Kind.MONITOR, name, "interval", "timeout");
        if (observation.value().isEmpty() || observation.revision().isEmpty()) {
            throw new IOException("Monitor timing is unavailable for " + name + " (" + observation.state() + ")");
        }
        var values = observation.value().orElseThrow();
        return new MonitorTiming(observation.revision().orElseThrow(),
            values.field("interval").number(), values.field("timeout").number());
    }

    /** Release the session. Repeated calls are safe. */
    @Override public void close() {
        handle.run();
        cleanable.clean();
    }
}
