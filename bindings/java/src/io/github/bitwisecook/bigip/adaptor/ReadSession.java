// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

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
import io.github.bitwisecook.bigip.NativeText;
import io.github.bitwisecook.bigip.driver.Declared;
import io.github.bitwisecook.bigip.driver.Tmsh;
import io.github.bitwisecook.bigip.model.Endpoint;
import io.github.bitwisecook.bigip.profile.ConnectionSample;
import io.github.bitwisecook.bigip.profile.RuleTiming;
import io.github.bitwisecook.bigip.profile.TimingSample;
import io.github.bitwisecook.bigip.secret.SecretException;
import io.github.bitwisecook.bigip.secret.SecretResolver;
import io.github.bitwisecook.bigip.secret.SecretState;
import io.github.bitwisecook.bigip.secret.SecretToken;
import io.github.bitwisecook.bigip.transport.Exchange;
import io.github.bitwisecook.bigip.transport.NativeExchange;
import io.github.bitwisecook.bigip.transport.NativeHandle;
import io.github.bitwisecook.bigip.transport.RestResponse;
import io.github.bitwisecook.bigip.transport.SessionWriter;

/**
 * Connection that reads a device. Only {@link #writeSecret} changes it. The session uses native
 * memory, thus use it in a try-with-resources statement.
 */
public final class ReadSession implements AutoCloseable, Estate.Reader {
    private final NativeHandle handle;
    private final Cleaner.Cleanable cleanable;
    /** Null if the session has no resolver. */
    private final SessionWriter writer;

    NativeHandle estateHandle() { return handle; }

    /**
     * State of an observation. No driver reports absence: if it does not find an object, the
     * state is {@code UNKNOWN} or the read fails.
     */
    public enum State {
        /** The driver did not establish the fields. */ UNKNOWN,
        /** The driver established the fields. */ PRESENT,
        /** The driver confirmed that the object does not exist. */ ABSENT,
        /**
         * The driver confirmed that the object does not exist, and the authority gave a
         * revision for its absence.
         */
        VERSIONED_ABSENT;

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
     * Result of one object read. It stays valid after the session closes.
     * @param state state of the observation
     * @param value fields, if the state is PRESENT
     * @param revision revision, if the state has one
     */
    public record Observation(State state, Optional<Archive.Fields> value, Optional<String> revision) {}

    private ReadSession(long pointer, SessionWriter writer) {
        this.writer = writer;
        this.handle = new NativeHandle(pointer, Archive.Native::freeSession);
        this.cleanable = NativeHandle.CLEANER.register(this, handle);
    }

    /**
     * Makes a tmsh session over SSH. The connection opens at the first read.
     *
     * <p>Save the example as {@code BigipTmsh.java}. Set {@code BIGIP_HOST},
     * {@code BIGIP_USERNAME}, {@code BIGIP_PASSWORD} and {@code BIGIP_KNOWN_HOSTS}. If
     * the SSH port is not 22, set {@code BIGIP_SSH_PORT}. Then run
     * <pre>{@code
     * java --enable-native-access=ALL-UNNAMED -Djava.library.path=packages \
     *   -cp packages/bigip-control-0.1.0.jar BigipTmsh.java /Common/checkout
     * }</pre>
     *
     * {@snippet file="driver/BigipTmsh.java"}
     *
     * @param host management address or DNS name
     * @param username SSH account
     * @param password SSH password
     * @param knownHosts path of an OpenSSH known-hosts file, which must contain the
     *     host key
     * @param port SSH port, from 1 to 65535
     * @return the session
     * @throws IOException if the library cannot make the session
     * @deprecated Use {@link Adaptor#open(java.util.Map, Providers)} with a driver of
     *     {@link io.github.bitwisecook.bigip.driver} for each authority, and
     *     {@code adaptor.device(authority)} with {@code device.load}. Errors are the unchecked
     *     {@link io.github.bitwisecook.bigip.errors.BigipException}. This method goes in a later
     *     minor version.
     */
    @Deprecated(since = "0.2.0", forRemoval = true)
    public static ReadSession openSsh(String host, String username, String password, Path knownHosts, int port)
        throws IOException {
        return makeSsh(host, username, password, knownHosts, port, null);
    }

