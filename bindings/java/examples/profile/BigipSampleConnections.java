// SPDX-License-Identifier: MIT

import java.math.BigInteger;
import java.util.Optional;

public class BigipSampleConnections {
    private static String display(Optional<BigInteger> counter) {
        return counter.map(BigInteger::toString).orElse("-");
    }

    public static void main(String[] args) {
        BigipConnect.run(() -> {
            if (args.length != 1) throw new IllegalArgumentException("usage: BigipSampleConnections LISTENER_PORT");
            var sample = BigipConnect.rest().sampleConnections(Integer.parseInt(args[0]), BigipConnect.providers());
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
        });
    }
}
