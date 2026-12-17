// SPDX-License-Identifier: MIT

import java.io.IOException;
import java.math.BigInteger;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.Optional;
import io.github.bitwisecook.bigip.profile.RuleTiming;

public class BigipRuleTiming {
    private static String display(Optional<BigInteger> counter) {
        return counter.map(BigInteger::toString).orElse("-");
    }

    public static void main(String[] args) throws IOException {
        if (args.length != 2) throw new IllegalArgumentException("usage: BigipRuleTiming RULE STATS.json");
        var timing = RuleTiming.parse(args[0], Files.readAllBytes(Path.of(args[1])));
        for (var row : timing.events()) {
            System.out.printf("%s %s %s %s%n", row.event(), display(row.executions()),
                display(row.minCycles()), display(row.aborts()));
        }
    }
}
