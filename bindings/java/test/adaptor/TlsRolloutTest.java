// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import io.github.bitwisecook.bigip.Json;
import io.github.bitwisecook.bigip.adaptor.TlsRollout;
import io.github.bitwisecook.bigip.errors.BigipException;
import java.math.BigInteger;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.security.MessageDigest;
import java.security.NoSuchAlgorithmException;
import java.util.ArrayList;
import java.util.HexFormat;
import java.util.List;
import java.util.Map;
import java.util.Optional;

public class TlsRolloutTest {
    private static final String NAME = "checkout.fixture.example";
    private static final BigInteger HIGH = BigInteger.ONE.shiftLeft(63);

    private record Stage(String revision, List<Map<?, ?>> proofs) {}
    private record Input(TlsRollout.Request request, TlsRollout.Inventory inventory,
                         List<TlsRollout.Handshake> proofs, BigInteger now) {}

    private static Map<?, ?> object(Object value) {
        return (Map<?, ?>) value;
    }

    private static List<Map<?, ?>> rows(Object value) {
        var result = new ArrayList<Map<?, ?>>();
        for (var item : (List<?>) value) result.add(object(item));
        return result;
    }

    private static String text(Map<?, ?> row, String name) {
        return (String) row.get(name);
    }

    private static String digest(String value) {
        try {
            return HexFormat.of().formatHex(MessageDigest.getInstance("SHA-256").digest(value.getBytes(StandardCharsets.UTF_8)));
        } catch (NoSuchAlgorithmException error) {
            throw new AssertionError(error);
        }
    }

    private static TlsRollout.Path path(Map<?, ?> target) {
        var kind = switch (text(target, "selector")) {
            case "sni" -> TlsRollout.Profile.SNI;
            case "no-sni" -> TlsRollout.Profile.DEFAULT;
            case "irule" -> new TlsRollout.IRule("/Common/fixture");
            default -> throw new AssertionError("Unexpected recorded selector: " + target);
        };
        return new TlsRollout.Path(text(target, "device_id"), text(target, "virtual_server"), kind,
            kind == TlsRollout.Profile.DEFAULT ? Optional.empty() : Optional.of(NAME));
    }

    // The handoff records publish serials and observation times. Other proof metadata is synthetic.
    private static TlsRollout.Leaf leaf(String serial) {
        return new TlsRollout.Leaf(serial, digest(serial));
    }

    private static Stage stage(Map<?, ?> record, String name) {
        var stage = object(record.get(name));
        var revision = text(object(stage.get("coverage")), "inventory_revision");
        assert revision.startsWith("scope-v1:");
        return new Stage(revision.substring("scope-v1:".length()), rows(stage.get("proofs")));
    }

    private static BigInteger time(Map<?, ?> row, BigInteger epoch) {
        return epoch.add(BigInteger.valueOf((Long) row.get("observed_at")));
    }

    private static Input input(Map<?, ?> record, Stage observed, BigInteger epoch) {
        var generation = text(record, "replacement_serial");
        var trust = digest("fixture trust policy");
        var held = stage(record, "held");
        var verified = stage(record, "verified");
        var start = held.proofs().stream().map(row -> time(row, epoch)).min(BigInteger::compareTo).orElseThrow();
        var end = verified.proofs().stream().map(row -> time(row, epoch)).max(BigInteger::compareTo).orElseThrow();
        var required = rows(record.get("initial_selectors")).stream()
            .map(target -> new TlsRollout.Required(path(target), digest(text(target, "selector")), NAME, trust)).toList();
        var request = new TlsRollout.Request(generation, held.revision(), leaf(generation), start,
            end.add(BigInteger.ONE), BigInteger.valueOf(120), required);
        var selections = new ArrayList<TlsRollout.Configured>();
        var proofs = new ArrayList<TlsRollout.Handshake>();
        for (var proof : observed.proofs()) {
            var target = object(proof.get("selector"));
            var path = path(target);
            var timestamp = time(proof, epoch);
            var selector = Optional.of(digest(text(target, "selector")));
            selections.add(new TlsRollout.Configured(path, timestamp, selector, Optional.of(leaf(text(proof, "configured_serial")))));
            proofs.add(new TlsRollout.Handshake(generation, observed.revision(), path, Optional.of(path.member()),
                timestamp, true, Optional.of(leaf(text(proof, "served_serial"))), selector, true,
                Optional.of(trust), Optional.of(NAME)));
        }
        var now = observed.proofs().stream().map(row -> time(row, epoch)).max(BigInteger::compareTo).orElseThrow();
        return new Input(request, new TlsRollout.Inventory(observed.revision(), true, selections), proofs, now);
    }

