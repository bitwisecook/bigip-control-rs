// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import java.math.BigInteger;
import java.util.Optional;

/**
 * Shows the CPU cycles of each event of an iRule. The program reads the counters of a device one time.
 * It does not change the device. The iRule must have timing enabled.
 */
public class BigipSampleTiming {
    /** Returns a counter as text, or "-" if the device did not give it. That is not the same as zero. */
    private static String display(Optional<BigInteger> counter) {
        return counter.map(BigInteger::toString).orElse("-");
    }

    public static void main(String[] args) {
        BigipConnect.run(() -> {
            if (args.length != 1) throw new IllegalArgumentException("usage: BigipSampleTiming RULE");
            // Read the counters one time. The sample also tells which device answered, and its version.
            var sample = BigipConnect.rest().sampleRuleTiming(args[0], BigipConnect.providers());
            var device = sample.device();
            System.out.printf("%s %s %s%n", device.member(), device.version(), device.build());
            // A warning tells why the counters can be wrong, for example if the iRule has no timing.
            System.out.println(sample.timing().warning().orElse("-"));
            // Show for each event: the executions, the minimum of the cycles, and the executions that stopped
            // with an error.
            for (var row : sample.timing().events()) {
                System.out.printf("%s %s %s %s%n", row.event(), display(row.executions()),
                    display(row.minCycles()), display(row.aborts()));
            }
        });
    }
}
