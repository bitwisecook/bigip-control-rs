// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package io.github.bitwisecook.bigip.adaptor;

import io.github.bitwisecook.bigip.NativeText;
import io.github.bitwisecook.bigip.transport.CaCertificates;
import io.github.bitwisecook.bigip.transport.TlsHandshake;
import io.github.bitwisecook.bigip.transport.TlsServingBridge;
import java.io.IOException;
import java.math.BigInteger;
import java.net.InetSocketAddress;
import java.time.Duration;
import java.util.ArrayList;
import java.util.List;
import java.util.Objects;
import java.util.Optional;

/** Verifies configured and independently observed served certificate evidence for a fleet. */
public final class TlsRollout {
    private TlsRollout() {}

    /** The route by which a listener selects a certificate. */
    public sealed interface Selector permits Profile, IRule, LtmPolicy {}

    /** Profile selection by SNI or by the default profile without SNI. */
    public enum Profile implements Selector {
        /** Select the profile using the requested name. */
        SNI,
        /** Test the default profile without sending a server name. */
        DEFAULT
    }

    /**
     * Reviewed iRule selection.
     * @param path qualified iRule path
     */
    public record IRule(String path) implements Selector {}

    /**
     * Reviewed LTM policy selection.
     * @param path qualified policy path
     */
    public record LtmPolicy(String path) implements Selector {}

    /**
     * A path through a physical listener.
     * @param member physical member identity
     * @param listener qualified virtual server path
     * @param selector reviewed selection route
     * @param serverName name sent as SNI, empty for a default profile
     */
    public record Path(String member, String listener, Selector selector, Optional<String> serverName) {}

    /**
     * The identity of one leaf certificate.
     * @param serial normalized hexadecimal serial
     * @param sha256 hexadecimal SHA-256 leaf digest
     */
    public record Leaf(String serial, String sha256) {}

    /**
     * Approved evidence requirements for one path.
     * @param path physical listener and selection route
     * @param selectorDigest reviewed SHA-256 selector digest
     * @param verificationName expected verified name, including for a default profile
     * @param trustRevision reviewed SHA-256 trust revision
     */
    public record Required(Path path, String selectorDigest, String verificationName, String trustRevision) {}

    /**
     * Approved issuance, scope and evidence window. Times are unsigned whole Unix seconds.
     * @param generation reviewed rollout generation
     * @param scopeRevision reviewed SHA-256 scope revision
     * @param expectedLeaf approved leaf identity
     * @param evidenceNotBefore earliest acceptable observation time
     * @param leafExpiresAt time at which the approved leaf expires
     * @param maxEvidenceAge maximum permitted evidence age in seconds
     * @param required approved paths in report order
     */
    public record Request(String generation, String scopeRevision, Leaf expectedLeaf, BigInteger evidenceNotBefore,
                          BigInteger leafExpiresAt, BigInteger maxEvidenceAge, List<Required> required) {
        /** Takes ownership of an immutable copy of the approved path list. */
        public Request {
            required = List.copyOf(required);
        }
    }

    /**
     * Observed configuration for a path.
     * @param path observed listener and selection route
     * @param observedAt whole Unix seconds
     * @param selectorDigest observed selector digest, if established
     * @param leaf configured leaf, if established
     */
    public record Configured(Path path, BigInteger observedAt, Optional<String> selectorDigest, Optional<Leaf> leaf) {}

    /**
     * Configuration inventory and coverage for the observed scope.
     * @param scopeRevision observed SHA-256 scope revision
     * @param complete whether the inventory covered the full scope
     * @param selections observed configuration
     */
    public record Inventory(String scopeRevision, boolean complete, List<Configured> selections) {
        /** Takes ownership of an immutable copy of the observed selections. */
        public Inventory {
            selections = List.copyOf(selections);
        }
    }

