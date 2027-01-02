// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.model;

import java.util.Objects;
import java.util.Optional;
import java.util.OptionalInt;

/**
 * Where a monitor sends its probes, such as {@code *:80} or {@code 192.0.2.5:*}.
 *
 * @param address the address, or empty for the address of the member or the node that uses the monitor
 * @param port the port, or empty for the port of the member
 * @param bare true if the text has no port, such as {@code *} for a monitor of the type {@code icmp}
 */
public record ProbeTarget(Optional<Address> address, OptionalInt port, boolean bare) {
    /** Makes sure that the port is valid. */
    public ProbeTarget {
        Objects.requireNonNull(address, "address");
        if (port.isPresent() && (bare || port.getAsInt() < 0 || port.getAsInt() > 65535)) {
            throw new IllegalArgumentException(port.getAsInt() + " is not the port of this target");
        }
    }

    /**
     * Makes a target with a port in its text.
     *
     * @param address the address, or empty for the address of the member or the node
     * @param port the port, or empty for the port of the member
     */
    public ProbeTarget(Optional<Address> address, OptionalInt port) { this(address, port, false); }

    /**
     * Reads the destination of a monitor in the syntax of BIG-IP.
     *
     * @param text the text
     * @return the target
     * @throws IllegalArgumentException if the text is not such a destination
     */
    public static ProbeTarget parse(String text) {
        var leaf = text.substring(text.lastIndexOf('/') + 1);
        if (leaf.equals("*")) return new ProbeTarget(Optional.empty(), OptionalInt.empty(), true);
        boolean six = leaf.startsWith("*.") || leaf.indexOf(':') != leaf.lastIndexOf(':');
        int split = leaf.lastIndexOf(six ? '.' : ':');
        if (split < 0) return new ProbeTarget(Optional.of(Address.parse(leaf)), OptionalInt.empty(), true);
        var host = leaf.substring(0, split);
        var port = leaf.substring(split + 1);
        return new ProbeTarget(host.equals("*") ? Optional.empty() : Optional.of(Address.parse(host)),
            port.equals("*") ? OptionalInt.empty() : OptionalInt.of(Integer.parseInt(port)));
    }

    /** {@return the target in the syntax of BIG-IP} */
    @Override
    public String toString() {
        var host = address.map(Address::toString).orElse("*");
        if (bare) return host;
        return host + (host.indexOf(':') < 0 ? ":" : ".") + (port.isPresent() ? port.getAsInt() : "*");
    }
}
