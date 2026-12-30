// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.transport;

import io.github.bitwisecook.bigip.NativeLibrary;
import io.github.bitwisecook.bigip.NativeText;
import io.github.bitwisecook.bigip.errors.BigipException;
import java.io.IOException;
import java.net.Inet6Address;
import java.net.InetAddress;
import java.net.InetSocketAddress;
import java.net.UnknownHostException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.time.Duration;
import java.time.Instant;
import java.util.Objects;

/** Collects verified TLS evidence directly from a serving listener. */
public final class TlsHandshake {
    private TlsHandshake() {}

    /** Controls whether the verification name is also sent in the SNI extension. */
    public enum Sni {
        /** Send the verification name as SNI. */
        NAMED,
        /** Omit SNI to exercise the listener's default selection. */
        OMIT
    }

    /** Evidence from one fresh TLS connection, with independently owned certificate bytes. */
    public static final class Observation {
        private final InetSocketAddress endpoint;
        private final String verificationName;
        private final Sni sni;
        private final Instant startedAt;
        private final byte[] trustRootsSha256;
        private final byte[] leafDer;

        private Observation(InetSocketAddress endpoint, String verificationName, Sni sni, Object[] result) {
            this.endpoint = endpoint;
            this.verificationName = verificationName;
            this.sni = sni;
            startedAt = Instant.ofEpochSecond((long) result[0], (long) result[1]);
            trustRootsSha256 = (byte[]) result[2];
            leafDer = (byte[]) result[3];
        }

        /**
         * Identifies the listener reached by the probe.
         * @return the socket address reached by the probe
         */
        public InetSocketAddress endpoint() { return endpoint; }
        /**
         * Identifies the name checked against the certificate, including when SNI was omitted.
         * @return the DNS name verified against the certificate in either SNI mode
         */
        public String verificationName() { return verificationName; }
        /**
         * Identifies the SNI mode used by the handshake.
         * @return whether the verification name was sent as SNI
         */
        public Sni sni() { return sni; }
        /**
         * Records the start of the connection so the caller can evaluate freshness.
         * @return the time when the probe started connecting
         */
        public Instant startedAt() { return startedAt; }
        /**
         * Returns the root-set fingerprint used to evaluate trust.
         * @return a copy of the 32-byte fingerprint of the trusted CA root set
         */
        public byte[] trustRootsSha256() { return trustRootsSha256.clone(); }
        /**
         * Returns the observed end-entity certificate.
         * @return a copy of the DER-encoded certificate served by the listener
         */
        public byte[] leafDer() { return leafDer.clone(); }
    }

    /**
     * Inspects an open, verified connection synchronously on the calling thread.
     * @param <T> the callback result type
     * @param <E> the callback exception type
     */
    @FunctionalInterface
    public interface Inspector<T, E extends Throwable> {
        /**
         * Runs while the verified socket is still open.
         * @param connection the borrowed connection, valid only during this callback on its thread
         * @return the application result
         * @throws E the application failure, propagated after the socket closes
         */
        T inspect(Connection connection) throws E;
    }

    /**
     * The verified observation and the application's callback result, retained after closure.
     * @param <T> the callback result type
     * @param observation verified evidence from the inspected connection
     * @param value the callback result
     */
    public record Inspection<T>(Observation observation, T value) {}

    /** A borrowed verified connection. I/O is confined to its callback and the callback thread. */
    public static final class Connection {
        private final long token;
        private final Observation observation;
        private final InetSocketAddress local;
        private final InetSocketAddress peer;

        private Connection(long token, Observation observation, InetSocketAddress local, InetSocketAddress peer) {
            this.token = token;
            this.observation = observation;
            this.local = local;
            this.peer = peer;
        }

        /**
         * Provides the handshake evidence from this connection.
         * @return independently owned evidence from this connection
         */
        public Observation observation() { return observation; }

        /**
         * Identifies the local end of the socket.
         * @return the actual local socket address, including any IPv6 scope
         */
        public InetSocketAddress local() { return local; }

        /**
         * Identifies the remote end of the socket.
         * @return the actual peer socket address, including any IPv6 scope
         */
        public InetSocketAddress peer() { return peer; }

        /**
         * Use this budget to bound any external work performed inside the callback.
         * @return the positive remaining time, rounded down to whole milliseconds
         * @throws BigipException if the inspection expired or the connection is inactive
         */
        public Duration remaining() { return Duration.ofMillis(Native.remaining(token)); }

