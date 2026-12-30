// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.driver;

import java.time.Instant;
import java.util.List;
import java.util.Objects;
import java.util.Optional;
import io.github.bitwisecook.bigip.NativeLibrary;
import io.github.bitwisecook.bigip.NativeText;
import io.github.bitwisecook.bigip.model.Endpoint;

/** The inputs and owned evidence for an exact client-side TCP lookup. */
public final class TcpEvidence {
    private TcpEvidence() {}

    /**
     * The enrolled physical appliance and its reviewed software.
     * @param member normalized base MAC identity
     * @param version running TMOS version
     * @param build running TMOS build
     */
    public record Identity(String member, String version, String build) {}

    /**
     * Both client-side endpoints. Lookups require literal IP addresses, ports and explicit route domains.
     * @param client client source endpoint
     * @param listener listener destination endpoint
     */
    public record Tuple(Endpoint client, Endpoint listener) {}

    /**
     * The approved group and complete CM peer list.
     * @param group qualified floating traffic group
     * @param local expected owning CM device
     * @param members all reviewed CM devices, including the owner
     */
    public record Owner(String group, String local, List<String> members) {
        /** Copies the peer list into an immutable value. */
        public Owner { members = List.copyOf(members); }
    }

    /** The checks required before and after the table lookup. */
    public sealed interface Scope permits Exact, Owned, LocalListener, FloatingListener {}

    /** Verify the physical member and running software. */
    public record Exact() implements Scope {}

    /**
     * Also verify the owner of the floating group.
     * @param owner the reviewed group and members
     */
    public record Owned(Owner owner) implements Scope {}

    /**
     * Verify the named local-only listener binding.
     * @param virtualServer full virtual server path
     * @param virtualAddress full virtual address path
     */
    public record LocalListener(String virtualServer, String virtualAddress) implements Scope {}

    /**
     * Verify the named floating listener and its owner.
     * @param virtualServer full virtual server path
     * @param virtualAddress full virtual address path
     * @param owner reviewed floating group and members
     */
    public record FloatingListener(String virtualServer, String virtualAddress, Owner owner) implements Scope {}

    /** Outcomes of the complete scoped read. */
    public sealed interface Match permits Absent, Unique, Ambiguous {}

    /** No matching row. */
    public record Absent() implements Match {}

    /**
     * The one matching row.
     * @param clientSide client source and listener destination
     * @param translatedSource translated source, if observed
     * @param origin server destination, if observed
     */
    public record Unique(Tuple clientSide, Optional<Endpoint> translatedSource, Optional<Endpoint> origin)
        implements Match {}

    /**
     * More than one row matches.
     * @param count exact matching row count
     */
    public record Ambiguous(long count) implements Match {}

    /**
     * Owned evidence of the completed read.
     * @param device confirmed physical appliance and software
     * @param query exact client-side tuple
     * @param observedAt wall time recorded immediately before dispatch
     * @param match absent, unique or ambiguous
     */
    public record Sample(Identity device, Tuple query, Instant observedAt, Match match) {}

    private record Address(byte[] literal, int port, long routeDomain) {
        static Address of(Endpoint endpoint) {
            if (!(endpoint.host() instanceof Endpoint.Ip ip) || endpoint.folder().isPresent()) {
                throw new IllegalArgumentException("TCP evidence requires a literal unqualified IP address");
            }
            int port = endpoint.port().orElseThrow(() -> new IllegalArgumentException("Missing TCP port")).number();
            long domain = endpoint.routeDomain().orElseThrow(
                () -> new IllegalArgumentException("Missing explicit route domain"));
            var literal = ip.address().getHostAddress();
            if (port < 1 || port > 65_535 || domain < 0 || domain > 0xffff_ffffL || literal.contains("%")) {
                throw new IllegalArgumentException("Invalid TCP port, route domain or scoped IP address");
            }
            return new Address(NativeText.encode(literal, "IP address"), port, domain);
        }
    }

    /** Immutable native arguments built before starting the call. */
    static final class Request {
        private final Address client;
        private final Address listener;
        private final byte[][] fields;
        private final int kind;

        Request(Tuple query, Identity expected, Scope scope) {
            client = Address.of(query.client());
            listener = Address.of(query.listener());
            Owner owner = switch (scope) {
                case Owned(var value) -> Objects.requireNonNull(value, "owner");
                case FloatingListener(var server, var address, var value) -> Objects.requireNonNull(value, "owner");
                default -> null;
            };
            var names = switch (scope) {
                case LocalListener(var server, var address) -> new String[] {server, address};
                case FloatingListener(var server, var address, var value) -> new String[] {server, address};
                default -> null;
            };
            kind = switch (scope) {
                case Exact ignored -> 1;
                case Owned ignored -> 2;
                case LocalListener ignored -> 3;
                case FloatingListener ignored -> 4;
            };
            fields = new byte[7 + (owner == null ? 0 : owner.members().size())][];
            fields[0] = NativeText.encode(expected.member(), "physical member");
            fields[1] = NativeText.encode(expected.version(), "TMOS version");
            fields[2] = NativeText.encode(expected.build(), "TMOS build");
            if (names != null) {
                fields[3] = NativeText.encode(names[0], "virtual server");
                fields[4] = NativeText.encode(names[1], "virtual address");
            }
            if (owner != null) {
                fields[5] = NativeText.encode(owner.group(), "traffic group");
                fields[6] = NativeText.encode(owner.local(), "local CM device");
                for (int i = 0; i < owner.members().size(); i++) {
                    fields[7 + i] = NativeText.encode(owner.members().get(i), "CM device");
                }
            }
        }

        Sample read(long connection, long providers, long call) {
            var raw = Native.read(connection, providers, client.literal(), client.port(), client.routeDomain(),
                listener.literal(), listener.port(), listener.routeDomain(), kind, fields, call);
            var identity = new Identity(string(raw[0]), string(raw[1]), string(raw[2]));
            var query = new Tuple(endpoint(raw[3]), endpoint(raw[4]));
            var time = Instant.ofEpochSecond((long)raw[5], (long)raw[6]);
            var match = switch (Math.toIntExact((long)raw[7])) {
                case 1 -> new Absent();
                case 2 -> new Unique(new Tuple(endpoint(raw[9]), endpoint(raw[10])),
                    Optional.ofNullable(raw[11]).map(Request::endpoint), Optional.ofNullable(raw[12]).map(Request::endpoint));
                case 3 -> new Ambiguous((long)raw[8]);
                default -> throw new IllegalStateException("Unknown native TCP match");
            };
            return new Sample(identity, query, time, match);
        }

        private static String string(Object text) { return NativeText.decode((byte[])text); }

        private static Endpoint endpoint(Object raw) {
            var values = (Object[])raw;
            var literal = string(values[0]);
            long domain = (long)values[1];
            String suffix = domain < 0 ? "" : "%" + domain;
            return Endpoint.parse(literal + suffix + (literal.contains(":") ? "." : ":") + values[2]);
        }
    }

    private static final class Native {
        static { NativeLibrary.load(); }

        private static native Object[] read(long connection, long providers, byte[] client, int clientPort, long clientDomain,
                                            byte[] listener, int listenerPort, long listenerDomain, int scope,
                                            byte[][] fields, long call);
    }
}
