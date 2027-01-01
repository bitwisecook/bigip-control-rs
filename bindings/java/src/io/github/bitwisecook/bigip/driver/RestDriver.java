// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.driver;

import java.util.Arrays;
import java.util.List;
import java.util.Map;
import java.util.Objects;
import java.util.Optional;
import java.util.TreeMap;
import java.util.concurrent.CancellationException;
import io.github.bitwisecook.bigip.NativeText;
import io.github.bitwisecook.bigip.adaptor.Providers;
import io.github.bitwisecook.bigip.profile.ConnectionLookup;
import java.util.concurrent.CompletableFuture;
import io.github.bitwisecook.bigip.adaptor.InventorySnapshot;
import io.github.bitwisecook.bigip.adaptor.InventorySet;
import io.github.bitwisecook.bigip.adaptor.RestInventory;
import io.github.bitwisecook.bigip.profile.ConnectionSample;
import io.github.bitwisecook.bigip.profile.RuleTiming;
import io.github.bitwisecook.bigip.profile.TimingSample;
import io.github.bitwisecook.bigip.transport.Connection;
import io.github.bitwisecook.bigip.transport.RestResponse;

/**
 * The iControl REST driver over a connection, for reads and writes.
 *
 * <pre>{@code
 * var https = Connection.https("bigip.example:443", "admin");
 * var rest = new RestDriver(https).withTmui(new TmuiDriver(https));
 * }</pre>
 */
public final class RestDriver extends Driver {
    private final Optional<TmuiDriver> tmui;

    /**
     * Makes the driver.
     *
     * @param connection connection with iControl REST, such as HTTPS, an exchange or the fixture
     * @throws io.github.bitwisecook.bigip.errors.BigipException if the connection does not carry it
     */
    public RestDriver(Connection connection) { this(connection, Optional.empty(), Optional.empty()); }

    private RestDriver(Connection connection, Optional<TmuiDriver> tmui, Optional<String> name) {
        super(connection, name, Native::rest);
        this.tmui = tmui;
        tmui.ifPresent(this::set);
    }

    /**
     * Returns a copy with the tmui driver of the same device, for the items that only the
     * Configuration utility writes.
     *
     * @param tmui tmui driver
     * @return the new driver
     */
    public RestDriver withTmui(TmuiDriver tmui) {
        return new RestDriver(connection(), Optional.of(Objects.requireNonNull(tmui, "tmui")), name());
    }

    /**
     * Returns a copy with another name. An authority cannot have two drivers with one name. The name
     * is the source of each fact, and the journal keeps it for a recovery.
     *
     * @param name name
     * @return the new driver
     */
    public RestDriver withName(String name) {
        return new RestDriver(connection(), tmui, Optional.of(Objects.requireNonNull(name, "name")));
    }

    /** {@return the tmui driver, if there is one} */
    public Optional<TmuiDriver> tmui() { return tmui; }

    /**
     * Sends a read-only request to a route of the v21 catalogue, over a connection that needs no
     * password from the program.
     *
     * @param method HTTP method
     * @param route template of the route
     * @param parameters values for the template segments, in path order and without URL encoding
     * @param query query parameters, without URL encoding
     * @return the response, also for an HTTP error status
     * @throws io.github.bitwisecook.bigip.errors.BigipException if the request is not valid or the
     *     device gave no response
     */
    public RestResponse inspect(RestMethod method, String route, List<String> parameters, Map<String, String> query) {
        return inspect(method, route, parameters, query, Providers.inMemory());
    }

    /**
     * Sends a read-only request to a route of the v21 catalogue.
     *
     * {@snippet file="driver/BigipRest.java"}
     *
     * @param method HTTP method
     * @param route template of the route
     * @param parameters values for the template segments, in path order and without URL encoding
     * @param query query parameters, without URL encoding
     * @param providers credentials of the account
     * @return the response, also for an HTTP error status
     * @throws io.github.bitwisecook.bigip.errors.BigipException if the request is not valid or the
     *     device gave no response
     */
    public RestResponse inspect(RestMethod method, String route, List<String> parameters, Map<String, String> query,
                                Providers providers) {
        return request(providers, inspection(method, route, parameters, query));
    }

