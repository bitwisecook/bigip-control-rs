// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import io.github.bitwisecook.bigip.errors.BigipException;
import io.github.bitwisecook.bigip.transport.CaCertificates;
import io.github.bitwisecook.bigip.transport.HttpProbe;
import java.net.InetAddress;
import java.net.InetSocketAddress;
import java.time.Duration;
import java.time.Instant;

public final class HttpProbeTest {
    private static HttpProbe.Request request(InetSocketAddress endpoint, String authority,
                                             String path, HttpProbe.Trust trust) {
        return new HttpProbe.Request(endpoint, "fixture", "scope-v1", authority, path,
            "service.test", HttpProbe.Protocol.HTTP_1_1, HttpProbe.Method.HEAD, trust, Duration.ofSeconds(3));
    }

    private static void refuses(HttpProbe.Request request, String code) throws Exception {
        try {
            HttpProbe.observe(request);
            throw new AssertionError("Invalid probe returned evidence");
        } catch (BigipException error) {
            assert error.code().equals(code) : error.code();
        }
    }

    public static void main(String[] args) throws Exception {
        assert "".equals(System.getenv("PATH"));
        var endpoint = new InetSocketAddress(InetAddress.getByAddress(new byte[]{127, 0, 0, 1}),
            Integer.parseInt(args[0].substring(args[0].lastIndexOf(':') + 1)));
        var roots = CaCertificates.ofPem(args[1]);
        var trust = new HttpProbe.Tls(roots, null);
        var before = Instant.now();
        var evidence = HttpProbe.observe(request(endpoint, "localhost", "/health?view=short", trust));
        assert evidence.endpoint().equals(endpoint) && evidence.peer().equals(endpoint);
        assert evidence.vantage().equals("fixture") && evidence.scopeRevision().equals("scope-v1");
        assert evidence.authority().equals("localhost") && evidence.httpHost().equals("service.test");
        assert evidence.resource().equals("/health?view=short") && evidence.local() != null;
        assert evidence.method() == HttpProbe.Method.HEAD && evidence.status() == 302;
        assert evidence.requestedProtocol() == HttpProbe.Protocol.HTTP_1_1;
        assert evidence.observedProtocol() == HttpProbe.Protocol.HTTP_1_1;
        assert !evidence.startedAt().isBefore(before) && evidence.headersElapsed().isPositive();
        assert evidence.headers().contains(new HttpProbe.Header("server-timing", "backend;dur=2"));
        assert evidence.headers().stream().noneMatch(h -> h.name().equals("location") || h.name().equals("set-cookie"));
        try {
            evidence.headers().clear();
            throw new AssertionError("Mutable headers");
        } catch (UnsupportedOperationException expected) {
            // The result owns immutable headers.
        }
        var verified = evidence.verified();
        assert verified.name().equals("localhost");
        assert verified.leafSha256().length == 32 && verified.rootsSha256().length == 32;
        var wrong = verified.leafSha256();
        wrong[0] ^= 1;
        var wrongTrust = new HttpProbe.Tls(roots, wrong);
        wrong[0] ^= 1;
        refuses(request(endpoint, "localhost", "/health?view=short", wrongTrust), "bigip.http.probe-leaf");
        refuses(request(endpoint, "other.test", "/health?view=short", trust), "bigip.http.probe-tls");
        refuses(request(endpoint, "localhost", "//other.test", trust), "bigip.http.probe-argument");
        System.out.write(verified.leafSha256());
        System.out.write(verified.rootsSha256());
    }
}