    /**
     * Makes a tmsh session over SSH that can write secrets. The connection opens at the first read.
     *
     * @param host management address or DNS name
     * @param username SSH account
     * @param password SSH password
     * @param knownHosts path of an OpenSSH known-hosts file, which must contain the
     *     host key
     * @param port SSH port, from 1 to 65535
     * @param secrets resolver for {@link #writeSecret}
     * @return the session
     * @throws IOException if the library cannot make the session
     * @deprecated Use {@link Adaptor#open(java.util.Map, Providers)} with a driver of
     *     {@link io.github.bitwisecook.bigip.driver} for each authority, and
     *     {@code adaptor.device(authority)} with {@code device.load}. Errors are the unchecked
     *     {@link io.github.bitwisecook.bigip.errors.BigipException}. This method goes in a later
     *     minor version.
     */
    @Deprecated(since = "0.2.0", forRemoval = true)
    public static ReadSession openSsh(String host, String username, String password, Path knownHosts, int port,
                                      SecretResolver secrets) throws IOException {
        return makeSsh(host, username, password, knownHosts, port, Objects.requireNonNull(secrets, "secrets"));
    }

    private static ReadSession makeSsh(String host, String username, String password, Path knownHosts, int port,
                                       SecretResolver secrets) throws IOException {
        if (port < 1 || port > 65535) throw new IllegalArgumentException("Invalid SSH port");
        byte[] secret = NativeText.encode(password, "password");
        try {
            long pointer = Archive.Native.openSsh(NativeText.encode(host, "host"),
                NativeText.encode(username, "username"), secret,
                NativeText.encode(knownHosts.toString(), "known-hosts path"), port);
            return own(pointer, secrets == null ? null
                : SecretWriter.ssh(secrets, host, username, password, knownHosts, port));
        } finally {
            Arrays.fill(secret, (byte) 0);
        }
    }

    private static ReadSession own(long pointer, SessionWriter writer) {
        try {
            return new ReadSession(pointer, writer);
        } catch (RuntimeException | Error failure) {
            Archive.Native.freeSession(pointer);
            throw failure;
        }
    }

    /**
     * Opens an iControl REST session and validates the server certificate. Each
     * request has a limit of 30 seconds.
     *
     * <p>Save the example as {@code BigipRest.java}. Set {@code BIGIP_HOST},
     * {@code BIGIP_USERNAME} and {@code BIGIP_PASSWORD}. If the HTTPS port is not 443,
     * set {@code BIGIP_REST_PORT}. Then run
     * <pre>{@code
     * java --enable-native-access=ALL-UNNAMED -Djava.library.path=packages \
     *   -cp packages/bigip-control-0.1.0.jar BigipRest.java /Common/checkout
     * }</pre>
     *
     * {@snippet file="driver/BigipRest.java"}
     *
     * @param host management address or DNS name
     * @param username BIG-IP account
     * @param password account password
     * @param port HTTPS port, from 1 to 65535
     * @return the open session
     * @throws IOException if the library cannot read the identity of the device
     * @deprecated Use {@link Adaptor#open(java.util.Map, Providers)} with a driver of
     *     {@link io.github.bitwisecook.bigip.driver} for each authority, and
     *     {@code adaptor.device(authority)} with {@code device.load}. Errors are the unchecked
     *     {@link io.github.bitwisecook.bigip.errors.BigipException}. This method goes in a later
     *     minor version.
     */
    @Deprecated(since = "0.2.0", forRemoval = true)
    public static ReadSession openRest(String host, String username, String password, int port)
        throws IOException {
        return openRest(host, username, password, port, true);
    }