    /**
     * Starts a read-only request to a route of the v21 catalogue.
     * Cancelling the future ends the native wait.
     *
     * @param method HTTP method
     * @param route template of the route
     * @param parameters values for the template segments, in path order and without URL encoding
     * @param query query parameters, without URL encoding
     * @param providers credentials of the account
     * @return the response, also for an HTTP error status
     */
    public CompletableFuture<RestResponse> inspectAsync(RestMethod method, String route, List<String> parameters,
                                                        Map<String, String> query, Providers providers) {
        return requestAsync(providers, inspection(method, route, parameters, query));
    }

    private static Request<RestResponse> inspection(RestMethod method, String route, List<String> parameters,
                                                    Map<String, String> query) {
        int code = method.code();
        var template = NativeText.encode(route, "route template");
        var keys = keys(parameters);
        var pairs = pairs(query);
        return (driver, provided, call) -> {
            var parts = Native.inspect(driver, provided, code, template, keys, pairs, call);
            var headers = Arrays.copyOfRange(parts, 2, parts.length, byte[][].class);
            return new RestResponse(((Long) parts[0]).intValue(), headers, (byte[]) parts[1]);
        };
    }

    /**
     * Reads selected fields using the credentials of the configured connection.
     *
     * @param request one concrete catalogue kind in one partition
     * @return the bounded inventory
     */
    public CompletableFuture<RestInventory> inventory(InventoryRequest request) {
        return inventory(request, Providers.inMemory());
    }

    /**
     * Reads selected running fields for discovery. An over-budget collection fails the future.
     * Cancelling the future cancels the native wait.
     *
     * @param request one concrete catalogue kind in one partition
     * @param providers credentials of the account
     * @return the observed rows and the verified device that supplied them
     */
    public CompletableFuture<RestInventory> inventory(InventoryRequest request, Providers providers) {
        var authority = NativeText.encode(request.authority(), "inventory authority");
        var kind = NativeText.encode(request.kind(), "inventory kind");
        var partition = NativeText.encode(request.partition(), "inventory partition");
        var fields = request.fields().stream().map(field -> NativeText.encode(field, "inventory field"))
            .toArray(byte[][]::new);
        return requestAsync(providers, (driver, provided, call) ->
            Native.inventory(driver, provided, authority, kind, partition, fields, request.pageSize(),
                request.maxRows(), call));
    }

    /**
     * Reads a bounded device-wide RRD window over a trusted connection with REST shell access.
     *
     * @param query requested history window
     * @return the owned history
     */
    public CompletableFuture<RrdSample> rrdHistory(RrdQuery query) {
        return rrdHistory(query, Providers.inMemory());
    }

    /**
     * Reads a bounded device-wide RRD window. Cancelling the future cancels the native wait.
     *
     * @param query requested history window
     * @param providers credentials of the account with REST shell access
     * @return the owned history and its verified source
     */
    public CompletableFuture<RrdSample> rrdHistory(RrdQuery query, Providers providers) {
        Objects.requireNonNull(query, "query");
        return requestAsync(providers, (driver, provided, call) -> RrdSample.decode(
            Native.rrdHistory(driver, provided, query.dataset().code(), query.start().getEpochSecond(),
                query.end().getEpochSecond(), query.resolutionSeconds(), call), query));
    }

    /**
     * Captures related projections from one verified member and authority.
     * @param projections bounded collection requests with distinct object keys
     * @return the owned discovery snapshot
     */
    public CompletableFuture<InventorySnapshot> inventorySnapshot(List<InventoryRequest> projections) {
        return inventorySnapshot(projections, Providers.inMemory());
    }

    /**
     * Captures related projections with one cancellable native call.
     * @param projections bounded collection requests with distinct object keys
     * @param providers credentials of the account
     * @return the owned discovery snapshot
     */
    public CompletableFuture<InventorySnapshot> inventorySnapshot(List<InventoryRequest> projections,
                                                                  Providers providers) {
        var encoded = encodeInventory(projections);
        return requestAsync(providers, (driver, provided, call) ->
            Native.inventorySnapshot(driver, provided, encoded.projections(), encoded.limits(), call),
            InventorySnapshot::close);
    }

    /**
     * Captures a fixed plan of distinct collections on the native REST connection.
     * @param projections bounded projections of one authority
     * @return the owned inventory set
     */
    public CompletableFuture<InventorySet> inventorySet(List<InventoryRequest> projections) {
        return inventorySet(projections, Providers.inMemory());
    }

