// SPDX-License-Identifier: MIT

import java.io.IOException;
import io.github.bitwisecook.bigip.model.Endpoint;
import io.github.bitwisecook.bigip.adaptor.ReadSession;

public class BigipVirtualConfiguration {
    private static String required(String name) {
        var value = System.getenv(name);
        if (value == null) throw new IllegalArgumentException("set " + name);
        return value;
    }

    public static void main(String[] args) throws IOException {
        boolean tmsh = args.length == 2 && args[1].equals("--tmsh");
        if (args.length != 1 && !tmsh) {
            throw new IllegalArgumentException("usage: BigipVirtualConfiguration QUALIFIED_VIRTUAL [--tmsh]");
        }
        var host = required("BIGIP_HOST");
        var port = Integer.parseInt(System.getenv().getOrDefault("BIGIP_REST_PORT", "443"));
        boolean verify = !(host.equals("127.0.0.1") && "1".equals(System.getenv("BIGIP_REST_TEST_INSECURE")));
        var username = required("BIGIP_USERNAME");
        var password = required("BIGIP_PASSWORD");
        try (var session = tmsh ? ReadSession.openTmshOverRest(host, username, password, port, verify) :
                                 ReadSession.openRest(host, username, password, port, verify)) {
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
