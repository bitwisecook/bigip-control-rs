// SPDX-License-Identifier: MIT

import java.io.IOException;
import java.net.Inet6Address;
import java.nio.file.Path;
import java.util.Locale;
import io.github.bitwisecook.bigip.adaptor.Archive;
import io.github.bitwisecook.bigip.model.Endpoint;
import static io.github.bitwisecook.bigip.adaptor.Archive.Kind.*;

public class BigipArchive {
    private static Archive.Fields read(Archive archive, Archive.Kind kind, String path, String... fields)
        throws IOException {
        return archive.observe(kind, path, fields).value().orElseThrow();
    }

    public static void main(String[] args) throws IOException {
        if (args.length < 2) throw new IllegalArgumentException("usage: BigipArchive scf|ucs|qkview path [folder]");
        var format = Archive.Format.valueOf(args[0].toUpperCase(Locale.ROOT));
        var folder = args.length > 2 ? args[2] : "/Tenant/App";
        try (var archive = Archive.open(Path.of(args[1]), format)) {
            var virtual = read(archive, VIRTUAL_SERVER, folder + "/checkout", "destination", "pool", "rule_paths");
            var destination = virtual.field("destination").text();
            var endpoint = Endpoint.parse(destination);
            if (!(endpoint.host() instanceof Endpoint.Ip ip) || !(ip.address() instanceof Inet6Address) ||
                endpoint.routeDomain().orElseThrow() != 0 || endpoint.port().orElseThrow().number() != 443) {
                throw new IllegalStateException("Unexpected native destination");
            }
            System.out.println(destination);
            var poolPath = virtual.field("pool").text();
            var rulePath = virtual.field("rule_paths").elements().get(0).text();
            System.out.println(poolPath);
            System.out.println(rulePath);
            var rule = read(archive, RULE, rulePath, "source");
            System.out.println(rule.field("source").text());

            var pool = read(archive, POOL, poolPath, "members", "member_endpoints", "monitor_policy");
            System.out.println(pool.field("members").elements().get(0).text());
            var member = pool.field("member_endpoints").elements().get(0).object();
            System.out.println(member.field("name").text());
            System.out.println(member.field("endpoint").text());
            var policy = pool.field("monitor_policy").object();
            System.out.println(policy.field("mode").text());
            var monitor = read(archive, MONITOR, policy.field("monitors").elements().get(0).text(),
                "type", "interval", "timeout");
            System.out.println(monitor.field("type").text());
            System.out.println(monitor.field("interval").number());
            System.out.println(monitor.field("timeout").number());

            var wideIp = read(archive, WIDE_IP, folder + "/checkout.example.test", "pools", "record_type");
            var dnsPoolPath = wideIp.field("pools").elements().get(0).text();
            var dnsPool = read(archive, DNS_POOL, dnsPoolPath, "record_type", "members");
            System.out.println(dnsPoolPath);
            System.out.println(wideIp.field("record_type").text());
            System.out.println(dnsPool.field("record_type").text());
            System.out.println(dnsPool.field("members").elements().get(0).text());

            var omitted = archive.observe(VIRTUAL_SERVER, folder + "/without-rules", "rule_paths");
            System.out.println(omitted.value().isPresent() ? "present" : "unknown");
        }
    }
}