    private static void replay(Map<?, ?> record, int count) {
        assert Boolean.TRUE.equals(record.get("one_recovered_order"));
        var held = input(record, stage(record, "held"), BigInteger.ZERO);
        var report = TlsRollout.verify(held.request(), held.inventory(), held.proofs(), held.now());
        assert !report.complete();
        assert report.scopeHolds().isEmpty();
        assert report.selections().size() == count;
        var mismatch = report.selections().stream().filter(row -> row.status() != TlsRollout.Status.VERIFIED).toList();
        assert mismatch.size() == 1;
        assert mismatch.getFirst().path().member().equals("lab2");
        assert mismatch.getFirst().path().selector().equals(new TlsRollout.IRule("/Common/fixture"));
        assert mismatch.getFirst().status() == TlsRollout.Status.WRONG_SERVED_LEAF;

        var verified = input(record, stage(record, "verified"), HIGH);
        var result = TlsRollout.verify(verified.request(), verified.inventory(), verified.proofs(), verified.now());
        assert result.complete();
        assert result.evaluatedAt().equals(verified.now());
        assert result.observedScopeRevision().equals(verified.inventory().scopeRevision());
        assert result.reviewedScopeRevision().equals(verified.request().scopeRevision());
        assert result.selections().stream().map(TlsRollout.Selection::path).toList()
            .equals(verified.request().required().stream().map(TlsRollout.Required::path).toList());
        assert result.selections().stream().allMatch(row -> row.status() == TlsRollout.Status.VERIFIED);
        var defaults = result.selections().stream().filter(row -> row.path().selector() == TlsRollout.Profile.DEFAULT).toList();
        assert defaults.size() == count - 4;
        assert defaults.stream().allMatch(row -> row.path().serverName().isEmpty());
        try {
            result.selections().clear();
            throw new AssertionError("Mutable verification selections");
        } catch (UnsupportedOperationException expected) {
            assert result.selections().size() == count;
        }
    }

    private static void invalid(Map<?, ?> record) {
        var input = input(record, stage(record, "verified"), BigInteger.ZERO);
        var partial = new TlsRollout.Inventory(input.inventory().scopeRevision(), false, input.inventory().selections());
        var proofs = input.proofs().stream().filter(p -> p.path().selector() != TlsRollout.Profile.DEFAULT).toList();
        var report = TlsRollout.verify(input.request(), partial, proofs, input.now());
        assert report.scopeHolds().equals(List.of(TlsRollout.ScopeHold.INCOMPLETE_INVENTORY));
        assert report.selections().stream().filter(row -> row.status() == TlsRollout.Status.MISSING_HANDSHAKE).count() == 2;

        for (var time : List.of(BigInteger.ONE.negate(), BigInteger.ONE.shiftLeft(64))) {
            try {
                TlsRollout.verify(input.request(), input.inventory(), proofs, time);
                throw new AssertionError("Out-of-range timestamp accepted");
            } catch (IllegalArgumentException expected) {
                assert expected.getMessage().contains("unsigned 64-bit");
            }
        }
        var request = input.request();
        var badLeaf = new TlsRollout.Leaf(request.expectedLeaf().serial(), "wrong");
        var malformed = new TlsRollout.Request(request.generation(), request.scopeRevision(), badLeaf,
            request.evidenceNotBefore(), request.leafExpiresAt(), request.maxEvidenceAge(), request.required());
        try {
            TlsRollout.verify(malformed, input.inventory(), proofs, input.now());
            throw new AssertionError("Malformed digest accepted");
        } catch (BigipException expected) {
            assert expected.errorClass().equals("invalid");
        }
        var wrongText = new TlsRollout.Request("order\0other", request.scopeRevision(), request.expectedLeaf(),
            request.evidenceNotBefore(), request.leafExpiresAt(), request.maxEvidenceAge(), request.required());
        try {
            TlsRollout.verify(wrongText, input.inventory(), proofs, input.now());
            throw new AssertionError("Embedded NUL accepted");
        } catch (IllegalArgumentException expected) {
            assert expected.getMessage().contains("Invalid UTF-8");
        }
    }

    private static void largeReport() {
        var hash = digest("fixture");
        var paths = new ArrayList<TlsRollout.Required>();
        for (int i = 0; i < 1024; i++) {
            var path = new TlsRollout.Path("lab1", "/Common/item" + i,
                new TlsRollout.LtmPolicy("/Common/policy"), Optional.of(NAME));
            paths.add(new TlsRollout.Required(path, hash, NAME, hash));
        }
        var request = new TlsRollout.Request("order", hash, leaf("8101"), BigInteger.ZERO,
            BigInteger.TEN, BigInteger.TEN, paths);
        paths.clear();
        var report = TlsRollout.verify(request, new TlsRollout.Inventory(hash, true, List.of()), List.of(), BigInteger.ONE);
        assert !report.complete();
        assert report.selections().size() == 1024;
        assert report.selections().stream().allMatch(row -> row.path().selector().equals(new TlsRollout.LtmPolicy("/Common/policy"))
            && row.status() == TlsRollout.Status.ABSENT_CONFIGURATION);
    }

    public static void main(String[] args) throws Exception {
        var fixtures = Path.of(args[0], "tls");
        replay(object(Json.read(Files.readString(fixtures.resolve("fleet-renewal-evidence.json")))), 4);
        var defaults = object(Json.read(Files.readString(fixtures.resolve("fleet-default-sni-evidence.json"))));
        replay(defaults, 6);
        invalid(defaults);
        largeReport();
        System.out.println("Java fleet TLS: both Offsite replays, unsigned time, typed errors and large reports passed");
    }
}
