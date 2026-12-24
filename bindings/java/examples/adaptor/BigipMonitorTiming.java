// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import io.github.bitwisecook.bigip.model.Ref;
import io.github.bitwisecook.bigip.model.ltm.MonitorTcp;

/**
 * Shows the interval and the timeout of a TCP monitor. The program reads one monitor from a device,
 * and it changes nothing. Set BIGIP_HOST, BIGIP_USERNAME and BIGIP_PASSWORD.
 */
public class BigipMonitorTiming {
    public static void main(String[] args) {
        BigipConnect.run(() -> {
            if (args.length != 1) throw new IllegalArgumentException("usage: BigipMonitorTiming QUALIFIED_TCP_MONITOR");
            // Open the device with iControl REST. The connection opens at the first read.
            try (var adaptor = BigipConnect.open(BigipConnect.rest())) {
                // Read only this monitor. The class tells the library which kind of monitor it is.
                var view = adaptor.device("site").load(Ref.to(MonitorTcp.class, args[0]));
                var monitor = view.get(MonitorTcp.class, args[0]);

                // The two values are integers, and their unit is one second. An exception here means that
                // the device did not give the value. The program never shows zero in its place.
                // The device increases the revision each time that the monitor changes.
                System.out.printf("%d %d %s%n", monitor.interval().orElseThrow(), monitor.timeout().orElseThrow(),
                    BigipConnect.revision(monitor));
            }
        });
    }
}
