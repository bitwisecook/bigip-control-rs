// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip;

import java.io.IOException;
import java.math.BigInteger;
import java.net.Inet6Address;
import java.net.InetAddress;
import java.net.UnknownHostException;
import java.util.ArrayList;
import java.util.List;
import java.util.Optional;
import java.util.OptionalInt;
import java.util.OptionalLong;

import static io.github.bitwisecook.bigip.NativeStats.counter;

/**
 * An owned connection table and the appliance verified around the read.
 * @param device local member and running software
 * @param table connections to one listener port
 */
public record ConnectionSample(Device device, Table table) {
    /**
     * The verified local appliance.
     * @param member device identity
     * @param version running software version
     * @param build running software build
     */
    public record Device(String member, String version, String build) {}

    /**
     * Connections to a listener port.
     * @param listenerPort requested listener port
     * @param connections immutable snapshot of the connection rows
     * @param warning appliance warning when reported
     */
    public record Table(int listenerPort, List<Connection> connections, Optional<String> warning) {
        /** Copy the rows into an immutable list. */
        public Table { connections = List.copyOf(connections); }
    }

    /**
     * An address with optional BIG-IP scope and service.
     * @param ip IPv4 or IPv6 address
     * @param routeDomain optional unsigned route domain
     * @param port optional TCP or UDP port
     */
    public record Socket(InetAddress ip, OptionalLong routeDomain, OptionalInt port) {}

    /**
     * Traffic counters relative to the appliance on one leg.
     * @param bytesReceived incoming bytes
     * @param bytesSent outgoing bytes
     * @param packetsReceived incoming packets
     * @param packetsSent outgoing packets
     */
    public record LegCounters(Optional<BigInteger> bytesReceived, Optional<BigInteger> bytesSent,
                              Optional<BigInteger> packetsReceived, Optional<BigInteger> packetsSent) {}

    /**
     * A client-side flow and its optional origin-side endpoints.
     * @param client external client endpoint
     * @param listener appliance listener endpoint
     * @param appliance appliance source endpoint on the origin leg
     * @param origin backend endpoint
     * @param clientLeg client-facing counters
     * @param originLeg origin-facing counters
     * @param ipProtocol optional IP protocol number
     * @param idleSeconds optional idle time in seconds
     * @param tmm optional traffic management microkernel index
     * @param slot optional appliance slot
     */
    public record Connection(Socket client, Socket listener, Optional<Socket> appliance, Optional<Socket> origin,
                             LegCounters clientLeg, LegCounters originLeg, OptionalInt ipProtocol,
                             Optional<BigInteger> idleSeconds, Optional<BigInteger> tmm, Optional<String> slot) {}

    /** Classifications for a failed connection-table read. */
    public enum Failure {
        /** The driver could not complete the read. */
        DRIVER_ERROR,
        /** The role lacks permission to read the statistics. */
        DENIED,
        /** The appliance could not authenticate the request. */
        UNAUTHENTICATED,
        /** The appliance identity changed during sampling. */
        WRONG_DEVICE
    }

    /** A classified appliance or driver failure. */
    public static final class ReadException extends IOException {
        /** Cause retained when this exception is serialised. */
        private final Failure failure;

        ReadException(Failure failure, String message) {
            super(message);
            this.failure = failure;
        }

        /**
         * Gets the classified cause of the failed read.
         * @return the failure category
         */
        public Failure failure() { return failure; }
    }

    static ConnectionSample read(long session, int listenerPort) throws ReadException {
        var result = Native.sample(session, listenerPort);
        var connections = new ArrayList<Connection>(result.rows.length);
        for (var row : result.rows) {
            connections.add(new Connection(socket(row.client), socket(row.listener),
                Optional.ofNullable(row.appliance).map(ConnectionSample::socket),
                Optional.ofNullable(row.origin).map(ConnectionSample::socket),
                leg(row.counters, 0), leg(row.counters, 4), optionalNumber(row.protocol),
                counter(row.counters, 8), counter(row.counters, 9), text(row.slot)));
        }
        return new ConnectionSample(new Device(NativeText.decode(result.member), NativeText.decode(result.version),
            NativeText.decode(result.build)), new Table(result.listenerPort, connections, text(result.warning)));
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

    private static final class Native {
        static { System.loadLibrary("bigip_control_jni"); }

        private static native NativeSample sample(long session, int listenerPort) throws ReadException;

        private static void failSample(int code, byte[] message) throws ReadException {
            var failure = switch (code) {
                case 2 -> Failure.DENIED;
                case 3 -> Failure.UNAUTHENTICATED;
                case 4 -> Failure.WRONG_DEVICE;
                default -> Failure.DRIVER_ERROR;
            };
            throw new ReadException(failure,
                message == null ? "Cannot sample BIG-IP connections" : NativeText.decode(message));
        }
    }
}
