// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import io.github.bitwisecook.bigip.errors.BigipException;
import io.github.bitwisecook.bigip.errors.DeadlineException;
import io.github.bitwisecook.bigip.errors.IntegrityException;
import io.github.bitwisecook.bigip.transport.CaCertificates;
import io.github.bitwisecook.bigip.transport.TlsHandshake;
import io.github.bitwisecook.bigip.transport.TlsHandshake.Sni;
import java.net.InetAddress;
import java.net.InetSocketAddress;
import java.net.ServerSocket;
import java.nio.file.Files;
import java.time.Duration;
import java.time.Instant;
import java.util.Arrays;

public final class TlsHandshakeTest {
    private static final Duration TIMEOUT = Duration.ofSeconds(3);

    @FunctionalInterface
    private interface Probe {
        TlsHandshake.Observation run() throws Exception;
    }

    private static void expect(Class<? extends Exception> type, String code, Probe probe) throws Exception {
        try {
            probe.run();
            throw new AssertionError("Expected " + type.getSimpleName());
        } catch (Exception failure) {
            if (!type.isInstance(failure)) throw failure;
            if (code != null && !((BigipException) failure).code().equals(code)) throw failure;
        }
    }

    public static void main(String[] args) throws Exception {
        assert args.length == 3 && "".equals(System.getenv("PATH"));
        var loopback = InetAddress.getByAddress(new byte[] {127, 0, 0, 1});
        var endpoint = new InetSocketAddress(loopback, Integer.parseInt(args[0].split(":")[1]));
        var roots = CaCertificates.ofPem(args[1]);
        var unrelated = CaCertificates.ofPem(args[2]);
        var before = Instant.now();
        var named = TlsHandshake.probe(endpoint, "localhost", Sni.NAMED, roots, TIMEOUT);

        var rootFile = Files.createTempFile("bigip-probe-ca-", ".pem");
        TlsHandshake.Observation fallback;
        try {
            Files.writeString(rootFile, args[1]);
            fallback = TlsHandshake.probe(endpoint, "localhost", Sni.OMIT, CaCertificates.ofFile(rootFile), TIMEOUT);
        } finally {
            Files.delete(rootFile);
        }
        assert named.sni() == Sni.NAMED && fallback.sni() == Sni.OMIT;
        for (var observation : new TlsHandshake.Observation[] {named, fallback}) {
            assert observation.endpoint().equals(endpoint);
            assert observation.verificationName().equals("localhost");
            assert !observation.startedAt().isBefore(before) && !observation.startedAt().isAfter(Instant.now());
        }
        assert named.trustRootsSha256().length == 32;
        assert Arrays.equals(named.trustRootsSha256(), fallback.trustRootsSha256());
        assert named.leafDer().length > 0 && Arrays.equals(named.leafDer(), fallback.leafDer());
        named.leafDer()[0] ^= 1;
        named.trustRootsSha256()[0] ^= 1;
        assert Arrays.equals(named.leafDer(), fallback.leafDer());
        assert Arrays.equals(named.trustRootsSha256(), fallback.trustRootsSha256());

        expect(IntegrityException.class, "bigip.transport.certificate",
               () -> TlsHandshake.probe(endpoint, "wrong.example", Sni.OMIT, roots, TIMEOUT));
        expect(IntegrityException.class, "bigip.transport.certificate",
               () -> TlsHandshake.probe(endpoint, "localhost", Sni.OMIT, unrelated, TIMEOUT));
        expect(IllegalArgumentException.class, null,
               () -> TlsHandshake.probe(InetSocketAddress.createUnresolved("localhost", endpoint.getPort()),
                                        "localhost", Sni.NAMED, roots, TIMEOUT));
        expect(IllegalArgumentException.class, null,
               () -> TlsHandshake.probe(endpoint, "localhost", Sni.NAMED, roots, Duration.ZERO));
        expect(IllegalArgumentException.class, null,
               () -> TlsHandshake.probe(endpoint, "localhost", Sni.NAMED, roots, Duration.ofSeconds(Long.MAX_VALUE)));
        expect(IllegalArgumentException.class, null,
               () -> TlsHandshake.probe(endpoint, "localhost\0other", Sni.NAMED, roots, TIMEOUT));
        try (var stalled = new ServerSocket(0, 1, loopback)) {
            var stalledEndpoint = (InetSocketAddress) stalled.getLocalSocketAddress();
            expect(DeadlineException.class, "bigip.tls.probe-timeout",
                   () -> TlsHandshake.probe(stalledEndpoint, "localhost", Sni.NAMED, roots, Duration.ofMillis(100)));
        }

        System.out.write(named.trustRootsSha256());
        System.out.write(named.leafDer());
    }
}
