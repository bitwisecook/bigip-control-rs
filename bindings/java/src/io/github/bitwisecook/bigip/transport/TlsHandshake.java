// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.transport;

import io.github.bitwisecook.bigip.NativeLibrary;
import io.github.bitwisecook.bigip.NativeText;
import io.github.bitwisecook.bigip.errors.BigipException;
import java.io.IOException;
import java.net.Inet6Address;
import java.net.InetSocketAddress;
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
        byte[] place = NativeText.encode(host + ":" + endpoint.getPort(), "endpoint");
        byte[] name = NativeText.encode(verificationName, "verification name");
        int mode = switch (Objects.requireNonNull(sni, "sni")) {
            case NAMED -> 1;
            case OMIT -> 2;
        };
        long milliseconds = positiveMilliseconds(timeout);
        Objects.requireNonNull(trustRoots, "trustRoots");
        String pem = trustRoots.file == null ? trustRoots.pem : Files.readString(Path.of(trustRoots.file));
        var result = Native.probe(place, name, mode, NativeText.encode(pem, "trust roots"), milliseconds);
        return new Observation(endpoint, verificationName, sni, result);
    }

    private static long positiveMilliseconds(Duration timeout) {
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
    }
}
