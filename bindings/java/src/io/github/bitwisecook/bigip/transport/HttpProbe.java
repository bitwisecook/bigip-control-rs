// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.transport;

import io.github.bitwisecook.bigip.NativeLibrary;
import io.github.bitwisecook.bigip.NativeText;
import io.github.bitwisecook.bigip.errors.BigipException;
import java.io.IOException;
import java.net.InetSocketAddress;
import java.time.Duration;
import java.time.Instant;
import java.util.ArrayList;
import java.util.List;
import java.util.Objects;

/** Collects exact-protocol application HTTP evidence from a pinned native socket. */
public final class HttpProbe {
    private HttpProbe() {}

    /** Exact HTTP version to use. */
    public enum Protocol {
        HTTP_1_0(1), HTTP_1_1(2), HTTP_2(3), HTTP_3(4);

        private final int code;
        Protocol(int code) { this.code = code; }

        private static Protocol decode(long code) {
            for (var value : values()) if (value.code == code) return value;
            throw new IllegalStateException("Unknown native HTTP probe protocol");
        }
    }

    /** Methods permitted for collecting response headers. */
    public enum Method {
        HEAD(1), GET(2);

        private final int code;
        Method(int code) { this.code = code; }

        private static Method decode(long code) {
            for (var value : values()) if (value.code == code) return value;
            throw new IllegalStateException("Unknown native HTTP probe method");
        }
    }

    /** The trust policy applied on the response socket. */
    public sealed interface Trust permits Plain, Tls {}

    /** Explicit cleartext HTTP. */
    public record Plain() implements Trust {}

    /**
     * TLS verification for the request authority.
     * @param roots exclusive CA roots, or null to use the public Web PKI bundle
     * @param leafSha256 optional exact 32-byte SHA-256 digest of the DER leaf
     */
    public record Tls(CaCertificates roots, byte[] leafSha256) implements Trust {
        public Tls {
            leafSha256 = fingerprint(leafSha256);
        }

        /** @return an owned copy of the exact leaf pin, or null */
        @Override public byte[] leafSha256() {
            return leafSha256 == null ? null : leafSha256.clone();
        }
    }

    /**
     * One request from an operator-approved vantage.
     * @param endpoint resolved socket address with nonzero port
     * @param vantage vantage from which to collect evidence
     * @param scopeRevision reviewed scope of the request
     * @param authority HTTP authority and TLS verification name
     * @param resource origin-form path and optional query
     * @param httpHost optional HTTP/1.x Host override, or null
     * @param protocol exact version to use
     * @param method HEAD or GET
     * @param trust explicit transport and trust policy
     * @param timeout positive limit through complete response headers
     */
    public record Request(InetSocketAddress endpoint, String vantage, String scopeRevision,
                          String authority, String resource, String httpHost, Protocol protocol,
                          Method method, Trust trust, Duration timeout) {}

    /**
     * Certificate facts verified on the socket that served the response.
     * @param name verified authority name or IP
     * @param leafSha256 exact SHA-256 digest of the DER leaf
     * @param rootsSha256 explicit root-set fingerprint, or null for public Web PKI roots
     */
    public record VerifiedTrust(String name, byte[] leafSha256, byte[] rootsSha256) {
        public VerifiedTrust {
            leafSha256 = fingerprint(Objects.requireNonNull(leafSha256, "leaf fingerprint"));
            rootsSha256 = fingerprint(rootsSha256);
        }

        /** @return an owned copy of the serving leaf fingerprint */
        @Override public byte[] leafSha256() { return leafSha256.clone(); }

        /** @return an owned copy of the root-set fingerprint, or null */
        @Override public byte[] rootsSha256() {
            return rootsSha256 == null ? null : rootsSha256.clone();
        }
    }

    /** One retained header pair. Repeated headers are separate records. */
    public record Header(String name, String value) {}