    /**
     * An independent observation of a serving TLS path.
     * @param generation observed rollout generation
     * @param scopeRevision observed SHA-256 scope revision
     * @param path observed listener and selection route
     * @param servingMember attributed physical member, if known
     * @param observedAt whole Unix seconds
     * @param freshHandshake whether this was a fresh handshake
     * @param leaf served leaf, if known
     * @param selectorDigest observed selector digest, if established
     * @param chainVerified whether the chain was independently verified
     * @param trustRevision independently applied trust revision, if recorded
     * @param verifiedName independently verified name, if established
     */
    public record Handshake(String generation, String scopeRevision, Path path, Optional<String> servingMember,
                            BigInteger observedAt, boolean freshHandshake, Optional<Leaf> leaf,
                            Optional<String> selectorDigest, boolean chainVerified, Optional<String> trustRevision,
                            Optional<String> verifiedName) {}

    /** Fleet-wide reasons to withhold completion. */
    public enum ScopeHold {
        /** The rollout has no approved paths. */
        EMPTY_SCOPE,
        /** Approved path identities are invalid or duplicate. */
        INVALID_SCOPE,
        /** The evaluation lies outside the issuance window. */
        OUTSIDE_VALIDITY,
        /** Inventory coverage is incomplete. */
        INCOMPLETE_INVENTORY,
        /** The observed scope has changed. */
        SCOPE_REVISION_CHANGED,
        /** An observed selection lies outside the scope. */
        UNEXPECTED_SELECTION
    }

    /** Evidence outcome for an approved path, in native ABI code order. */
    public enum Status {
        /** No configuration observation exists for the path. */ ABSENT_CONFIGURATION,
        /** More than one configuration observation exists. */ AMBIGUOUS_CONFIGURATION,
        /** The configuration observation is outside the evidence window. */ STALE_CONFIGURATION,
        /** The selector digest could not be established. */ UNVERIFIED_SELECTOR,
        /** The observed selector has changed. */ CHANGED_SELECTOR,
        /** The configured leaf is unknown. */ UNKNOWN_CONFIGURED_LEAF,
        /** The configured leaf differs from the approved leaf. */ WRONG_CONFIGURED_LEAF,
        /** No handshake observation exists for the path. */ MISSING_HANDSHAKE,
        /** The receipt is bound to another generation or scope. */ UNBOUND_HANDSHAKE,
        /** The handshake observation is outside the evidence window. */ STALE_HANDSHAKE,
        /** More than one qualifying handshake exists. */ AMBIGUOUS_HANDSHAKE,
        /** The connection did not make a fresh handshake. */ HANDSHAKE_NOT_FRESH,
        /** The observer could not verify the physical member. */ UNVERIFIED_MEMBER,
        /** Name, chain or trust revision did not meet the approved requirements. */ UNVERIFIED_TRUST,
        /** The served leaf is unknown. */ UNKNOWN_SERVED_LEAF,
        /** The served leaf differs from the approved leaf. */ WRONG_SERVED_LEAF,
        /** Configured and served leaf evidence matches the approved path. */ VERIFIED
    }

    /**
     * The classification of one evaluated path.
     * @param path approved path
     * @param status evidence outcome
     */
    public record Selection(Path path, Status status) {}

    /**
     * The owned verification result in approved path order.
     * @param generation approved generation
     * @param reviewedScopeRevision approved scope revision
     * @param observedScopeRevision observed scope revision
     * @param evaluatedAt exact evaluation time in whole Unix seconds
     * @param complete whether matching evidence covers every approved path
     * @param scopeHolds fleet-wide reasons to withhold completion
     * @param selections outcomes in approved path order
     */
    public record Verification(String generation, String reviewedScopeRevision, String observedScopeRevision,
                               BigInteger evaluatedAt, boolean complete, List<ScopeHold> scopeHolds,
                               List<Selection> selections) {
        /** Takes ownership of immutable copies of the report lists. */
        public Verification {
            scopeHolds = List.copyOf(scopeHolds);
            selections = List.copyOf(selections);
        }
    }

    /**
     * Independent observations about the member and selector for the live socket.
     *
     * @param member confirmed physical member, or empty when unknown
     * @param selectorDigest current selector digest, or empty when unknown
     */
    public record Attribution(Optional<String> member, Optional<String> selectorDigest) {
        /** Requires explicit optionals for attribution that could not be established. */
        public Attribution {
            Objects.requireNonNull(member, "member");
            Objects.requireNonNull(selectorDigest, "selectorDigest");
        }
    }

