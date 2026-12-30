// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.profile;

import java.net.Inet6Address;
import java.net.InetAddress;
import java.time.Instant;
import java.util.List;
import java.util.Map;
import java.util.Objects;
import java.util.Optional;
import java.util.OptionalInt;
import java.util.OptionalLong;

/**
 * A conjunction of endpoint selectors and a positive row budget.
 *
 * @param endpoints endpoint selectors
 * @param maxRows largest admissible result
 */
public record ConnectionLookup(Map<End, Match> endpoints, int maxRows) {
    /** One endpoint of the connection whose address or port is selected. */
    public enum End {
        /** External source. */
        CLIENT(0),
        /** Listener on the device. */
        LISTENER(1),
        /** Source of the device on the server leg. */
        TRANSLATED_SOURCE(2),
        /** Selected server. */
        ORIGIN(3);

        final int nativeRole;

        End(int nativeRole) { this.nativeRole = nativeRole; }
    }

    /** Copies the selectors and checks the query before a driver can send it. */
    public ConnectionLookup {
        endpoints = Map.copyOf(endpoints);
        if (endpoints.isEmpty() || maxRows <= 0)
            throw new IllegalArgumentException("A connection lookup needs a selector and a positive row budget");
    }

    /**
     * Match one endpoint by IP address, port, or both.
     *
     * @param ip address, if selected
     * @param routeDomain explicit BIG-IP route domain, when supplied with an address
     * @param port positive TCP or UDP port, if selected
     */
    public record Match(Optional<InetAddress> ip, OptionalLong routeDomain, OptionalInt port) {
        /** Checks the match and its native ranges. */
        public Match {
            Objects.requireNonNull(ip, "ip");
            if (ip.isEmpty() && (port.isEmpty() || routeDomain.isPresent()))
                throw new IllegalArgumentException("Select an address or port and use a route domain only with an address");
            if (ip.orElse(null) instanceof Inet6Address address && address.getHostAddress().indexOf('%') >= 0)
                throw new IllegalArgumentException("Supply an IPv6 address without an interface zone");
            if (routeDomain.isPresent() && (routeDomain.getAsLong() < 0 || routeDomain.getAsLong() > 0xffff_ffffL))
                throw new IllegalArgumentException("Route domain is outside the unsigned 32-bit range");
            if (port.isPresent() && (port.getAsInt() <= 0 || port.getAsInt() > 65535))
                throw new IllegalArgumentException("Port must be from 1 through 65535");
        }

        /**
         * Matches an IP address.
         * @param ip IP address
         * @param domain optional route domain
         * @return the address match
         */
        public static Match address(InetAddress ip, OptionalLong domain) {
            return new Match(Optional.of(ip), domain, OptionalInt.empty());
        }

        /**
         * Matches a port.
         * @param port positive port
         * @return the port match
         */
        public static Match port(int port) {
            return new Match(Optional.empty(), OptionalLong.empty(), OptionalInt.of(port));
        }

        /**
         * Matches an IP address and port.
         * @param ip IP address
         * @param domain optional route domain
         * @param port positive port
         * @return the address and port match
         */
        public static Match socket(InetAddress ip, OptionalLong domain, int port) {
            return new Match(Optional.of(ip), domain, OptionalInt.of(port));
        }
    }

    /**
     * One scoped observation of a physical member.
     *
     * @param device device that reported the connections
     * @param query exact lookup scope
     * @param readStartedAt host time at the beginning of the read, when available
     * @param connections matching rows
     * @param warning warning from the device, when present
     */
    public record Sample(ConnectionSample.Device device, ConnectionLookup query, Optional<Instant> readStartedAt,
                         List<ConnectionSample.Connection> connections, Optional<String> warning) {
        /** Keeps an immutable copy of the connections. */
        public Sample { connections = List.copyOf(connections); }
    }
}
