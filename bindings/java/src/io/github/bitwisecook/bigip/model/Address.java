// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.model;


import java.net.InetAddress;
import java.util.Objects;
import java.util.OptionalLong;

/**
 * An IP address with its route domain, such as {@code 10.0.0.1%5}.
 *
 * @param address IPv4 or IPv6 address
 * @param routeDomain route domain, or empty for the default of the partition
 */
public record Address(InetAddress address, OptionalLong routeDomain) {
    /** Makes sure that no value is null. */
    public Address {
        Objects.requireNonNull(address, "address");
        Objects.requireNonNull(routeDomain, "routeDomain");
    }

    /**
     * Makes an address without a route domain.
     *
     * @param address IPv4 or IPv6 address
     */
    public Address(InetAddress address) { this(address, OptionalLong.empty()); }

    /**
     * Reads an address in the syntax of BIG-IP. {@code any} and {@code any6} are every address. It
     * does not use DNS.
     *
     * @param text the text
     * @return the address
     * @throws IllegalArgumentException if the text is not an address
     */
    public static Address parse(String text) {
        var plain = text.startsWith("any6") ? "::" + text.substring(4)
            : text.startsWith("any") ? "0.0.0.0" + text.substring(3) : text;
        var endpoint = Endpoint.parse(plain);
        if (endpoint.port().isEmpty() && endpoint.folder().isEmpty() && endpoint.host() instanceof Endpoint.Ip ip) {
            return new Address(ip.address(), endpoint.routeDomain());
        }
        throw new IllegalArgumentException(text + " is not an address");
    }

    /** {@return the address in the syntax of BIG-IP} */
    @Override
    public String toString() {
        return Endpoint.text(address) + (routeDomain.isPresent() ? "%" + routeDomain.getAsLong() : "");
    }
}