    /**
     * Returns the rollout trust revision for the approved PEM roots.
     * @param trustRoots approved PEM certificates
     * @return the SHA-256 trust revision
     * @throws IOException if a local trust-root file cannot be read
     */
    public static String servingTrustRevision(CaCertificates trustRoots) throws IOException {
        return TlsServingBridge.trustRevision(trustRoots);
    }

    /**
     * Collects a rollout receipt over one verified connection. The inspector reads independent
     * member and selector evidence while the socket is still open. Bound those reads with the
     * socket's remaining deadline. The socket closes before the method returns or throws.
     *
     * @param <E> the inspector's exception type
     * @param request approved generation and scope
     * @param path reviewed path to exercise
     * @param endpoint enrolled listener as a resolved socket address
     * @param trustRoots the approved PEM certificates
     * @param timeout handshake and inspection deadline
     * @param attribute synchronous inspector providing independent attribution
     * @return the owned receipt for use with {@link #verify(Request, Inventory, List, BigInteger)}
     * @throws IOException if a local trust-root file cannot be read
     * @throws E if the inspector throws
     */
    public static <E extends Throwable> Handshake observeServing(Request request, Path path,
            InetSocketAddress endpoint, CaCertificates trustRoots, Duration timeout,
            TlsHandshake.Inspector<Attribution, E> attribute) throws IOException, E {
        Objects.requireNonNull(attribute, "attribute");
        return decodeHandshake(TlsServingBridge.<E>observe(requestHeader(request), unsigned(request.evidenceNotBefore()),
            unsigned(request.leafExpiresAt()), unsigned(request.maxEvidenceAge()), encodeRequired(request),
            encode(path), endpoint, trustRoots, timeout, connection -> {
                var result = Objects.requireNonNull(attribute.inspect(connection), "attribution");
                return texts(result.member().orElse(null), result.selectorDigest().orElse(null));
            }));
    }

    /**
     * Reconcile reviewed paths with configuration and independent handshake receipts without I/O.
     * A hold is a successful result with {@code complete() == false}.
     * @param request approved issuance and scope
     * @param inventory configuration coverage and observations
     * @param handshakes independent serving observations
     * @param now evaluation time in whole Unix seconds
     * @return owned verification result
     * @throws IllegalArgumentException when a timestamp is outside the unsigned 64-bit range
     * @throws io.github.bitwisecook.bigip.errors.BigipException when the SDK rejects malformed evidence
     */
    public static Verification verify(Request request, Inventory inventory, List<Handshake> handshakes, BigInteger now) {
        var proofs = List.copyOf(handshakes);
        var configured = inventory.selections().stream().map(row -> {
            var leaf = row.leaf().orElse(null);
            return encode(row.path(), row.selectorDigest().orElse(null), serial(leaf), digest(leaf));
        }).toArray(byte[][][]::new);
        var observed = proofs.stream().map(row -> {
            var leaf = row.leaf().orElse(null);
            return encode(row.path(), row.generation(), row.scopeRevision(), row.servingMember().orElse(null),
                serial(leaf), digest(leaf), row.selectorDigest().orElse(null), row.trustRevision().orElse(null),
                row.verifiedName().orElse(null), row.freshHandshake() ? "1" : "0", row.chainVerified() ? "1" : "0");
        }).toArray(byte[][][]::new);
        var configuredTimes = inventory.selections().stream().mapToLong(row -> unsigned(row.observedAt())).toArray();
        var handshakeTimes = proofs.stream().mapToLong(row -> unsigned(row.observedAt())).toArray();
        return decode(Native.verifyTlsRollout(
            requestHeader(request),
            unsigned(request.evidenceNotBefore()), unsigned(request.leafExpiresAt()), unsigned(request.maxEvidenceAge()),
            encodeRequired(request), NativeText.encode(inventory.scopeRevision(), "TLS inventory scope revision"), inventory.complete(),
            configured, configuredTimes, observed, handshakeTimes, unsigned(now)));
    }

    private static byte[][] requestHeader(Request request) {
        return texts(request.generation(), request.scopeRevision(), request.expectedLeaf().serial(),
            request.expectedLeaf().sha256());
    }

