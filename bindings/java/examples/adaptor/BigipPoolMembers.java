// SPDX-License-Identifier: MIT

import java.io.IOException;
import java.util.Locale;
import io.github.bitwisecook.bigip.model.Endpoint;
import io.github.bitwisecook.bigip.adaptor.ReadSession;

public class BigipPoolMembers {
    private static String required(String name) {
        var value = System.getenv(name);
        if (value == null) throw new IllegalArgumentException("set " + name);
        return value;
    }

    public static void main(String[] args) throws IOException {
        boolean withMonitor = args.length == 2 && args[1].equals("--with-monitor");
        if (args.length != 1 && !withMonitor) {
            throw new IllegalArgumentException("usage: BigipPoolMembers QUALIFIED_POOL [--with-monitor]");
        }
        var host = required("BIGIP_HOST");
        var port = Integer.parseInt(System.getenv().getOrDefault("BIGIP_REST_PORT", "443"));
        boolean verify = !(host.equals("127.0.0.1") && "1".equals(System.getenv("BIGIP_REST_TEST_INSECURE")));
        try (var session = ReadSession.openRest(host, required("BIGIP_USERNAME"), required("BIGIP_PASSWORD"),
            port, verify)) {
            var configuration = withMonitor ? session.poolConfiguration(args[0]) : null;
            var members = configuration == null ? session.poolMembers(args[0]) : configuration.members();
            for (var member : members) {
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
            if (configuration != null) {
                var policy = configuration.monitorPolicy();
                var mode = policy.mode().name().toLowerCase(Locale.ROOT);
                var label = policy.minimum().isPresent() ? mode + ":" + policy.minimum().getAsInt() : mode;
                System.out.println("policy " + label);
                System.out.println("revision " + configuration.revision());
                for (String monitor : policy.monitors()) System.out.println("monitor " + monitor);
            }
        }
    }

    private static String hostAddress(Endpoint.Host host) {
        if (host instanceof Endpoint.Ip ip) return ip.address().getHostAddress();
        return ((Endpoint.Fqdn) host).name();
    }
}
