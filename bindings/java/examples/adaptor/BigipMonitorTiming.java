// SPDX-License-Identifier: MIT

import io.github.bitwisecook.bigip.model.ltm.MonitorTcp;

public class BigipMonitorTiming {
    public static void main(String[] args) {
        BigipConnect.run(() -> {
            if (args.length != 1) throw new IllegalArgumentException("usage: BigipMonitorTiming QUALIFIED_TCP_MONITOR");
            try (var adaptor = BigipConnect.open(BigipConnect.rest())) {
                var device = adaptor.device("site");
                var key = device.key(MonitorTcp.KIND, args[0]);
                var observed = device.load(key).get(key).orElseThrow();
                var monitor = new MonitorTcp(observed);
                System.out.printf("%d %d %s%n", monitor.interval().orElseThrow(), monitor.timeout().orElseThrow(),
                    BigipConnect.revision(observed));
            }
        });
    }
}
