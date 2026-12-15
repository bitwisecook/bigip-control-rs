// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package org.tcllsp.bigip;

import java.net.Inet6Address;
import java.net.InetAddress;
import java.net.UnknownHostException;
import java.nio.charset.StandardCharsets;
import java.util.Objects;
import java.util.Optional;
import java.util.OptionalLong;

/**
 * An immutable BIG-IP destination.
 *
 * @param host IPv4, IPv6 or an FQDN
 * @param folder partition/folder path, when present
 * @param routeDomain unsigned 32-bit route-domain ID, when present
 * @param port explicit port, when present
 */
public record Endpoint(Host host, Optional<String> folder, OptionalLong routeDomain, Optional<Port> port) {
    /** Variant of host used by a destination. */
    public sealed interface Host permits Ip, Fqdn {}

    /**
     * A literal IP address.
     *
     * @param address network address
     */
    public record Ip(InetAddress address) implements Host {}

    /**
     * A DNS hostname.
     *
     * @param name fully qualified name
     */
    public record Fqdn(String name) implements Host {}

    /**
     * A TCP or UDP port.
     *
     * @param number port number, with zero meaning any port
     * @param spelling original BIG-IP port spelling
     */
    public record Port(int number, String spelling) {}

    /**
     * Parse a destination locally with the BIG-IP value parser. This does no DNS lookup.
     * Extract the SDK for your platform and save the complete example below as
     * {@code BigipEndpoint.java} at the root of the SDK. With JDK 17 or newer, run
     * <pre>{@code
     * java --enable-native-access=ALL-UNNAMED -Djava.library.path=packages \
     *   -cp packages/bigip-control-0.1.0.jar BigipEndpoint.java
     * }</pre>
     *
     * {@snippet file="BigipEndpoint.java"}
     *
     * @param source BIG-IP destination
     * @return the parsed endpoint
     * @throws IllegalArgumentException if the destination is invalid
     */
    public static Endpoint parse(String source) {
        Objects.requireNonNull(source);
        if (!StandardCharsets.UTF_8.newEncoder().canEncode(source) || source.indexOf(0) >= 0) {
            throw new IllegalArgumentException("Invalid UTF-8 destination");
        }
        return Native.parse(source.getBytes(StandardCharsets.UTF_8));
    }

    private static String text(byte[] bytes) {
        return new String(bytes, StandardCharsets.UTF_8);
    }

    private static final class Native {
        static { System.loadLibrary("bigip_control_jni"); }

        private static native Endpoint parse(byte[] source);

        private static Endpoint decode(byte[] name, byte[] bytes, byte[] folder,
                                       long domain, int port, byte[] spelling) throws UnknownHostException {
            Host host;
            if (bytes == null) {
                host = new Fqdn(text(name));
            } else {
                host = new Ip(bytes.length == 16
                    ? Inet6Address.getByAddress(null, bytes, -1) : InetAddress.getByAddress(bytes));
            }
            return new Endpoint(host, Optional.ofNullable(folder).map(Endpoint::text),
                domain < 0 ? OptionalLong.empty() : OptionalLong.of(domain),
                spelling == null ? Optional.empty() : Optional.of(new Port(port, text(spelling))));
        }

        private static void invalid(byte[] message) {
            throw new IllegalArgumentException(message == null ? "Invalid destination" : text(message));
        }
    }
}
