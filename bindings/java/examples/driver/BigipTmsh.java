// SPDX-License-Identifier: MIT

import java.io.IOException;
import java.net.Inet6Address;
import java.nio.file.Path;
import io.github.bitwisecook.bigip.adaptor.Archive;
import io.github.bitwisecook.bigip.model.Endpoint;
import io.github.bitwisecook.bigip.adaptor.ReadSession;
import static io.github.bitwisecook.bigip.adaptor.Archive.Kind.*;

public class BigipTmsh {
    private static String required(String key) {
        var value = System.getenv(key);
        if (value == null || value.isEmpty()) throw new IllegalArgumentException("Set " + key);
        return value;
    }

    private static Archive.Fields read(ReadSession session, Archive.Kind kind, String path, String... fields)
        throws IOException {
        var result = session.observe(kind, path, fields);
        return result.value().orElseThrow(() -> new IOException(path + ": " + result.state()));
    }

    static ReadSession openSession() throws IOException {
        var host = required("BIGIP_HOST");
        var username = required("BIGIP_USERNAME");
        var password = required("BIGIP_PASSWORD");
        return switch (System.getenv().getOrDefault("BIGIP_TMSH_TRANSPORT", "ssh")) {
            case "ssh" -> ReadSession.openSsh(host, username, password, Path.of(required("BIGIP_KNOWN_HOSTS")),
                Integer.parseInt(System.getenv().getOrDefault("BIGIP_SSH_PORT", "22")));
            case "rest" -> ReadSession.openTmshOverRest(host, username, password,
                Integer.parseInt(System.getenv().getOrDefault("BIGIP_REST_PORT", "443")),
                !(host.equals("127.0.0.1") && "1".equals(System.getenv("BIGIP_REST_TEST_INSECURE"))));
            default -> throw new IllegalArgumentException("BIGIP_TMSH_TRANSPORT must be ssh or rest");
        };
    }

    public static void main(String[] args) throws IOException {
        try (var session = openSession()) {
            var virtual = read(session, VIRTUAL_SERVER, args.length > 0 ? args[0] : "/Common/checkout",
                "destination", "pool", "rule_paths");
            var destination = virtual.field("destination").text();
            var endpoint = Endpoint.parse(destination);
            int family = endpoint.host() instanceof Endpoint.Ip ip
                ? (ip.address() instanceof Inet6Address ? 6 : 4) : 0;
            System.out.println("destination " + destination);
            System.out.println("family " + family);
            endpoint.routeDomain().ifPresent(domain -> System.out.println("route domain " + domain));
            endpoint.port().ifPresent(service -> System.out.println("port " + service.number()));

            for (var link : virtual.field("rule_paths").elements()) {
                var path = link.text();
                System.out.println("rule " + path);
                System.out.println(read(session, RULE, path, "source").field("source").text());
            }

            var poolReference = virtual.field("pool");
            if (poolReference == Archive.NullValue.INSTANCE) return;
            var poolPath = poolReference.text();
            var pool = read(session, POOL, poolPath, "member_endpoints", "monitor_policy");
            System.out.println("pool " + poolPath);
            for (var item : pool.field("member_endpoints").elements()) {
                var member = item.object();
                System.out.println("member " + member.field("name").text());
                var address = member.field("endpoint");
                if (address != Archive.NullValue.INSTANCE) System.out.println("member endpoint " + address.text());
            }
            var policy = pool.field("monitor_policy").object();
            var mode = policy.field("mode").text();
            System.out.println("monitor policy " + mode);
            if (mode.equals("inherit") || mode.equals("disabled")) return;
            for (var link : policy.field("monitors").elements()) {
                var path = link.text();
                var monitor = read(session, MONITOR, path, "type", "interval", "timeout");
                System.out.printf("monitor %s %s interval %s timeout %s%n", path, monitor.field("type").text(),
                    monitor.field("interval").number(), monitor.field("timeout").number());
            }
        }
    }
}
