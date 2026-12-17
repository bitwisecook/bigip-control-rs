// SPDX-License-Identifier: MIT

import java.io.IOException;
import java.math.BigInteger;
import java.util.Locale;
import java.util.Optional;
import io.github.bitwisecook.bigip.adaptor.ReadSession;
import io.github.bitwisecook.bigip.profile.ConnectionSample;

public class BigipSampleConnections {
    private static String display(Optional<BigInteger> counter) {
        return counter.map(BigInteger::toString).orElse("-");
    }

    private static String required(String name) {
        var value = System.getenv(name);
        if (value == null) throw new IllegalArgumentException("set " + name);
        return value;
    }

    public static void main(String[] args) throws IOException {
        if (args.length != 1) throw new IllegalArgumentException("usage: BigipSampleConnections LISTENER_PORT");
        var host = required("BIGIP_HOST");
        var port = Integer.parseInt(System.getenv().getOrDefault("BIGIP_REST_PORT", "443"));
        boolean verify = !(host.equals("127.0.0.1") && "1".equals(System.getenv("BIGIP_REST_TEST_INSECURE")));
        ConnectionSample sample;
        try (var session = ReadSession.openRest(host, required("BIGIP_USERNAME"), required("BIGIP_PASSWORD"),
            port, verify)) {
            sample = session.sampleConnections(Integer.parseInt(args[0]));
        } catch (ConnectionSample.ReadException error) {
            System.err.println(error.failure().name().toLowerCase(Locale.ROOT) + ": " + error.getMessage());
            System.exit(1);
            return;
        }
        var device = sample.device();
        System.out.printf("%s %s %s%n", device.member(), device.version(), device.build());
        var table = sample.table();
        table.warning().ifPresent(System.out::println);
        for (var row : table.connections()) {
            var client = row.client();
            var domain = client.routeDomain().isPresent() ? Long.toString(client.routeDomain().getAsLong()) : "-";
            System.out.printf("%s %s %s %d%n", client.ip().getHostAddress(), domain,
                row.listener().ip().getHostAddress(), table.listenerPort());
            row.origin().ifPresent(origin -> System.out.printf("%s %b%n",
                origin.ip().getHostAddress(), origin.port().isPresent()));
            System.out.printf("%s %s %s%n", display(row.clientLeg().bytesReceived()),
                display(row.originLeg().bytesSent()), display(row.originLeg().packetsReceived()));
        }
    }
}
