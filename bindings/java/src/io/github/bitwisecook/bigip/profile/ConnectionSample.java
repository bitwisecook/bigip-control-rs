// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.profile;

import java.math.BigInteger;
import java.net.Inet6Address;
import java.net.InetAddress;
import java.net.UnknownHostException;
import java.time.Instant;
import java.util.ArrayList;
import java.util.List;
import java.util.Optional;
import java.util.OptionalInt;
import java.util.OptionalLong;
import io.github.bitwisecook.bigip.NativeLibrary;
import io.github.bitwisecook.bigip.NativeText;

import static io.github.bitwisecook.bigip.profile.NativeStats.counter;

/**
 * Connections to a listener port and the device that they came from.
 * @param device device that reported the connections
 * @param table connections to the listener port
 */
public record ConnectionSample(Device device, Table table) {
    /**
     * Identity of a device and its software.
     * @param member identity of the device, which a manifest uses for the writer
     * @param version software version
     * @param build software build
     */
    public record Device(String member, String version, String build) {}

    /**
     * Connections to one listener port.
     * @param listenerPort port of the listener
     * @param connections connections that the device reported
     * @param warning warning from the device, if there is one
     */
    public record Table(int listenerPort, List<Connection> connections, Optional<String> warning) {
        /** Keeps an immutable copy of the connections. */
        public Table { connections = List.copyOf(connections); }
    }

    /**
     * IP address with an optional route domain and port.
     * @param ip IPv4 or IPv6 address
     * @param routeDomain route domain, if the device reported it
     * @param port TCP or UDP port, if the device reported it
     */
    public record Socket(InetAddress ip, OptionalLong routeDomain, OptionalInt port) {}

    /**
     * Traffic counters of one leg. The device is the receiver and the sender.
     * @param bytesReceived bytes received
     * @param bytesSent bytes sent
     * @param packetsReceived packets received
     * @param packetsSent packets sent
     */
    public record LegCounters(Optional<BigInteger> bytesReceived, Optional<BigInteger> bytesSent,
                              Optional<BigInteger> packetsReceived, Optional<BigInteger> packetsSent) {}

    /**
     * One client flow. An empty value is one that the device did not report.
     * @param client address and port of the client
     * @param listener listener to which the client connected
     * @param appliance source of the device on the server side
     * @param origin address and port of the server
     * @param clientLeg counters between the client and the device
     * @param originLeg counters between the device and the server
     * @param ipProtocol IP protocol number, such as 6 for TCP
     * @param idleSeconds time without traffic, in seconds
     * @param tmm index of the TMM (Traffic Management Microkernel)
     * @param slot slot of the device
     */
    public record Connection(Socket client, Socket listener, Optional<Socket> appliance, Optional<Socket> origin,
                             LegCounters clientLeg, LegCounters originLeg, OptionalInt ipProtocol,
                             Optional<BigInteger> idleSeconds, Optional<BigInteger> tmm, Optional<String> slot) {}

    /**
     * Samples the connections through a native driver. Only the packages of this binding use it.
     *
     * @param driver native driver
     * @param providers native providers
     * @param listenerPort listener port, from 0 to 65535
     * @param call native call
     * @return the sample
     */
    public static ConnectionSample sample(long driver, long providers, int listenerPort, long call) {
        var result = Native.sample(driver, providers, listenerPort, call);
        return new ConnectionSample(device(result.member, result.version, result.build),
            new Table(result.listenerPort, connections(result.rows), text(result.warning)));
    }

    /**
     * Performs the typed lookup through the native driver. Only the binding uses this entry point.
     *
     * @param driver native driver
     * @param providers native providers
     * @param query bounded connection lookup
     * @param call native call
     * @return the scoped observation
     */
    public static ConnectionLookup.Sample lookup(long driver, long providers, ConnectionLookup query, long call) {
        int count = query.endpoints().size();
        int[] roles = new int[count];
        byte[][] addresses = new byte[count][];
        long[] domains = new long[count];
        int[] ports = new int[count];
        int index = 0;
        for (var selector : query.endpoints().entrySet()) {
            var match = selector.getValue();
            roles[index] = selector.getKey().nativeRole;
            addresses[index] = match.ip().map(InetAddress::getAddress).orElse(null);
            domains[index] = match.routeDomain().orElse(-1);
            ports[index] = match.port().orElse(-1);
            ++index;
        }
        var result = Native.lookup(driver, providers, roles, addresses, domains, ports, query.maxRows(), call);
        var started = result.seconds < 0 ? Optional.<Instant>empty()
            : Optional.of(Instant.ofEpochSecond(result.seconds, result.nanos));
        return new ConnectionLookup.Sample(device(result.member, result.version, result.build),
            query, started, connections(result.rows), text(result.warning));
    }

    private static Device device(byte[] member, byte[] version, byte[] build) {
        return new Device(NativeText.decode(member), NativeText.decode(version), NativeText.decode(build));
    }

    private static List<Connection> connections(NativeRow[] rows) {
        var connections = new ArrayList<Connection>(rows.length);
        for (var row : rows) {
            connections.add(new Connection(socket(row.client), socket(row.listener),
                Optional.ofNullable(row.appliance).map(ConnectionSample::socket),
                Optional.ofNullable(row.origin).map(ConnectionSample::socket),
                leg(row.counters, 0), leg(row.counters, 4), optionalNumber(row.protocol),
                counter(row.counters, 8), counter(row.counters, 9), text(row.slot)));
        }
        return connections;
    }

    private static OptionalInt optionalNumber(int value) {
        return value < 0 ? OptionalInt.empty() : OptionalInt.of(value);
    }

    private static Optional<String> text(byte[] value) {
        return Optional.ofNullable(value).map(NativeText::decode);
    }

    private static Socket socket(NativeSocket socket) {
        try {
            var bytes = socket.address;
            var ip = bytes.length == 16 ? Inet6Address.getByAddress(null, bytes, -1) : InetAddress.getByAddress(bytes);
            var domain = socket.routeDomain < 0 ? OptionalLong.empty() : OptionalLong.of(socket.routeDomain);
            return new Socket(ip, domain, optionalNumber(socket.port));
        } catch (UnknownHostException error) {
            throw new IllegalStateException("Invalid native connection address", error);
        }
    }

    private static LegCounters leg(long[] counters, int start) {
        return new LegCounters(counter(counters, start), counter(counters, start + 1),
            counter(counters, start + 2), counter(counters, start + 3));
    }

    private record NativeSocket(byte[] address, long routeDomain, int port) {}

    private record NativeRow(NativeSocket client, NativeSocket listener, NativeSocket appliance,
                             NativeSocket origin, int protocol, long[] counters, byte[] slot) {}

    private record NativeSample(byte[] member, byte[] version, byte[] build, int listenerPort,
                                byte[] warning, NativeRow[] rows) {}

    private record NativeLookup(byte[] member, byte[] version, byte[] build, long seconds, int nanos,
                                byte[] warning, NativeRow[] rows) {}

    private static final class Native {
        static { NativeLibrary.load(); }

        private static native NativeSample sample(long driver, long providers, int listenerPort, long call);
        private static native NativeLookup lookup(long driver, long providers, int[] roles, byte[][] addresses,
                                                  long[] domains, int[] ports, int maxRows, long call);
    }
}