    /**
     * Captures a fixed plan and retains the connection and the configured credentials provider.
     * @param projections bounded projections of one authority
     * @param providers credentials of the account
     * @return the owned inventory set
     */
    public CompletableFuture<InventorySet> inventorySet(List<InventoryRequest> projections, Providers providers) {
        var encoded = encodeInventory(projections);
        return requestAsync(providers, (driver, provided, call) ->
            Native.inventorySet(driver, provided, encoded.projections(), encoded.limits(), call),
            InventorySet::close);
    }

    private record EncodedInventory(byte[][][] projections, int[] limits) {}

    private static EncodedInventory encodeInventory(List<InventoryRequest> projections) {
        var requests = List.copyOf(projections);
        if (requests.isEmpty()) throw new IllegalArgumentException("An inventory operation needs a capture");
        var encoded = new byte[requests.size()][][];
        var limits = new int[Math.multiplyExact(requests.size(), 2)];
        for (int i = 0; i < requests.size(); i++) {
            var request = requests.get(i);
            var projection = new byte[Math.addExact(request.fields().size(), 3)][];
            projection[0] = NativeText.encode(request.authority(), "inventory authority");
            projection[1] = NativeText.encode(request.kind(), "inventory kind");
            projection[2] = NativeText.encode(request.partition(), "inventory partition");
            for (int field = 0; field < request.fields().size(); field++) {
                projection[field + 3] = NativeText.encode(request.fields().get(field), "inventory field");
            }
            encoded[i] = projection;
            limits[2 * i] = request.pageSize();
            limits[2 * i + 1] = request.maxRows();
        }
        return new EncodedInventory(encoded, limits);
    }

    /**
     * Returns the encoded path and query of a v21 route. It does not connect to a device.
     *
     * {@snippet file="driver/BigipRestTarget.java"}
     *
     * @param route template of the route
     * @param parameters values for the template segments, in path order and without URL encoding
     * @param query query parameters, without URL encoding
     * @return the request target, without the host
     * @throws IllegalArgumentException if the template or a parameter is not valid
     */
    public static String requestTarget(String route, List<String> parameters, Map<String, String> query) {
        return NativeText.decode(Native.requestTarget(NativeText.encode(route, "route template"), keys(parameters),
            pairs(query)));
    }

    private static byte[][] keys(List<String> parameters) {
        return parameters.stream().map(value -> NativeText.encode(value, "route parameter")).toArray(byte[][]::new);
    }

    private static byte[][] pairs(Map<String, String> query) {
        var pairs = new byte[Math.multiplyExact(query.size(), 2)][];
        int i = 0;
        for (var entry : new TreeMap<>(query).entrySet()) {
            pairs[i++] = NativeText.encode(entry.getKey(), "query name");
            pairs[i++] = NativeText.encode(entry.getValue(), "query value");
        }
        return pairs;
    }

    /**
     * Reads the timing counters of an iRule, over a connection that needs no password from the
     * program.
     *
     * @param rule full path of the iRule
     * @return the counters and the device that they came from
     * @throws io.github.bitwisecook.bigip.errors.BigipException if the read fails
     */
    public TimingSample sampleRuleTiming(String rule) { return sampleRuleTiming(rule, Providers.inMemory()); }

    /**
     * Reads the timing counters of an iRule.
     *
     * {@snippet file="profile/BigipSampleTiming.java"}
     *
     * @param rule full path of the iRule
     * @param providers credentials of the account
     * @return the counters and the device that they came from
     * @throws io.github.bitwisecook.bigip.errors.BigipException if the read fails. It is an
     *     {@link io.github.bitwisecook.bigip.errors.IntegrityException} if the device changes during
     *     the read
     */
    public TimingSample sampleRuleTiming(String rule, Providers providers) {
        return request(providers, (driver, provided, call) -> RuleTiming.sample(driver, provided, rule, call));
    }

    /**
     * Reads the connections to a listener port, over a connection that needs no password from the
     * program.
     *
     * @param listenerPort listener port, from 0 to 65535
     * @return the connections and the device that they came from
     * @throws io.github.bitwisecook.bigip.errors.BigipException if the read fails
     */
    public ConnectionSample sampleConnections(int listenerPort) {
        return sampleConnections(listenerPort, Providers.inMemory());
    }