    private static byte[][][] encodeRequired(Request request) {
        return request.required().stream().map(row -> encode(row.path(), row.selectorDigest(),
            row.verificationName(), row.trustRevision())).toArray(byte[][][]::new);
    }

    private static Handshake decodeHandshake(Object[] row) {
        var serial = FromNative.text(row[9]);
        var leaf = serial == null ? Optional.<Leaf>empty()
            : Optional.of(new Leaf(serial, FromNative.text(row[10])));
        return new Handshake(FromNative.text(row[5]), FromNative.text(row[6]), decodePath(row),
            Optional.ofNullable(FromNative.text(row[7])),
            new BigInteger(Long.toUnsignedString(FromNative.number(row[8]))), FromNative.number(row[14]) != 0,
            leaf, Optional.ofNullable(FromNative.text(row[11])), FromNative.number(row[15]) != 0,
            Optional.ofNullable(FromNative.text(row[12])), Optional.ofNullable(FromNative.text(row[13])));
    }

    private static String serial(Leaf leaf) {
        return leaf == null ? null : leaf.serial();
    }

    private static String digest(Leaf leaf) {
        return leaf == null ? null : leaf.sha256();
    }

    private static long unsigned(BigInteger seconds) {
        if (seconds.signum() < 0 || seconds.bitLength() > Long.SIZE) {
            throw new IllegalArgumentException("TLS rollout time must fit an unsigned 64-bit integer");
        }
        return seconds.longValue();
    }

    private static byte[][] texts(String... fields) {
        var result = new byte[fields.length][];
        for (int i = 0; i < fields.length; i++) {
            result[i] = fields[i] == null ? null : NativeText.encode(fields[i], "TLS rollout text");
        }
        return result;
    }

    // The JNI rows begin with member, listener, selector kind, selector object and SNI.
    private static byte[][] encode(Path path, String... tail) {
        var kind = switch (path.selector()) {
            case Profile direct -> direct == Profile.SNI ? "sni" : "default";
            case IRule ignored -> "irule";
            case LtmPolicy ignored -> "policy";
        };
        var object = switch (path.selector()) {
            case Profile ignored -> null;
            case IRule rule -> rule.path();
            case LtmPolicy policy -> policy.path();
        };
        var fields = new String[5 + tail.length];
        fields[0] = path.member();
        fields[1] = path.listener();
        fields[2] = kind;
        fields[3] = object;
        fields[4] = path.serverName().orElse(null);
        System.arraycopy(tail, 0, fields, 5, tail.length);
        return texts(fields);
    }

    private static Path decodePath(Object[] row) {
        var selector = switch ((int) FromNative.number(row[2])) {
            case 1 -> Profile.SNI;
            case 2 -> Profile.DEFAULT;
            case 3 -> new IRule(FromNative.text(row[3]));
            case 4 -> new LtmPolicy(FromNative.text(row[3]));
            default -> throw new IllegalStateException("Unknown native TLS selector");
        };
        return new Path(FromNative.text(row[0]), FromNative.text(row[1]), selector,
            Optional.ofNullable(FromNative.text(row[4])));
    }

    private static <T> T code(Object value, T[] values) {
        long index = FromNative.number(value) - 1;
        if (index < 0 || index >= values.length) {
            throw new IllegalStateException("Unknown native TLS rollout code " + value);
        }
        return values[(int) index];
    }

    private static Verification decode(Object[] tree) {
        var holds = new ArrayList<ScopeHold>();
        var reasons = ScopeHold.values();
        for (var item : (Object[]) tree[5]) holds.add(code(item, reasons));

        var selections = new ArrayList<Selection>();
        var statuses = Status.values();
        for (var item : (Object[]) tree[6]) {
            var row = (Object[]) item;
            selections.add(new Selection(decodePath(row), code(row[5], statuses)));
        }
        return new Verification(FromNative.text(tree[0]), FromNative.text(tree[1]), FromNative.text(tree[2]),
            new BigInteger(Long.toUnsignedString(FromNative.number(tree[3]))), FromNative.number(tree[4]) != 0,
            holds, selections);
    }
}
