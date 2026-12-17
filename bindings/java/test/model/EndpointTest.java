// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import java.net.Inet6Address;
import java.util.Arrays;
import io.github.bitwisecook.bigip.model.Endpoint;

public class EndpointTest {
    public static void main(String[] args) {
        var ipv6 = Endpoint.parse("/Common/apps/[2001:db8::1%0]:any");
        var address = ((Endpoint.Ip) ipv6.host()).address();
        assert address instanceof Inet6Address;
        assert address.getAddress()[0] == 0x20 && address.getAddress()[15] == 1;
        assert ipv6.routeDomain().orElseThrow() == 0;
        assert ipv6.folder().orElseThrow().equals("/Common/apps");
        assert ipv6.port().orElseThrow().equals(new Endpoint.Port(0, "any"));
        assert ((Endpoint.Ip) Endpoint.parse("[::ffff:192.0.2.1]:443").host()).address() instanceof Inet6Address;

        var ipv4 = Endpoint.parse("192.0.2.3%7:443");
        assert Arrays.equals(((Endpoint.Ip) ipv4.host()).address().getAddress(),
            new byte[] {(byte) 192, 0, 2, 3});
        assert ipv4.routeDomain().orElseThrow() == 7;
        assert ipv4.folder().isEmpty() && ipv4.port().orElseThrow().number() == 443;

        var dns = Endpoint.parse("origin.example.test");
        assert dns.host().equals(new Endpoint.Fqdn("origin.example.test"));
        assert dns.folder().isEmpty() && dns.routeDomain().isEmpty() && dns.port().isEmpty();
        assert Endpoint.parse("192.0.2.3%4294967295:443").routeDomain().orElseThrow() == 4294967295L;

        for (String invalid : new String[] {"[invalid]:443", "::1\0foo", "\ud800"}) {
            try {
                Endpoint.parse(invalid);
                throw new AssertionError("Invalid endpoint accepted");
            } catch (IllegalArgumentException expected) {
                assert !expected.getMessage().isBlank();
            }
        }
    }
}