    /**
     * Reads the connections to a listener port.
     *
     * {@snippet file="profile/BigipSampleConnections.java"}
     *
     * @param listenerPort listener port, from 0 to 65535
     * @param providers credentials of the account
     * @return the connections and the device that they came from
     * @throws io.github.bitwisecook.bigip.errors.BigipException if the read fails. It is an
     *     {@link io.github.bitwisecook.bigip.errors.IntegrityException} if the device changes during
     *     the read
     * @throws IllegalArgumentException if the port is out of range
     */
    public ConnectionSample sampleConnections(int listenerPort, Providers providers) {
        if (listenerPort < 0 || listenerPort > 65535) throw new IllegalArgumentException("Invalid listener port");
        return request(providers, (driver, provided, call) ->
            ConnectionSample.sample(driver, provided, listenerPort, call));
    }

    /**
     * Finds connections that satisfy every selector in a bounded query.
     *
     * @param query scoped lookup on both legs
     * @return the scoped observation
     */
    public ConnectionLookup.Sample lookupConnections(ConnectionLookup query) {
        return lookupConnections(query, Providers.inMemory());
    }

    /**
     * Finds connections that satisfy every selector in a bounded query. An interrupt ends the wait.
     *
     * @param query scoped lookup on both legs
     * @param providers credentials of the account
     * @return the scoped observation
     * @throws io.github.bitwisecook.bigip.errors.IntegrityException if a reply cannot prove the lookup scope
     */
    public ConnectionLookup.Sample lookupConnections(ConnectionLookup query, Providers providers) {
        Objects.requireNonNull(query, "query");
        if (Thread.currentThread().isInterrupted()) throw new CancellationException("The connection lookup was interrupted");
        return request(providers, (driver, provided, call) -> ConnectionSample.lookup(driver, provided, query, call));
    }

    /**
     * Reads the path of each application of the Declarative API, over a connection that needs no
     * password from the program.
     *
     * @return the paths and the device that reported them
     * @throws io.github.bitwisecook.bigip.errors.BigipException if the read fails
     */
    public Declared.Applications declaredApplications() { return declaredApplications(Providers.inMemory()); }

    /**
     * Reads the path of each application of the Declarative API.
     *
     * {@snippet file="driver/BigipDeclared.java"}
     *
     * @param providers credentials of the account
     * @return the paths and the device that reported them
     * @throws io.github.bitwisecook.bigip.errors.BigipException if the read fails
     */
    public Declared.Applications declaredApplications(Providers providers) {
        return request(providers, Declared::list);
    }

    /**
     * Reads an application of the Declarative API as it is now, over a connection that needs no
     * password from the program.
     *
     * @param application path of the application, such as {@code /Common/shop}
     * @return the application, and the device that reported it
     * @throws io.github.bitwisecook.bigip.errors.BigipException if the path is not valid or the read
     *     fails
     */
    public Declared.ApplicationRead declaredApplication(String application) {
        return declaredApplication(application, Providers.inMemory());
    }

    /**
     * Reads an application of the Declarative API as it is now.
     *
     * @param application path of the application, such as {@code /Common/shop}
     * @param providers credentials of the account
     * @return the application, and the device that reported it
     * @throws io.github.bitwisecook.bigip.errors.BigipException if the path is not valid or the read
     *     fails
     */
    public Declared.ApplicationRead declaredApplication(String application, Providers providers) {
        return request(providers, (driver, provided, call) -> Declared.read(driver, provided, application, call));
    }

    /**
     * Finds what prevents a plan on this device, over a connection that needs no password from the
     * program. It changes nothing.
     *
     * @param plan plan for one application
     * @return the reasons, and the current state of the previous declaration
     * @throws io.github.bitwisecook.bigip.errors.BigipException if a read fails
     */
    public Declared.Check checkDeclared(Declared.Plan plan) { return checkDeclared(plan, Providers.inMemory()); }

    /**
     * Finds what prevents a plan on this device. It changes nothing.
     *
     * @param plan plan for one application
     * @param providers credentials of the account
     * @return the reasons, and the current state of the previous declaration
     * @throws io.github.bitwisecook.bigip.errors.BigipException if a read fails
     */
    public Declared.Check checkDeclared(Declared.Plan plan, Providers providers) {
        return request(providers, (driver, provided, call) -> Declared.check(driver, provided, plan, call));
    }
}
