// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import java.io.IOException;
import java.math.BigInteger;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.Optional;
import io.github.bitwisecook.bigip.profile.RuleTiming;

/**
 * Shows the CPU cycles of each event of an iRule from a saved reply. The program reads a JSON file. It
 * does not connect to a device. BIG-IP counts the cycles only for an iRule that has timing enabled.
 */
public class BigipRuleTiming {
    /** Returns a counter as text, or "-" if the reply does not have it. That is not the same as zero. */
    private static String display(Optional<BigInteger> counter) {
        return counter.map(BigInteger::toString).orElse("-");
    }

    public static void main(String[] args) throws IOException {
        if (args.length != 2) throw new IllegalArgumentException("usage: BigipRuleTiming RULE STATS.json");
        // Read the statistics of one iRule. The counters are unsigned 64-bit numbers, thus use BigInteger.
        var timing = RuleTiming.parse(args[0], Files.readAllBytes(Path.of(args[1])));
        // Show for each event: the executions, the minimum of the cycles, and the executions that stopped
        // with an error.
        for (var row : timing.events()) {
            System.out.printf("%s %s %s %s%n", row.event(), display(row.executions()),
                display(row.minCycles()), display(row.aborts()));
        }
    }
}
