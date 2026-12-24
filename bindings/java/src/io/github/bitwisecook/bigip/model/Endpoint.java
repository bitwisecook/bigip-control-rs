// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.model;

import java.net.Inet6Address;
import java.net.InetAddress;
import java.net.UnknownHostException;
import java.util.Optional;
import java.util.OptionalLong;
import io.github.bitwisecook.bigip.NativeLibrary;
import io.github.bitwisecook.bigip.NativeText;

/**
 * BIG-IP address with an optional port.
 *
 * <p>Two endpoints are equal if the folder, the address, the route domain and the port number are
 * equal. No route domain is not route domain 0.
 *
 * @param host IP address or DNS name
 * @param folder path of the folder with its partition, if the source has one
 * @param routeDomain unsigned 32-bit route domain, if the source has one
 * @param port port, if the source has one
 */
public record Endpoint(Host host, Optional<String> folder, OptionalLong routeDomain, Optional<Port> port) {
    /** IP address or DNS name. */
    public sealed interface Host permits Ip, Fqdn {}

    /**
     * IP address.
     *
     * @param address IPv4 or IPv6 address
     */
    public record Ip(InetAddress address) implements Host {}

    /**
     * DNS name.
     *
     * @param name full name
     */
    public record Fqdn(String name) implements Host {}

    /**
     * Port.
     *
     * @param number port number, where zero matches all ports
     * @param spelling port as the source has it
     */
    public record Port(int number, String spelling) {
        /** Compares the number. The spelling does not count. */
        @Override
        public boolean equals(Object other) { return other instanceof Port port && port.number == number; }

        @Override
        public int hashCode() { return Integer.hashCode(number); }
    }

    /**
     * Parses a BIG-IP address and port. It does not connect to a device or use DNS.
     *
     * <p>Extract the SDK for your platform. In its root folder, run
     * <pre>{@code
     * java --enable-native-access=ALL-UNNAMED -Djava.library.path=packages \
     *   -cp packages/bigip-control-0.1.0.jar java/examples/model/BigipEndpoint.java
     * }</pre>
     *
     * {@snippet file="model/BigipEndpoint.java"}
     *
     * @param source text in BIG-IP syntax
     * @return the parsed endpoint
     * @throws IllegalArgumentException if the text is not valid
     */
    public static Endpoint parse(String source) {
        return Native.parse(NativeText.encode(source, "destination"));
    }

    /** The shortest text of an IP address, as RFC 5952 writes it. */
    static String text(InetAddress address) {
        if (!(address instanceof Inet6Address)) return address.getHostAddress();
        byte[] bytes = address.getAddress();
        var groups = new int[8];
        for (int i = 0; i < 8; i++) groups[i] = (bytes[2 * i] & 0xff) << 8 | bytes[2 * i + 1] & 0xff;
        int start = -1, length = 1;
        for (int i = 0; i < 8; i++) {
            int end = i;
            while (end < 8 && groups[end] == 0) end++;
            if (end - i > length) {
                start = i;
                length = end - i;
            }
        }
        var out = new StringBuilder();
        for (int i = 0; i < 8; i++) {
            if (i == start) {
                out.append("::");
                i += length - 1;
            } else {
                if (!out.isEmpty() && out.charAt(out.length() - 1) != ':') out.append(':');
                out.append(Integer.toHexString(groups[i]));
            }
        }
        return out.toString();
    }

    /** {@return the endpoint in the syntax of BIG-IP, such as {@code /Common/192.0.2.10%5:443}} */
    @Override
    public String toString() {
        var name = switch (host) {
            case Ip(InetAddress address) -> text(address);
            case Fqdn(String dns) -> dns;
        };
        // An IPv6 address has a point before the port.
        var before = name.indexOf(':') < 0 ? ":" : ".";
        return folder.map(path -> path + "/").orElse("") + name
            + (routeDomain.isPresent() ? "%" + routeDomain.getAsLong() : "")
            + port.map(number -> before + number.spelling()).orElse("");
    }

    /**
     * Resolves the endpoint of a configured pool member. It does not connect to a device or use DNS.
     *
     * @param name full name of the member with its service, such as {@code /Common/192.0.2.10:443}
     * @param address configured address. Without it, the name has the address
     * @return the endpoint, or empty if it is not known, such as for a DNS name without an address
     */
    public static Optional<Endpoint> poolMember(String name, Optional<String> address) {
        return Optional.ofNullable(Native.poolMember(NativeText.encode(name, "member name"),
            address.map(text -> NativeText.encode(text, "address")).orElse(null)));
    }

    private static final class Native {
        static { NativeLibrary.load(); }

        private static native Endpoint parse(byte[] source);
        /** Returns null if the endpoint is not known. */
        private static native Endpoint poolMember(byte[] name, byte[] address);

        private static Endpoint decode(byte[] name, byte[] bytes, byte[] folder,
                                       long domain, int port, byte[] spelling) throws UnknownHostException {
            Host host;
            if (bytes == null) {
                host = new Fqdn(NativeText.decode(name));
            } else {
                host = new Ip(bytes.length == 16
                    ? Inet6Address.getByAddress(null, bytes, -1) : InetAddress.getByAddress(bytes));
            }
            return new Endpoint(host, Optional.ofNullable(folder).map(NativeText::decode),
                domain < 0 ? OptionalLong.empty() : OptionalLong.of(domain),
                spelling == null ? Optional.empty() : Optional.of(new Port(port, NativeText.decode(spelling))));
        }
    }
}
