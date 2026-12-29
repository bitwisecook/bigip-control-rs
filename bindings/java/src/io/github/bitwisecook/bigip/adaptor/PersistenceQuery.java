// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.util.Objects;
import io.github.bitwisecook.bigip.model.Address;

/** An exact selector for a scoped persistence count. */
public sealed interface PersistenceQuery {
    /** {@return the selected IP address and optional BIG-IP route domain} */
    Address address();

    /**
     * Matches records associated with one client address.
     * @param address client address
     */
    record Client(Address address) implements PersistenceQuery {
        /** Checks the address before a read. */
        public Client { check(address); }
    }

    /**
     * Matches records associated with one node address.
     * @param address node address
     */
    record Node(Address address) implements PersistenceQuery {
        /** Checks the address before a read. */
        public Node { check(address); }
    }

    /**
     * Matches records associated with an exact pool member.
     * @param pool fully qualified pool path
     * @param address node address
     * @param port port from 1 through 65535
     */
    record PoolMember(String pool, Address address, int port) implements PersistenceQuery {
        /** Checks the member before a read. */
        public PoolMember {
            check(address);
            if (Objects.requireNonNull(pool, "pool").isEmpty() || port < 1 || port > 65535)
                throw new IllegalArgumentException("A persistence member needs a pool path and a nonzero port");
        }
    }

    private static void check(Address address) {
        Objects.requireNonNull(address, "address");
        if (address.address().getHostAddress().indexOf('%') >= 0)
            throw new IllegalArgumentException("Supply an IPv6 address without an interface zone");
        var domain = address.routeDomain();
        if (domain.isPresent() && (domain.getAsLong() < 0 || domain.getAsLong() > 0xffff_ffffL))
            throw new IllegalArgumentException("Route domain is outside the unsigned 32-bit range");
    }

}
