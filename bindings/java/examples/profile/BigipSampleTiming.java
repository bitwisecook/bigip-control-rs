// SPDX-License-Identifier: MIT

import java.io.IOException;
import java.math.BigInteger;
import java.util.Locale;
import java.util.Optional;
import io.github.bitwisecook.bigip.adaptor.ReadSession;
import io.github.bitwisecook.bigip.profile.TimingSample;

public class BigipSampleTiming {
    private static String display(Optional<BigInteger> counter) {
        return counter.map(BigInteger::toString).orElse("-");
    }

    private static String required(String name) {
        var value = System.getenv(name);
        if (value == null) throw new IllegalArgumentException("set " + name);
        return value;
    }

    public static void main(String[] args) throws IOException {
        if (args.length != 1) throw new IllegalArgumentException("usage: BigipSampleTiming RULE");
        var host = required("BIGIP_HOST");
        var port = Integer.parseInt(System.getenv().getOrDefault("BIGIP_REST_PORT", "443"));
        boolean verify = !(host.equals("127.0.0.1") && "1".equals(System.getenv("BIGIP_REST_TEST_INSECURE")));
        TimingSample sample;
        try (var session = ReadSession.openRest(host, required("BIGIP_USERNAME"), required("BIGIP_PASSWORD"),
            port, verify)) {
            sample = session.sampleRuleTiming(args[0]);
        } catch (TimingSample.ReadException error) {
            System.err.println(error.failure().name().toLowerCase(Locale.ROOT) + ": " + error.getMessage());
            System.exit(1);
            return;
        }
        var device = sample.device();
        System.out.printf("%s %s %s%n", device.member(), device.version(), device.build());
        System.out.println(sample.timing().warning().orElse("-"));
        for (var row : sample.timing().events()) {
            System.out.printf("%s %s %s %s%n", row.event(), display(row.executions()),
                display(row.minCycles()), display(row.aborts()));
        }
    }
}
