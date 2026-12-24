// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import java.math.BigInteger;
import java.util.Optional;

/**
 * Shows the connections of a listener port. The program reads the connection table of a device one time.
 * It does not change the device. Set BIGIP_HOST, BIGIP_USERNAME and BIGIP_PASSWORD.
 */
public class BigipSampleConnections {
    /** Returns a counter as text, or "-" if the device did not give it. That is not the same as zero. */
    private static String display(Optional<BigInteger> counter) {
        return counter.map(BigInteger::toString).orElse("-");
    }

    public static void main(String[] args) {
        BigipConnect.run(() -> {
            if (args.length != 1) throw new IllegalArgumentException("usage: BigipSampleConnections LISTENER_PORT");
            // Read the table one time. The sample also tells which device answered, and its version.
            var sample = BigipConnect.rest().sampleConnections(Integer.parseInt(args[0]), BigipConnect.providers());
            var device = sample.device();
            System.out.printf("%s %s %s%n", device.member(), device.version(), device.build());
            var table = sample.table();
            // BIG-IP can limit the table. Then the warning tells that connections are missing.
            table.warning().ifPresent(System.out::println);
            for (var row : table.connections()) {
                // Show the client and the address of the virtual server.
                var client = row.client();
                var domain = client.routeDomain().isPresent() ? Long.toString(client.routeDomain().getAsLong()) : "-";
                System.out.printf("%s %s %s %d%n", client.ip().getHostAddress(), domain,
                    row.listener().ip().getHostAddress(), table.listenerPort());
                // Show the server that BIG-IP selected. A connection without a server has none.
                row.origin().ifPresent(origin -> System.out.printf("%s %b%n",
                    origin.ip().getHostAddress(), origin.port().isPresent()));
                // Show the bytes from the client, and the bytes and the packets of the server side.
                System.out.printf("%s %s %s%n", display(row.clientLeg().bytesReceived()),
                    display(row.originLeg().bytesSent()), display(row.originLeg().packetsReceived()));
            }
        });
    }
}
