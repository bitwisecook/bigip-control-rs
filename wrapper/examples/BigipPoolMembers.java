// SPDX-License-Identifier: MIT

import java.io.IOException;
import org.tcllsp.bigip.Endpoint;
import org.tcllsp.bigip.ReadSession;

public class BigipPoolMembers {
    private static String required(String name) {
        var value = System.getenv(name);
        if (value == null) throw new IllegalArgumentException("set " + name);
        return value;
    }

    public static void main(String[] args) throws IOException {
        if (args.length != 1) throw new IllegalArgumentException("usage: BigipPoolMembers QUALIFIED_POOL");
        var host = required("BIGIP_HOST");
        var port = Integer.parseInt(System.getenv().getOrDefault("BIGIP_REST_PORT", "443"));
        boolean verify = !(host.equals("127.0.0.1") && "1".equals(System.getenv("BIGIP_REST_TEST_INSECURE")));
        try (var session = ReadSession.openRest(host, required("BIGIP_USERNAME"), required("BIGIP_PASSWORD"),
            port, verify)) {
            for (var member : session.poolMembers(args[0])) {
                if (member.endpoint().isEmpty()) {
                    System.out.printf("%s -%n", member.name());
                    continue;
                }
                var endpoint = member.endpoint().orElseThrow();
                var address = hostAddress(endpoint.host());
                var domain = endpoint.routeDomain().isPresent() ? Long.toString(endpoint.routeDomain().getAsLong()) : "-";
                var service = endpoint.port().map(value -> Integer.toString(value.number())).orElse("-");
                System.out.printf("%s %s %s %s%n", member.name(), address, domain, service);
            }
        }
    }

    private static String hostAddress(Endpoint.Host host) {
        if (host instanceof Endpoint.Ip ip) return ip.address().getHostAddress();
        return ((Endpoint.Fqdn) host).name();
    }
}
