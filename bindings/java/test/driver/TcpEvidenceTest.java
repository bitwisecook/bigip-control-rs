// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import java.nio.file.Path;
import java.time.Duration;
import java.util.List;
import java.util.Optional;
import java.util.concurrent.CompletionException;
import io.github.bitwisecook.bigip.adaptor.Providers;
import io.github.bitwisecook.bigip.driver.TcpEvidence;
import io.github.bitwisecook.bigip.driver.TmshDriver;
import io.github.bitwisecook.bigip.errors.InvalidException;
import io.github.bitwisecook.bigip.errors.StaleException;
import io.github.bitwisecook.bigip.model.Endpoint;
import io.github.bitwisecook.bigip.secret.SecretValue;
import io.github.bitwisecook.bigip.transport.CaCertificates;
import io.github.bitwisecook.bigip.transport.Connection;

public final class TcpEvidenceTest {
    public static void main(String[] args) {
        assert System.getenv("PATH").isEmpty();
        var https = Connection.https(args[0], "reader", CaCertificates.ofFile(Path.of(args[1])));
        var driver = new TmshDriver(Connection.shellOverRest(https));
        var providers = Providers.journal(Path.of("/dev/null/unused-read-journal")).credentials((authority, account) -> {
            assert account.equals("reader");
            return Optional.of(SecretValue.of("fixture"));
        });
        var identity = new TcpEvidence.Identity("baseMac:02:00:00:00:00:01", "21.1.0.4", "0.0.3");
        var query = new TcpEvidence.Tuple(Endpoint.parse("192.0.2.1%0:51000"), Endpoint.parse("192.0.2.2%0:443"));
        var owner = new TcpEvidence.Owner("/Common/floating", "/Common/local", List.of("/Common/local", "/Common/peer"));
        var local = new TcpEvidence.LocalListener("/Common/listener", "/Common/192.0.2.2");
        var floating = new TcpEvidence.FloatingListener(local.virtualServer(), local.virtualAddress(), owner);
        var timeout = Duration.ofSeconds(5);
        var exact = driver.tcpConnection(query, identity, new TcpEvidence.Exact(), providers, timeout).join();
        assert exact.match() instanceof TcpEvidence.Absent : exact;
        var scoped = driver.tcpConnection(query, identity, new TcpEvidence.Owned(owner), providers, timeout).join();
        assert scoped.match().equals(new TcpEvidence.Ambiguous(2)) : scoped;
        var sample = driver.tcpConnection(query, identity, local, providers, timeout).join();
        var selected = driver.tcpConnection(query, identity, floating, providers, timeout).join();
        var translated = (TcpEvidence.Unique) selected.match();
        assert translated.translatedSource().orElseThrow().equals(Endpoint.parse("198.51.100.10%0:62000"));

        try {
            driver.tcpConnection(query, identity, local, providers, timeout).join();
            throw new AssertionError("The changed binding must withhold the sample");
        } catch (CompletionException error) {
            assert error.getCause() instanceof StaleException stale
                && stale.code().equals("bigip.preview.incomplete-baseline") : error;
        }
        var duplicates = new TcpEvidence.Owner(owner.group(), owner.local(), List.of(owner.local(), owner.local()));
        try {
            driver.tcpConnection(query, identity, new TcpEvidence.Owned(duplicates), providers, timeout).join();
            throw new AssertionError("Duplicate members must be refused");
        } catch (CompletionException error) {
            assert error.getCause() instanceof InvalidException : error;
        }
        var implicit = new TcpEvidence.Tuple(query.client(), Endpoint.parse("192.0.2.2:443"));
        refuses(() -> driver.tcpConnection(implicit, identity, new TcpEvidence.Exact(), providers, timeout));
        refuses(() -> driver.tcpConnection(query, identity, new TcpEvidence.Exact(), providers, Duration.ofNanos(1)));
        assert sample.device().equals(identity) && sample.query().equals(query) && sample.observedAt().getEpochSecond() > 0;
        var row = (TcpEvidence.Unique) sample.match();
        assert row.clientSide().client().equals(Endpoint.parse("192.0.2.1:51000"));
        assert row.translatedSource().isEmpty();
        assert row.origin().orElseThrow().equals(Endpoint.parse("198.51.100.20:8443"));
        System.out.println("TCP evidence verified");
    }

    private static void refuses(Runnable work) {
        try {
            work.run();
            throw new AssertionError("Invalid input must be refused before dispatch");
        } catch (IllegalArgumentException expected) {
            // Expected.
        }
    }
}