    /**
     * Opens an iControl REST session. Each request has a limit of 30 seconds.
     *
     * @param host management address or DNS name
     * @param username BIG-IP account
     * @param password account password
     * @param port HTTPS port, from 1 to 65535
     * @param verifyTls false disables the validation of the server certificate
     * @return the open session
     * @throws IOException if the library cannot read the identity of the device
     * @deprecated Use {@link Adaptor#open(java.util.Map, Providers)} with a driver of
     *     {@link io.github.bitwisecook.bigip.driver} for each authority, and
     *     {@code adaptor.device(authority)} with {@code device.load}. Errors are the unchecked
     *     {@link io.github.bitwisecook.bigip.errors.BigipException}. This method goes in a later
     *     minor version.
     */
    @Deprecated(since = "0.2.0", forRemoval = true)
    public static ReadSession openRest(String host, String username, String password, int port, boolean verifyTls)
        throws IOException {
        return openHttps(host, username, password, port, verifyTls, false, null);
    }

    /**
     * Opens an iControl REST session that can write secrets. Each request has a limit of 30 seconds.
     *
     * {@snippet file="secret/BigipWriteSecret.java"}
     *
     * @param host management address or DNS name
     * @param username BIG-IP account
     * @param password account password
     * @param port HTTPS port, from 1 to 65535
     * @param verifyTls false disables the validation of the server certificate
     * @param secrets resolver for {@link #writeSecret}
     * @return the open session
     * @throws IOException if the library cannot read the identity of the device
     * @deprecated Use {@link Adaptor#open(java.util.Map, Providers)} with a driver of
     *     {@link io.github.bitwisecook.bigip.driver} for each authority, and
     *     {@code adaptor.device(authority)} with {@code device.load}. Errors are the unchecked
     *     {@link io.github.bitwisecook.bigip.errors.BigipException}. This method goes in a later
     *     minor version.
     */
    @Deprecated(since = "0.2.0", forRemoval = true)
    public static ReadSession openRest(String host, String username, String password, int port, boolean verifyTls,
                                       SecretResolver secrets) throws IOException {
        return openHttps(host, username, password, port, verifyTls, false, Objects.requireNonNull(secrets, "secrets"));
    }

    /**
     * Opens a session that runs tmsh through iControl REST, and validates the server
     * certificate.
     *
     * @param host management address or DNS name
     * @param username BIG-IP account
     * @param password account password
     * @param port HTTPS port, from 1 to 65535
     * @return the open session
     * @throws IOException if the library cannot read the identity of the device
     * @deprecated Use {@link Adaptor#open(java.util.Map, Providers)} with a driver of
     *     {@link io.github.bitwisecook.bigip.driver} for each authority, and
     *     {@code adaptor.device(authority)} with {@code device.load}. Errors are the unchecked
     *     {@link io.github.bitwisecook.bigip.errors.BigipException}. This method goes in a later
     *     minor version.
     */
    @Deprecated(since = "0.2.0", forRemoval = true)
    public static ReadSession openTmshOverRest(String host, String username, String password, int port)
        throws IOException {
        return openTmshOverRest(host, username, password, port, true);
    }

    /**
     * Opens a session that runs tmsh through iControl REST. It cannot write a secret, because the
     * process list of the device would show the value.
     *
     * <p>Save the example as {@code BigipTmsh.java}. Set {@code BIGIP_HOST},
     * {@code BIGIP_USERNAME}, {@code BIGIP_PASSWORD} and
     * {@code BIGIP_TMSH_TRANSPORT=rest}. Then run
     * <pre>{@code
     * java --enable-native-access=ALL-UNNAMED -Djava.library.path=packages \
     *   -cp packages/bigip-control-0.1.0.jar BigipTmsh.java /Common/checkout
     * }</pre>
     *
     * {@snippet file="driver/BigipTmsh.java"}
     *
     * @param host management address or DNS name
     * @param username BIG-IP account
     * @param password account password
     * @param port HTTPS port, from 1 to 65535
     * @param verifyTls false disables the validation of the server certificate
     * @return the open session
     * @throws IOException if the library cannot read the identity of the device
     * @deprecated Use {@link Adaptor#open(java.util.Map, Providers)} with a driver of
     *     {@link io.github.bitwisecook.bigip.driver} for each authority, and
     *     {@code adaptor.device(authority)} with {@code device.load}. Errors are the unchecked
     *     {@link io.github.bitwisecook.bigip.errors.BigipException}. This method goes in a later
     *     minor version.
     */
    @Deprecated(since = "0.2.0", forRemoval = true)
    public static ReadSession openTmshOverRest(String host, String username, String password,
                                              int port, boolean verifyTls) throws IOException {
        return openHttps(host, username, password, port, verifyTls, true, null);
    }