        /**
         * Performs one TLS read using the inspection deadline.
         * @param capacity the maximum byte count, from 1 through 65536
         * @return the bytes read, or an empty array at end of stream
         * @throws BigipException if the read is invalid or fails
         */
        public byte[] read(int capacity) { return Native.read(token, capacity); }

        /**
         * Performs one TLS write using the inspection deadline.
         * @param bytes 1 through 65536 bytes of reviewed application data
         * @return the byte count accepted, which may be shorter than the input
         * @throws BigipException if the write is invalid or fails
         */
        public int write(byte[] bytes) { return Native.write(token, Objects.requireNonNull(bytes, "bytes")); }

        /**
         * Flushes pending TLS output using the inspection deadline.
         * @throws BigipException if the flush is invalid or fails
         */
        public void flush() { Native.flush(token); }
    }

    /**
     * Opens a fresh TLS connection to a resolved socket address. Verifies the chain and DNS name
     * against the explicit trust roots in either SNI mode. Sends no application data.
     * Physical member attribution for a shared endpoint requires separate evidence.
     *
     * @param endpoint resolved socket address with a nonzero port
     * @param verificationName DNS name to verify against the served certificate
     * @param sni whether to include that name in the SNI extension
     * @param trustRoots trusted PEM certificates
     * @param timeout positive connection and handshake deadline, rounded up to milliseconds
     * @return the verified observation
     * @throws IllegalArgumentException if the endpoint or timeout is invalid
     * @throws IOException if a local trust-root file cannot be read
     * @throws BigipException if the native probe cannot verify the handshake
     */
    public static Observation probe(InetSocketAddress endpoint, String verificationName, Sni sni,
                                    CaCertificates trustRoots, Duration timeout) throws IOException {
        var input = inputs(endpoint, verificationName, sni, trustRoots, timeout);
        var result = Native.probe(input.endpoint, input.name, input.mode, input.roots, input.milliseconds);
        return new Observation(endpoint, verificationName, sni, result);
    }

    /**
     * Verifies a fresh TLS connection, then invokes the inspector once on the current thread.
     * The socket closes before the method returns or throws. The deadline covers the handshake
     * and inspection. Bound external work using {@link Connection#remaining()}; the native
     * deadline cannot interrupt application code or accept a late result. For a shared address,
     * establish physical member attribution independently.
     *
     * @param <T> the callback result type
     * @param <E> the callback exception type
     * @param endpoint resolved socket address with a nonzero port
     * @param verificationName DNS name to verify against the served certificate
     * @param sni whether to include that name in the SNI extension
     * @param trustRoots trusted PEM certificates
     * @param timeout positive handshake and inspection deadline, rounded up to milliseconds
     * @param inspector callback receiving the borrowed connection after trust verification
     * @return the verified observation and accepted callback result
     * @throws IOException if a local trust-root file cannot be read
     * @throws BigipException if the native handshake or inspection fails
     * @throws E if the inspector throws
     */
    public static <T, E extends Throwable> Inspection<T> inspect(
            InetSocketAddress endpoint, String verificationName, Sni sni, CaCertificates trustRoots,
            Duration timeout, Inspector<T, E> inspector) throws IOException, E {
        Objects.requireNonNull(inspector, "inspector");
        var input = inputs(endpoint, verificationName, sni, trustRoots, timeout);
        var invocation = new Invocation<>(endpoint, inspector);
        Native.inspect(input.endpoint, input.name, input.mode, input.roots, input.milliseconds, invocation);
        return invocation.accepted;
    }

    private record Inputs(byte[] endpoint, byte[] name, int mode, byte[] roots, long milliseconds) {}

    private static Inputs inputs(InetSocketAddress endpoint, String verificationName, Sni sni,
                                 CaCertificates trustRoots, Duration timeout) throws IOException {
        byte[] name = NativeText.encode(verificationName, "verification name");
        int mode = switch (Objects.requireNonNull(sni, "sni")) {
            case NAMED -> 1;
            case OMIT -> 2;
        };
        return new Inputs(endpointText(endpoint), name, mode, pemText(trustRoots), positiveMilliseconds(timeout));
    }

