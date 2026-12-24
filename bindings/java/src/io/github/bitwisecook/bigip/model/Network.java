// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.model;


import java.net.InetAddress;
import java.util.Objects;

/**
 * An address and the length of its prefix, such as {@code 10.0.0.0%5/8}. It keeps the bits of a host.
 *
 * @param address the address
 * @param prefix number of the fixed bits
 */
public record Network(Address address, int prefix) {
    /** Makes sure that the prefix fits the address. */
    public Network {
        Objects.requireNonNull(address, "address");
        if (prefix < 0 || prefix > bits(address)) {
            throw new IllegalArgumentException(address + " has no prefix of " + prefix + " bits");
        }
    }

    private static int bits(Address address) { return address.address().getAddress().length * 8; }

    /**
     * Reads a network in the syntax of BIG-IP. A text without a length is one address, and
     * {@code any} is every address.
     *
     * @param text the text
     * @return the network
     * @throws IllegalArgumentException if the text is not a network
     */
    public static Network parse(String text) {
        int slash = text.indexOf('/');
        var address = Address.parse(slash < 0 ? text : text.substring(0, slash));
        if (slash < 0) return new Network(address, text.startsWith("any") ? 0 : bits(address));
        return new Network(address, Integer.parseInt(text.substring(slash + 1)));
    }

    /**
     * Returns whether an address is in the network. It does not compare the route domain.
     *
     * @param other address
     * @return true if the fixed bits are equal
     */
    public boolean contains(InetAddress other) {
        byte[] own = address.address().getAddress(), theirs = other.getAddress();
        if (own.length != theirs.length) return false;
        for (int bit = 0; bit < prefix; bit++) {
            if (((own[bit / 8] ^ theirs[bit / 8]) & (0x80 >> bit % 8)) != 0) return false;
        }
        return true;
    }

    /** {@return the network in the syntax of BIG-IP} */
    @Override
    public String toString() { return address + "/" + prefix; }
}