    /**
     * Independently owned evidence from a single application response.
     * @param endpoint the approved literal endpoint
     * @param vantage the operator-provided vantage
     * @param scopeRevision the reviewed request scope
     * @param authority the authority used by the request
     * @param resource the origin-form request target
     * @param httpHost the optional Host override, or null
     * @param peer the actual remote socket address
     * @param local the actual local socket address, or null if unavailable
     * @param startedAt time at the start of collection
     * @param headersElapsed monotonic time through complete response headers
     * @param requestedProtocol exact version requested
     * @param observedProtocol exact version observed
     * @param method request method
     * @param verified verified TLS trust, or null for cleartext
     * @param status response status, including redirects and errors
     * @param headers the bounded retained response header pairs
     */
    public record Evidence(InetSocketAddress endpoint, String vantage, String scopeRevision,
                           String authority, String resource, String httpHost,
                           InetSocketAddress peer, InetSocketAddress local, Instant startedAt,
                           Duration headersElapsed, Protocol requestedProtocol, Protocol observedProtocol,
                           Method method, VerifiedTrust verified, int status, List<Header> headers) {
        public Evidence {
            headers = List.copyOf(headers);
        }
    }

    /**
     * Collect one response in process on the calling thread. The probe does not redirect,
     * retry, change protocol or collect the response body. Failures carry typed SDK errors.
     * To call off-thread, use a platform executor that owns the blocking call.
     *
     * @param request the reviewed pinned request
     * @return owned header, network and trust evidence
     * @throws BigipException if the native probe cannot produce evidence
     * @throws IOException if a local root file cannot be read
     */
    public static Evidence observe(Request request) throws IOException {
        Objects.requireNonNull(request, "request");
        Trust trust = Objects.requireNonNull(request.trust(), "trust");
        byte[] roots = null, leaf = null;
        if (trust instanceof Tls tls) {
            if (tls.roots() != null) roots = TlsHandshake.pemText(tls.roots());
            leaf = tls.leafSha256();
        }
        byte[][] fields = {
            TlsHandshake.endpointText(request.endpoint()), NativeText.encode(request.vantage(), "vantage"),
            NativeText.encode(request.scopeRevision(), "scope revision"), NativeText.encode(request.authority(), "authority"),
            NativeText.encode(request.resource(), "resource"),
            request.httpHost() == null ? null : NativeText.encode(request.httpHost(), "Host override"), roots, leaf,
        };
        return decode(Native.observe(fields, request.protocol().code, request.method().code,
            trust instanceof Plain ? 1 : 2, TlsHandshake.positiveMilliseconds(request.timeout())));
    }

    private static byte[] fingerprint(byte[] digest) {
        if (digest == null) return null;
        if (digest.length != 32) throw new IllegalArgumentException("Expected 32 HTTP probe fingerprint bytes");
        return digest.clone();
    }

    private static Evidence decode(Object[] result) {
        var addresses = (Object[]) result[0];
        var scope = (Object[]) result[1];
        var time = (Object[]) result[2];
        var protocol = (Object[]) result[3];
        var trust = (Object[]) result[4];
        var headers = new ArrayList<Header>();
        for (Object value : (Object[]) result[5]) {
            var pair = (Object[]) value;
            headers.add(new Header(decodeText(pair[0]), decodeText(pair[1])));
        }
        return new Evidence(socket(addresses[0]), decodeText(scope[0]), decodeText(scope[1]),
            decodeText(scope[2]), decodeText(scope[3]), decodeText(scope[4]), socket(addresses[1]),
            socket(addresses[2]), Instant.ofEpochSecond((long) time[0], (long) time[1]),
            Duration.ofSeconds((long) time[2], (long) time[3]), Protocol.decode((long) protocol[0]),
            Protocol.decode((long) protocol[1]), Method.decode((long) protocol[2]),
            trust == null ? null : new VerifiedTrust(decodeText(trust[0]), (byte[]) trust[1], (byte[]) trust[2]),
            Math.toIntExact((long) protocol[3]), headers);
    }

    private static String decodeText(Object value) {
        return value == null ? null : NativeText.decode((byte[]) value);
    }

    private static InetSocketAddress socket(Object value) {
        if (value == null) return null;
        // The native SDK supplies a SocketAddr formatted as a numeric literal.
        String address = decodeText(value);
        int port = address.lastIndexOf(':');
        String ip = address.substring(0, port);
        if (ip.startsWith("[")) ip = ip.substring(1, ip.length() - 1);
        int suffix = ip.lastIndexOf('%');
        int scope = suffix < 0 ? 0 : Integer.parseInt(ip.substring(suffix + 1));
        if (suffix >= 0) ip = ip.substring(0, suffix);
        return TlsHandshake.socketAddress(ip, Integer.parseInt(address.substring(port + 1)), scope);
    }

    private static final class Native {
        static { NativeLibrary.load(); }

        private static native Object[] observe(byte[][] fields, int protocol, int method, int trust, long timeoutMs);
    }
}