    private static ReadSession openHttps(String host, String username, String password, int port,
                                         boolean verifyTls, boolean tmsh, SecretResolver secrets)
        throws IOException {
        if (port < 1 || port > 65535) throw new IllegalArgumentException("Invalid HTTPS port");
        byte[] address = NativeText.encode(host, "host");
        byte[] account = NativeText.encode(username, "username");
        byte[] secret = NativeText.encode(password, "password");
        try {
            return own(tmsh ? Archive.Native.openTmshOverRest(address, account, secret, port, verifyTls) :
                Archive.Native.openRest(address, account, secret, port, verifyTls),
                secrets == null ? null : SecretWriter.rest(secrets, host, username, password, port, verifyTls));
        } finally {
            Arrays.fill(secret, (byte) 0);
        }
    }

    /**
     * Opens a session that uses your exchange, and reads the identity of the device. The caller
     * keeps the exchange, and closes its HTTP client if that is necessary.
     *
     * @param exchange exchange
     * @return the open session
     * @throws IOException if the library cannot read the identity of the device
     */
    public static ReadSession open(Exchange exchange) throws IOException {
        return own(NativeExchange.open(Objects.requireNonNull(exchange, "exchange")), null);
    }

    /**
     * Opens a session that uses your exchange and can write secrets.
     *
     * {@snippet file="transport/BigipDriver.java"}
     *
     * @param exchange exchange. It gets the value of a secret in the body of a request
     * @param secrets resolver for {@link #writeSecret}
     * @return the open session
     * @throws IOException if the library cannot read the identity of the device
     */
    public static ReadSession open(Exchange exchange, SecretResolver secrets) throws IOException {
        Objects.requireNonNull(exchange, "exchange");
        Objects.requireNonNull(secrets, "secrets");
        return own(NativeExchange.open(exchange), new NativeExchange(exchange, secrets));
    }

    /** Returns the native session for one call. */
    private long pointer() {
        if (handle.pointer == 0) throw new IllegalStateException("Read session is closed");
        NativeExchange.forget();
        return handle.pointer;
    }

    /**
     * Writes a secret to one field of an object that exists. Only the driver gets the value, from the
     * resolver of the session, and then overwrites it. This reads the field again, and makes sure that
     * the device encrypted the value. It does not save the configuration.
     *
     * <p>If the session has an {@link Exchange}, that exchange sends the change. Other sessions make a
     * connection of their own with the bigip-control-bridge program, which must be on PATH. The
     * program gets the value on its standard input.
     *
     * {@snippet file="secret/BigipWriteSecret.java"}
     *
     * @param component name of the component, such as {@code ltm monitor http}
     * @param object full path of the object
     * @param field name of the field, such as {@code password}
     * @param token secret
     * @return how the device shows the field
     * @throws SecretException if the value is not available or is not on the device
     * @throws IOException if the field is not for a secret, or the connection fails
     * @throws InterruptedException if another thread interrupts the write. The device possibly has the
     *     value, so read the object before you write again
     * @throws IllegalStateException if the session is closed
     * @deprecated Set the field to a token in a transaction: {@link Draft#secret}, with the resolver
     *     of {@link Providers#secrets(SecretResolver)}. This method goes in a later minor version.
     */
    @Deprecated(since = "0.2.0", forRemoval = true)
    public SecretState writeSecret(String component, String object, String field, SecretToken token)
        throws IOException, InterruptedException {
        Objects.requireNonNull(token, "token");
        synchronized (handle) {
            if (handle.pointer == 0) throw new IllegalStateException("Read session is closed");
            if (writer == null) {
                throw new SecretException(SecretException.Reason.NO_RESOLVER,
                    token + " needs a session with a secret resolver", null);
            }
            return writer.write(component, object, field, token);
        }
    }

