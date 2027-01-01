// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import io.github.bitwisecook.bigip.adaptor.TlsRollout;
import io.github.bitwisecook.bigip.adaptor.TlsRollout.*;
import io.github.bitwisecook.bigip.errors.BigipException;
import io.github.bitwisecook.bigip.transport.CaCertificates;
import io.github.bitwisecook.bigip.transport.TlsHandshake;
import java.math.BigInteger;
import java.net.InetSocketAddress;
import java.net.URI;
import java.time.Duration;
import java.time.Instant;
import java.util.List;
import java.util.Optional;
import java.util.concurrent.atomic.AtomicReference;

public class TlsServingTest {
    private static final Duration TIMEOUT = Duration.ofSeconds(3);
    private static final String SCOPE = "1".repeat(64);
    private static final String SELECTOR = "2".repeat(64);

    private static Verification verify(Request request, List<Handshake> proofs) {
        var now = BigInteger.valueOf(Instant.now().getEpochSecond());
        var inventory = new Inventory(SCOPE, true, request.required().stream()
            .map(row -> new Configured(row.path(), now, Optional.of(SELECTOR), Optional.of(request.expectedLeaf())))
            .toList());
        return TlsRollout.verify(request, inventory, proofs, now);
    }

    public static void main(String[] args) throws Exception {
        assert args.length == 3 && "".equals(System.getenv("PATH"));
        var uri = URI.create("https://" + args[0]);
        var endpoint = new InetSocketAddress(uri.getHost(), uri.getPort());
        var roots = CaCertificates.ofPem(args[1]);
        var unrelated = CaCertificates.ofPem(args[2]);
        var trust = TlsRollout.servingTrustRevision(roots);
        var named = new Path("lab2", "/Common/shop", new IRule("/Common/choose"), Optional.of("localhost"));
        var fallback = new Path("lab2", "/Common/shop", Profile.DEFAULT, Optional.empty());
        var required = List.of(new Required(named, SELECTOR, "localhost", trust),
                               new Required(fallback, SELECTOR, "localhost", trust));
        var now = BigInteger.valueOf(Instant.now().getEpochSecond());
        var request = new Request("order-1", SCOPE, new Leaf("2", "0".repeat(64)),
                                  now, now.add(BigInteger.valueOf(60)), BigInteger.valueOf(60), required);
        var retained = new AtomicReference<TlsHandshake.Connection>();
        TlsHandshake.Inspector<Attribution, RuntimeException> attribute = live -> {
            assert live.peer().equals(endpoint);
            assert live.local().getPort() != live.peer().getPort();
            assert live.remaining().isPositive();
            retained.set(live);
            return new Attribution(Optional.of(named.member()), Optional.of(SELECTOR));
        };
        var first = TlsRollout.observeServing(request, named, endpoint, roots, TIMEOUT, attribute);
        assert retained.get().observation().sni() == TlsHandshake.Sni.NAMED;
        var second = TlsRollout.observeServing(request, fallback, endpoint, roots, TIMEOUT, attribute);
        assert retained.get().observation().sni() == TlsHandshake.Sni.OMIT;
        assert first.path().equals(named) && second.path().equals(fallback);
        var leaf = first.leaf().orElseThrow();
        assert leaf.serial().equals("2") && first.trustRevision().orElseThrow().equals(trust) && first.chainVerified();
        assert first.verifiedName().orElseThrow().equals("localhost") && first.freshHandshake();
        assert verify(request, List.of(first, second)).selections().stream()
            .allMatch(selection -> selection.status() == Status.WRONG_SERVED_LEAF);
        var approved = new Request(request.generation(), SCOPE, leaf, request.evidenceNotBefore(),
                                   request.leafExpiresAt(), request.maxEvidenceAge(), required);
        assert verify(approved, List.of(first, second)).complete();
        try {
            retained.get().remaining();
            throw new AssertionError("retained socket stayed active");
        } catch (BigipException e) {
            assert e.code().equals("bigip.c.argument");
        }
        var unknown = TlsRollout.observeServing(request, named, endpoint, roots, TIMEOUT,
            live -> new Attribution(Optional.empty(), Optional.empty()));
        assert unknown.servingMember().isEmpty() && unknown.selectorDigest().isEmpty();
        assert verify(approved, List.of(unknown, second)).selections().getFirst().status() == Status.UNVERIFIED_MEMBER;
        var refused = new Exception("attribution refused");
        try {
            TlsRollout.observeServing(request, fallback, endpoint, roots, TIMEOUT, live -> { throw refused; });
            throw new AssertionError("callback refusal was accepted");
        } catch (Exception e) {
            assert e == refused : e;
        }
        try {
            TlsRollout.observeServing(request, fallback, endpoint, unrelated, TIMEOUT,
                live -> { throw new AssertionError("untrusted connection admitted callback"); });
            throw new AssertionError("untrusted connection was accepted");
        } catch (BigipException e) {
            assert e.code().equals("bigip.transport.certificate");
        }
        try {
            var outside = new Path("lab3", named.listener(), named.selector(), named.serverName());
            TlsRollout.observeServing(request, outside, endpoint, roots, TIMEOUT,
                live -> { throw new AssertionError("unscoped connection admitted callback"); });
            throw new AssertionError("unscoped connection was accepted");
        } catch (BigipException e) {
            assert e.code().equals("bigip.c.argument");
        }
        System.out.println(trust);
        System.out.println(leaf.sha256());
    }
}
