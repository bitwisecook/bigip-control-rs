// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import io.github.bitwisecook.bigip.adaptor.Providers;
import io.github.bitwisecook.bigip.driver.TcpEvidence;
import io.github.bitwisecook.bigip.driver.TmshDriver;
import io.github.bitwisecook.bigip.errors.DeadlineException;
import io.github.bitwisecook.bigip.errors.IntegrityException;
import io.github.bitwisecook.bigip.errors.InvalidException;
import io.github.bitwisecook.bigip.model.Endpoint;
import io.github.bitwisecook.bigip.secret.SecretValue;
import io.github.bitwisecook.bigip.transport.CaCertificates;
import io.github.bitwisecook.bigip.transport.Connection;
import io.github.bitwisecook.bigip.transport.TlsHandshake;
import io.github.bitwisecook.bigip.transport.TlsHandshake.Sni;
import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.net.InetAddress;
import java.net.InetSocketAddress;
import java.nio.charset.StandardCharsets;
import java.nio.file.Path;
import java.time.Duration;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Optional;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicBoolean;

public final class TlsInspectionTest {
    private static void invalid(Runnable work) {
        try {
            work.run();
            throw new AssertionError("Expected an invalid inspection operation");
        } catch (InvalidException expected) {
            // Expected.
        }
    }

    private static Endpoint tupleAddress(InetSocketAddress address) {
        return Endpoint.parse(address.getAddress().getHostAddress() + "%0:" + address.getPort());
    }

    public static void main(String[] args) throws Exception {
        assert System.getenv("PATH").isEmpty();
        var endpoint = new InetSocketAddress(InetAddress.getByAddress(new byte[] {127, 0, 0, 1}),
                                             Integer.parseInt(args[0].split(":")[1]));
        var roots = CaCertificates.ofPem(args[1]);
        var trustFile = CaCertificates.ofFile(Path.of(args[4]));
        var wrongRoots = CaCertificates.ofPem(args[2]);
        var driver = new TmshDriver(Connection.shellOverRest(Connection.https(args[3], "reader", trustFile)));
        var providers = Providers.journal(Path.of("/dev/null/unused-read-journal"))
                                 .credentials((authority, account) -> Optional.of(SecretValue.of("fixture")));
        var identity = new TcpEvidence.Identity("baseMac:02:00:00:00:00:01", "21.1.0.4", "0.0.3");
        var timeout = Duration.ofSeconds(4);
        var retired = new ArrayList<TlsHandshake.Connection>();
        var main = Thread.currentThread();
        var inspected = TlsHandshake.inspect(endpoint, "localhost", Sni.NAMED, roots, timeout, socket -> {
            assert Thread.currentThread() == main && socket.peer().equals(endpoint);
            assert socket.local().getPort() != 0 && socket.observation().leafDer().length > 0;
            retired.add(socket);
            var rejected = new AtomicBoolean();
            var other = Thread.ofPlatform().start(() -> {
                invalid(socket::remaining);
                rejected.set(true);
            });
            other.join();
            assert rejected.get();

            var nested = TlsHandshake.inspect(endpoint, "localhost", Sni.OMIT, trustFile, timeout, child -> {
                retired.add(child);
                invalid(socket::remaining);
                assert child.local().getPort() != socket.local().getPort();
                assert Arrays.equals(child.observation().leafDer(), socket.observation().leafDer());
                return child.local();
            });
            assert nested.value().equals(retired.getLast().local());
            invalid(retired.getLast()::remaining);
            invalid(() -> socket.read(0));
            invalid(() -> socket.read(-1));
            invalid(() -> socket.read(65537));
            invalid(() -> socket.write(new byte[0]));
            invalid(() -> socket.write(new byte[65537]));

            byte[] request = "HEAD /inspect HTTP/1.1\r\nHost: localhost\r\n\r\n".getBytes(StandardCharsets.US_ASCII);
            for (int sent = 0; sent < request.length;) {
                int count = socket.write(Arrays.copyOfRange(request, sent, request.length));
                assert count > 0;
                sent += count;
            }
            socket.flush();
            var reply = new ByteArrayOutputStream();
            while (!reply.toString(StandardCharsets.US_ASCII).contains("\r\n\r\n")) {
                var chunk = socket.read(4096 - reply.size());
                assert chunk.length > 0;
                reply.writeBytes(chunk);
            }
            assert reply.toString(StandardCharsets.US_ASCII).startsWith("HTTP/1.1 204 ");

            var query = new TcpEvidence.Tuple(tupleAddress(socket.local()), tupleAddress(socket.peer()));
            var budget = socket.remaining();
            var proof = driver.tcpConnection(query, identity, new TcpEvidence.Exact(), providers, budget)
                              .get(budget.toNanos(), TimeUnit.NANOSECONDS);
            assert proof.query().equals(query) && proof.device().equals(identity);
            assert ((TcpEvidence.Unique) proof.match()).origin().orElseThrow().equals(Endpoint.parse("198.51.100.20:8443"));
            return proof;
        });
        assert inspected.observation() == retired.getFirst().observation();
        assert inspected.value().match() instanceof TcpEvidence.Unique;
        retired.forEach(socket -> invalid(socket::remaining));

        for (boolean badName : new boolean[] {true, false}) {
            try {
                TlsHandshake.inspect(endpoint, badName ? "wrong.example" : "localhost",
                    badName ? Sni.NAMED : Sni.OMIT, badName ? roots : wrongRoots, timeout,
                    socket -> { throw new AssertionError("Trust failure must skip inspection"); });
                throw new AssertionError("Expected a trust failure");
            } catch (IntegrityException expected) {
                assert expected.code().equals("bigip.transport.certificate");
            }
        }

        var refusal = new IOException("Application refused the connection");
        try {
            TlsHandshake.inspect(endpoint, "localhost", Sni.OMIT, roots, timeout, socket -> {
                retired.add(socket);
                throw refusal;
            });
            throw new AssertionError("Expected application failure");
        } catch (IOException expected) {
            assert expected == refusal;
        }
        invalid(retired.getLast()::remaining);
        try {
            TlsHandshake.inspect(endpoint, "localhost", Sni.NAMED, roots, Duration.ofMillis(500), socket -> {
                retired.add(socket);
                Thread.sleep(650);
                return true;
            });
            throw new AssertionError("A late result must be withheld");
        } catch (DeadlineException expected) {
            assert expected.code().equals("bigip.tls.inspection-deadline");
        }
        invalid(retired.getLast()::remaining);
        System.out.println("TLS inspection verified");
    }
}