    /**
     * Reads any tmsh component: its configuration, its state or its manual page. The session can use SSH,
     * iControl REST or your own driver.
     *
     * {@snippet file="driver/BigipTmshChange.java"}
     *
     * @param query what to read
     * @return the output
     * @throws IOException if the query is not valid or tmsh refuses it
     * @throws IllegalStateException if the session is closed
     */
    public Tmsh.Output tmsh(Tmsh.Query query) throws IOException {
        synchronized (handle) {
            return query.run(pointer(), false);
        }
    }

    /** HTTP method for a route. Only methods that read are available. */
    public enum RestMethod {
        /** Reads the headers and the body. */ GET(1),
        /** Reads only the headers. */ HEAD(2),
        /** Reads the methods that the route supports. */ OPTIONS(3);

        private final int code;
        RestMethod(int code) { this.code = code; }
    }

    /**
     * Sends a read-only request to a route in the v21 catalogue.
     * @param method HTTP method
     * @param route template of the route
     * @param parameters values for the template segments, in path order and without URL
     *     encoding
     * @param query query parameters, without URL encoding
     * @return the response, also for an HTTP error status
     * @throws IOException if the request is not valid, the transport fails or the
     *     device has the wrong identity
     * @throws IllegalStateException if the session is closed
     */
    public RestResponse inspect(RestMethod method, String route, List<String> parameters,
                                Map<String, String> query) throws IOException {
        Objects.requireNonNull(method, "method");
        var arguments = encodeRequest(route, parameters, query);
        synchronized (handle) {
            long response = Archive.Native.inspectRest(pointer(), method.code,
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
     * Reads the timing counters of an iRule. The session must use iControl REST. If the
     * device changes during the read, the method fails.
     *
     * {@snippet file="profile/BigipSampleTiming.java"}
     *
     * @param rule full path of the iRule
     * @return the counters and the device that they came from
     * @throws TimingSample.ReadException if the read fails
     * @throws IllegalStateException if the session is closed
     */
    public TimingSample sampleRuleTiming(String rule) throws TimingSample.ReadException {
        synchronized (handle) {
            return RuleTiming.sample(pointer(), rule);
        }
    }

    /**
     * Reads the connections to a listener port. The session must use iControl REST. If
     * the device changes during the read, the method fails.
     *
     * {@snippet file="profile/BigipSampleConnections.java"}
     *
     * @param listenerPort listener port, from 0 to 65535
     * @return the connections and the device that they came from
     * @throws ConnectionSample.ReadException if the read fails
     * @throws IllegalStateException if the session is closed
     * @throws IllegalArgumentException if the port is out of range
     */
    public ConnectionSample sampleConnections(int listenerPort) throws ConnectionSample.ReadException {
        if (listenerPort < 0 || listenerPort > 65535) throw new IllegalArgumentException("Invalid listener port");
        synchronized (handle) {
            return ConnectionSample.read(pointer(), listenerPort);
        }
    }

    /**
     * Reads the path of each application of the Declarative API. The session must use
     * iControl REST. If the device changes during the read, the method fails.
     *
     * {@snippet file="driver/BigipDeclared.java"}
     *
     * @return the paths and the device that reported them
     * @throws Declared.RequestException if the read fails
     * @throws IllegalStateException if the session is closed
     */
    public Declared.Applications declaredApplications() throws Declared.RequestException {
        synchronized (handle) {
            return Declared.list(pointer());
        }
    }

    /**
     * Reads an application of the Declarative API as it is now.
     *
     * @param application path of the application, such as {@code /Common/shop}
     * @return the application, and the device that reported it
     * @throws Declared.RequestException if the path is not valid or the read fails
     * @throws IllegalStateException if the session is closed
     */
    public Declared.ApplicationRead declaredApplication(String application) throws Declared.RequestException {
        synchronized (handle) {
            return Declared.read(pointer(), application);
        }
    }

    /**
     * Finds what prevents a plan on this device. It changes nothing.
     *
     * @param plan plan for one application
     * @return the reasons, and the current state of the previous declaration
     * @throws Declared.RequestException if a read fails
     * @throws IllegalStateException if the session is closed
     */
    public Declared.Check checkDeclared(Declared.Plan plan) throws Declared.RequestException {
        synchronized (handle) {
            return Declared.check(pointer(), plan);
        }
    }

    /**
     * Returns the encoded path and query of a v21 route. It does not connect to a
     * device.
     *
     * <p>Save the example as {@code BigipRestTarget.java} and run
     * <pre>{@code
     * java --enable-native-access=ALL-UNNAMED -Djava.library.path=packages \
     *   -cp packages/bigip-control-0.1.0.jar BigipRestTarget.java /Common/app/pool
     * }</pre>
     *
     * {@snippet file="driver/BigipRestTarget.java"}
     *
     * @param route template of the route
     * @param parameters values for the template segments, in path order and without URL
     *     encoding
     * @param query query parameters, without URL encoding
     * @return the request target, without the host
     * @throws IOException if the template or a parameter is not valid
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
     * Reads fields of one object.
     * @param kind object kind
     * @param name full path of the object
     * @param fields field names
     * @return the observation
     * @throws IOException if the read fails
     * @deprecated Give the kind as text, such as {@code "ltm/pool"}.
     */
    @Deprecated(forRemoval = true)
    @SuppressWarnings("removal")
    public Observation observe(Archive.Kind kind, String name, String... fields) throws IOException {
        return observe(Objects.requireNonNull(kind, "kind").text, name, fields);
    }

    /**
     * Reads fields of one object. Examine the state before you use the value.
     * @param kind kind in catalogue form, such as {@code "ltm/pool"}
     * @param name full path of the object
     * @param fields field names
     * @return the observation
     * @throws IOException if the read fails
     * @throws IllegalStateException if the session is closed
     */
    public Observation observe(String kind, String name, String... fields) throws IOException {
        var kindText = NativeText.encode(Objects.requireNonNull(kind, "kind"), "object kind");
        var selected = Archive.selectFields(fields);
        synchronized (handle) {
            long read = Archive.Native.readSession(pointer(), kindText,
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
     * One configured member of a pool.
     * @param name full name of the member
     * @param endpoint endpoint, or empty if the driver cannot resolve the address
     */
    public record PoolMember(String name, Optional<Endpoint> endpoint) {}

    /**
     * Reads the configured members of an LTM pool. An empty list means that the driver
     * confirmed that the pool has no members.
     *
     * <p>Save the example as {@code BigipPoolMembers.java}. Set {@code BIGIP_HOST},
     * {@code BIGIP_USERNAME} and {@code BIGIP_PASSWORD}. Then run
     * <pre>{@code
     * java --enable-native-access=ALL-UNNAMED -Djava.library.path=packages \
     *   -cp packages/bigip-control-0.1.0.jar BigipPoolMembers.java /Tenant/Apps/backend
     * }</pre>
     *
     * {@snippet file="adaptor/BigipPoolMembers.java"}
     *
     * @param name full path of the pool
     * @return the members, in the order that the driver returns
     * @throws IOException if the driver did not establish the members
     * @throws IllegalStateException if the session is closed
     */
    public List<PoolMember> poolMembers(String name) throws IOException {
        var observation = observe("ltm/pool", name, "member_endpoints");
        var fields = observation.value().orElseThrow(() ->
            new IOException("Pool members are unavailable for " + name + " (" + observation.state() + ")"));
        return decodePoolMembers(fields.field("member_endpoints"));
    }

    /** How a monitor policy uses its monitors. */
    public enum MonitorMode {
        /** The setting is {@code default}. */ INHERIT,
        /** The pool has no monitors. */ DISABLED,
        /** All the monitors must succeed. */ ALL_OF,
        /** A minimum number of monitors must succeed. */ AT_LEAST
    }

    /**
     * Monitor policy of a pool.
     * @param mode how the policy uses its monitors
     * @param minimum number of monitors that must succeed in mode AT_LEAST
     * @param monitors full paths of the monitors
     */
    public record PoolMonitorPolicy(MonitorMode mode, OptionalInt minimum, List<String> monitors) {
        /** Keeps an immutable copy of the monitors. */
        public PoolMonitorPolicy { monitors = List.copyOf(monitors); }
    }

    /**
     * Configuration of a pool from one read.
     * @param revision revision of the observation
     * @param members members, in the order that the driver returns
     * @param monitorPolicy monitor policy of the pool
     */
    public record PoolReadback(String revision, List<PoolMember> members, PoolMonitorPolicy monitorPolicy) {
        /** Keeps an immutable copy of the members. */
        public PoolReadback { members = List.copyOf(members); }
    }

    /**
     * Reads the members and the monitor policy of a pool together. The members come in
     * pages, thus the REST driver reads the policy and the pool generation before the
     * first page and after the last page. If the pool changed, the method fails.
     *
     * <p>Run the {@link #poolMembers(String) pool example} with {@code --with-monitor}.
     *
     * @param name full path of the pool
     * @return the configuration and its revision
     * @throws IOException if the driver did not establish the configuration
     * @throws IllegalStateException if the session is closed
     */
    public PoolReadback poolConfiguration(String name) throws IOException {
        var observation = observe("ltm/pool", name, "member_endpoints", "monitor_policy");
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
     * Configuration of a virtual server from one read.
     * @param revision revision of the observation
     * @param destination address and port of the listener
     * @param pool full path of the default pool, if there is one
     * @param rules full paths of the iRules, in attachment order
     */
    public record VirtualReadback(String revision, Endpoint destination, Optional<String> pool, List<String> rules) {
        /** Keeps an immutable copy of the iRules. */
        public VirtualReadback { rules = List.copyOf(rules); }
    }

    /**
     * Reads the listener, the default pool and the iRules with one revision.
     *
     * <p>Save the example as {@code BigipVirtualConfiguration.java}. Set
     * {@code BIGIP_HOST}, {@code BIGIP_USERNAME} and {@code BIGIP_PASSWORD}. Then run
     * <pre>{@code
     * java --enable-native-access=ALL-UNNAMED -Djava.library.path=packages \
     *   -cp packages/bigip-control-0.1.0.jar BigipVirtualConfiguration.java /Common/frontend
     * }</pre>
     *
     * {@snippet file="adaptor/BigipVirtualConfiguration.java"}
     *
     * @param name full path of the virtual server
     * @return the configuration and its revision
     * @throws IOException if the driver did not establish the configuration
     * @throws IllegalStateException if the session is closed
     */
    public VirtualReadback virtualConfiguration(String name) throws IOException {
        var observation = observe("ltm/virtual", name, "destination", "pool", "rule_paths");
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
     * Configured timing of a monitor from one read.
     * @param revision revision of the observation
     * @param interval time between probes, in seconds
     * @param timeout time without a good reply before the monitor fails, in seconds
     */
    public record MonitorTiming(String revision, BigInteger interval, BigInteger timeout) {}

    /**
     * Reads the interval and the timeout of a monitor with one revision. The REST and
     * tmsh drivers read TCP monitors only.
     *
     * <p>Save the example as {@code BigipMonitorTiming.java}. Set {@code BIGIP_HOST},
     * {@code BIGIP_USERNAME} and {@code BIGIP_PASSWORD}. Then run
     * <pre>{@code
     * java --enable-native-access=ALL-UNNAMED -Djava.library.path=packages \
     *   -cp packages/bigip-control-0.1.0.jar BigipMonitorTiming.java /Common/tcp-check
     * }</pre>
     *
     * {@snippet file="adaptor/BigipMonitorTiming.java"}
     *
     * @param name full path of the monitor
     * @return the timing and its revision
     * @throws IOException if the driver did not establish the two values
     * @throws IllegalStateException if the session is closed
     */
    public MonitorTiming monitorTiming(String name) throws IOException {
        var observation = observe("ltm/monitor/tcp", name, "interval", "timeout");
        if (observation.value().isEmpty() || observation.revision().isEmpty()) {
            throw new IOException("Monitor timing is unavailable for " + name + " (" + observation.state() + ")");
        }
        var values = observation.value().orElseThrow();
        return new MonitorTiming(observation.revision().orElseThrow(),
            values.field("interval").number(), values.field("timeout").number());
    }

    /** Closes the connection and frees the native memory. A second call has no effect. */
    @Override public void close() {
        handle.run();
        cleanable.clean();
        if (writer != null) writer.close();
    }
}
