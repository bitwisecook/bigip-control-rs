// SPDX-License-Identifier: MIT

import java.io.IOException;
import io.github.bitwisecook.bigip.adaptor.ReadSession;

public class BigipMonitorTiming {
    private static String required(String name) {
        var value = System.getenv(name);
        if (value == null) throw new IllegalArgumentException("set " + name);
        return value;
    }

    public static void main(String[] args) throws IOException {
        if (args.length != 1) throw new IllegalArgumentException("usage: BigipMonitorTiming QUALIFIED_TCP_MONITOR");
        var host = required("BIGIP_HOST");
        var port = Integer.parseInt(System.getenv().getOrDefault("BIGIP_REST_PORT", "443"));
        boolean verify = !(host.equals("127.0.0.1") && "1".equals(System.getenv("BIGIP_REST_TEST_INSECURE")));
        try (var session = ReadSession.openRest(host, required("BIGIP_USERNAME"), required("BIGIP_PASSWORD"),
            port, verify)) {
            var timing = session.monitorTiming(args[0]);
            System.out.printf("%s %s %s%n", timing.interval(), timing.timeout(), timing.revision());
        }
    }
}
