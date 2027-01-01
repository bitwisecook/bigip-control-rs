// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import java.util.ArrayList;
import java.util.List;
import java.util.Optional;

/**
 * Effective SSL profile settings resolved from one view.
 *
 * @param path qualified profile path
 * @param side the BIG-IP side of the profile
 * @param ciphers the effective cipher selection, if known
 * @param postQuantumGroups the usable groups, if known. A present empty list means no group.
 */
public record SslProfileFinding(String path, Side side, Optional<CipherSelection> ciphers,
                                Optional<List<String>> postQuantumGroups) {
    /** Copies the supplied group list when present. */
    public SslProfileFinding {
        postQuantumGroups = postQuantumGroups.map(List::copyOf);
    }

    /** The BIG-IP side of the configured profile. */
    public enum Side {
        /** Connections from clients. */
        CLIENTSIDE,
        /** Connections to pool members. */
        SERVERSIDE
    }

    /** A cipher string or a named cipher group. */
    public sealed interface CipherSelection permits CipherSuites, CipherGroup {}

    /**
     * The effective cipher suite string.
     *
     * @param value cipher suite expression
     */
    public record CipherSuites(String value) implements CipherSelection {}

    /**
     * The effective named cipher group.
     *
     * @param path qualified cipher group path
     */
    public record CipherGroup(String path) implements CipherSelection {}

    static List<SslProfileFinding> decode(Object[] tree) {
        var profiles = new ArrayList<SslProfileFinding>();
        for (var item : tree) {
            var row = (Object[]) item;
            var side = switch ((int) FromNative.number(row[1])) {
                case 1 -> Side.CLIENTSIDE;
                case 2 -> Side.SERVERSIDE;
                default -> throw new IllegalStateException("Unknown native SSL profile side");
            };
            CipherSelection ciphers = switch ((int) FromNative.number(row[2])) {
                case 0 -> null;
                case 1 -> new CipherSuites(FromNative.text(row[3]));
                case 2 -> new CipherGroup(FromNative.text(row[3]));
                default -> throw new IllegalStateException("Unknown native SSL cipher selection");
            };
            Optional<List<String>> groups = Optional.empty();
            if (row[4] instanceof Object[] values) {
                var names = new ArrayList<String>(values.length);
                for (var value : values) names.add(FromNative.text(value));
                groups = Optional.of(names);
            }
            profiles.add(new SslProfileFinding(FromNative.text(row[0]), side, Optional.ofNullable(ciphers), groups));
        }
        return List.copyOf(profiles);
    }
}