    /** @hidden Packs the literal socket address for a native binding call. */
    public static byte[] endpointText(InetSocketAddress endpoint) {
        var address = Objects.requireNonNull(endpoint, "endpoint").getAddress();
        if (address == null || endpoint.getPort() == 0) {
            throw new IllegalArgumentException("The probe requires a resolved address and nonzero port");
        }
        var host = address.getHostAddress();
        if (address instanceof Inet6Address ipv6) {
            // The native socket parser accepts scope IDs as numbers.
            int scope = host.indexOf('%');
            if (scope >= 0) host = host.substring(0, scope) + "%" + ipv6.getScopeId();
            host = "[" + host + "]";
        }
        return NativeText.encode(host + ":" + endpoint.getPort(), "endpoint");
    }

    static byte[] pemText(CaCertificates trustRoots) throws IOException {
        Objects.requireNonNull(trustRoots, "trustRoots");
        String pem = trustRoots.file == null ? trustRoots.pem : Files.readString(Path.of(trustRoots.file));
        return NativeText.encode(pem, "trust roots");
    }

    /** @hidden Copies the numeric address returned by the native collector. */
    public static InetSocketAddress socketAddress(String ip, int port, int scope) {
        try {
            // Native supplies a numeric literal without a scope suffix.
            var literal = InetAddress.getByName(ip);
            if (ip.indexOf(':') >= 0) {
                byte[] octets = literal.getAddress();
                if (octets.length == 4) {
                    // InetAddress parses IPv4-mapped IPv6 literals as IPv4.
                    var mapped = new byte[16];
                    mapped[10] = mapped[11] = (byte) 0xff;
                    System.arraycopy(octets, 0, mapped, 12, 4);
                    octets = mapped;
                }
                literal = Inet6Address.getByAddress(null, octets, scope);
            }
            return new InetSocketAddress(literal, port);
        } catch (UnknownHostException malformed) {
            throw new IllegalStateException("Invalid native socket address", malformed);
        }
    }

    /** @hidden Copies a handshake from the native observation layout. */
    public static Observation nativeObservation(InetSocketAddress endpoint, Object[] result) {
        var mode = switch (Math.toIntExact((long) result[5])) {
            case 1 -> Sni.NAMED;
            case 2 -> Sni.OMIT;
            default -> throw new IllegalStateException("Unknown native TLS SNI mode");
        };
        return new Observation(endpoint, NativeText.decode((byte[]) result[4]), mode, result);
    }

    static final class Invocation<T, E extends Throwable> {
        private final InetSocketAddress endpoint;
        private final Inspector<T, E> inspector;
        private Inspection<T> accepted;

        Invocation(InetSocketAddress endpoint, Inspector<T, E> inspector) {
            this.endpoint = endpoint;
            this.inspector = inspector;
        }

        // Called by JNI while the connection and native summary are borrowed.
        private Object run(long token, Object[] result, String localIp, int localPort, int localScope,
                         String peerIp, int peerPort, int peerScope) throws E {
            var observation = nativeObservation(endpoint, result);
            var connection = new Connection(token, observation, socketAddress(localIp, localPort, localScope),
                                            socketAddress(peerIp, peerPort, peerScope));
            accepted = new Inspection<>(observation, inspector.inspect(connection));
            return accepted.value();
        }
    }

    static long positiveMilliseconds(Duration timeout) {
        Objects.requireNonNull(timeout, "timeout");
        if (timeout.isNegative() || timeout.isZero()) {
            throw new IllegalArgumentException("The probe timeout must be positive");
        }
        try {
            return Math.addExact(timeout.toMillis(), timeout.getNano() % 1_000_000 == 0 ? 0 : 1);
        } catch (ArithmeticException overflow) {
            throw new IllegalArgumentException("The probe timeout exceeds the millisecond range", overflow);
        }
    }

    private static final class Native {
        static { NativeLibrary.load(); }

        private static native Object[] probe(byte[] endpoint, byte[] verificationName, int sni,
                                             byte[] caPem, long timeoutMs);
        private static native void inspect(byte[] endpoint, byte[] verificationName, int sni,
                                           byte[] caPem, long timeoutMs, Invocation<?, ?> invocation);
        private static native long remaining(long token);
        private static native byte[] read(long token, int capacity);
        private static native int write(long token, byte[] bytes);
        private static native void flush(long token);
    }
}
