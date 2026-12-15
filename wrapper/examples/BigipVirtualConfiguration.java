// SPDX-License-Identifier: MIT

import java.io.IOException;
import org.tcllsp.bigip.Endpoint;
import org.tcllsp.bigip.ReadSession;

public class BigipVirtualConfiguration {
    private static String required(String name) {
        var value = System.getenv(name);
        if (value == null) throw new IllegalArgumentException("set " + name);
        return value;
    }

    public static void main(String[] args) throws IOException {
        if (args.length != 1) throw new IllegalArgumentException("usage: BigipVirtualConfiguration QUALIFIED_VIRTUAL");
        var host = required("BIGIP_HOST");
        var port = Integer.parseInt(System.getenv().getOrDefault("BIGIP_REST_PORT", "443"));
        boolean verify = !(host.equals("127.0.0.1") && "1".equals(System.getenv("BIGIP_REST_TEST_INSECURE")));
        try (var session = ReadSession.openRest(host, required("BIGIP_USERNAME"), required("BIGIP_PASSWORD"),
            port, verify)) {
            var readback = session.virtualConfiguration(args[0]);
            var destination = readback.destination();
            var hostName = destination.host() instanceof Endpoint.Ip ip
                ? ip.address().getHostAddress() : ((Endpoint.Fqdn) destination.host()).name();
            var domain = destination.routeDomain().isPresent() ? Long.toString(destination.routeDomain().getAsLong()) : "-";
            var listenerPort = destination.port().map(value -> Integer.toString(value.number())).orElse("-");
            System.out.printf("%s %s %s %s%n", hostName, domain, listenerPort, readback.revision());
            System.out.println("pool " + readback.pool().orElse("-"));
            readback.rules().forEach(rule -> System.out.println("rule " + rule));
        }
    }
}
