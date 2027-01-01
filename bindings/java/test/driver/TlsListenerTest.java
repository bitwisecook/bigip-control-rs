// SPDX-License-Identifier: MIT

import io.github.bitwisecook.bigip.adaptor.Providers;
import io.github.bitwisecook.bigip.driver.TcpEvidence;
import io.github.bitwisecook.bigip.driver.TmshDriver;
import io.github.bitwisecook.bigip.errors.IntegrityException;
import io.github.bitwisecook.bigip.model.Endpoint;
import io.github.bitwisecook.bigip.secret.SecretValue;
import io.github.bitwisecook.bigip.transport.CaCertificates;
import io.github.bitwisecook.bigip.transport.Connection;
import io.github.bitwisecook.bigip.transport.TlsHandshake.Sni;
import java.net.InetAddress;
import java.net.InetSocketAddress;
import java.nio.charset.StandardCharsets;
import java.nio.file.Path;
import java.security.MessageDigest;
import java.time.Duration;
import java.util.Arrays;
import java.util.HexFormat;
import java.util.List;
import java.util.Optional;
import java.util.concurrent.CompletionException;
import java.util.function.BiFunction;

public final class TlsListenerTest {
    public static void main(String[] args) throws Exception {
        assert args.length == 6 && System.getenv("PATH").isEmpty();
        var hostPort = args[0].split(":");
        var endpoint = new InetSocketAddress(InetAddress.getByName(hostPort[0]), Integer.parseInt(hostPort[1]));
        var roots = HexFormat.of().parseHex(args[2]);
        var leaf = HexFormat.of().parseHex(args[3]);
        var ca = args[1].getBytes(StandardCharsets.UTF_8);
        var https = Connection.https(args[4], "reader", CaCertificates.ofFile(Path.of(args[5])));
        var driver = new TmshDriver(Connection.shellOverRest(https));
        var insecure = new TmshDriver(Connection.shellOverRest(Connection.https(args[4], "reader", false)));
        var providers = Providers.journal(Path.of("/dev/null/unused-read-journal")).credentials((authority, account) -> {
            assert account.equals("reader");
            return Optional.of(SecretValue.of("fixture"));
        });
        var identity = new TcpEvidence.Identity("baseMac:02:00:00:00:00:01", "21.1.0.4", "0.0.3");
        var local = new TcpEvidence.LocalListener("/Common/listener", "/Common/addr");
        var owner = new TcpEvidence.Owner("/Common/floating", "/Common/local", List.of("/Common/local", "/Common/peer"));
        var floating = new TcpEvidence.FloatingListener(local.virtualServer(), local.virtualAddress(), owner);
        BiFunction<Sni, byte[], TcpEvidence.TlsProbe> probe = (sni, pin) ->
            new TcpEvidence.TlsProbe(endpoint, "localhost", sni, ca, Duration.ofSeconds(3), 7, pin);

        var named = driver.observeTlsListener(probe.apply(Sni.NAMED, leaf), identity, local, providers).join();
        var fallback = driver.observeTlsListener(probe.apply(Sni.OMIT, leaf), identity, floating, providers).join();
        refuses("bigip.connection.evidence",
            () -> driver.observeTlsListener(probe.apply(Sni.NAMED, leaf), identity, local, providers).join());
        refuses("bigip.tls.probe-evidence",
            () -> driver.observeTlsListener(probe.apply(Sni.NAMED, new byte[32]), identity, local, providers).join());
        refuses("bigip.connection.carrier",
            () -> insecure.observeTlsListener(probe.apply(Sni.NAMED, leaf), identity, local, providers).join());
        try {
            driver.observeTlsListener(probe.apply(Sni.NAMED, leaf), identity, new TcpEvidence.Exact(), providers);
            throw new AssertionError("A named listener must be supplied");
        } catch (IllegalArgumentException expected) {
            // Expected before a connection is opened.
        }

        assert named.handshake().sni() == Sni.NAMED && fallback.handshake().sni() == Sni.OMIT;
        for (var observation : List.of(named, fallback)) {
            var handshake = observation.handshake();
            assert observation.peer().equals(endpoint) && handshake.endpoint().equals(endpoint);
            assert handshake.verificationName().equals("localhost");
            assert Arrays.equals(handshake.trustRootsSha256(), roots);
            assert Arrays.equals(MessageDigest.getInstance("SHA-256").digest(handshake.leafDer()), leaf);
            var sample = observation.sample();
            assert sample.device().equals(identity) && !sample.observedAt().isBefore(handshake.startedAt());
            assert sample.query().client().equals(Endpoint.parse(
                observation.local().getAddress().getHostAddress() + "%7:" + observation.local().getPort()));
            assert sample.query().listener().equals(Endpoint.parse(
                observation.peer().getAddress().getHostAddress() + "%7:" + observation.peer().getPort()));
            var row = (TcpEvidence.Unique) sample.match();
            assert row.translatedSource().isEmpty();
            assert row.origin().orElseThrow().equals(Endpoint.parse("198.51.100.20:8443"));
        }
        System.out.println("TLS listener attribution verified");
    }

    private static void refuses(String code, Runnable work) {
        try {
            work.run();
            throw new AssertionError("Expected " + code);
        } catch (CompletionException failure) {
            assert failure.getCause() instanceof IntegrityException integrity && integrity.code().equals(code) : failure;
        }
    }
}
