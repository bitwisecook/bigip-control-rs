// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import io.github.bitwisecook.bigip.model.Ref;
import io.github.bitwisecook.bigip.model.ltm.Pool;

/**
 * Shows the address and the port of each member of a pool. The program reads one pool from a device,
 * and it changes nothing. Set BIGIP_HOST, BIGIP_USERNAME and BIGIP_PASSWORD.
 */
public class BigipPoolMembers {
    public static void main(String[] args) {
        BigipConnect.run(() -> {
            boolean withMonitor = args.length == 2 && args[1].equals("--with-monitor");
            if (args.length != 1 && !withMonitor) {
                throw new IllegalArgumentException("usage: BigipPoolMembers QUALIFIED_POOL [--with-monitor]");
            }
            // Open the device with iControl REST. The connection opens at the first read.
            try (var adaptor = BigipConnect.open(BigipConnect.rest())) {
                // One load reads the pool with its members, thus all the data has one revision.
                var view = adaptor.device("site").load(Ref.to(Pool.class, args[0]));
                var pool = view.get(Pool.class, args[0]);

                // The driver can be unable to prove that the list is complete. Then members() throws, and
                // the program does not show a part of the list as if it were all of it.
                pool.members().forEach((name, member) ->
                    // The endpoint has the address, the route domain and the port of the member. It is
                    // empty if the node has a host name, because its address is not known here.
                    System.out.println(member.endpoint()
                        .map(endpoint -> String.join(" ", name, BigipConnect.address(endpoint),
                            BigipConnect.routeDomain(endpoint), BigipConnect.port(endpoint)))
                        .orElse(name + " -")));
                if (withMonitor) showMonitors(pool);
            }
        });
    }

    private static void showMonitors(Pool pool) {
        // The rule tells how many monitors must succeed before a member gets traffic.
        var rule = pool.monitor().orElseThrow();
        System.out.println("policy "
            + (rule.minimum().isPresent() ? "at_least:" + rule.minimum().getAsInt() : "all_of"));
        System.out.println("revision " + BigipConnect.revision(pool));

        // The program did not load the monitors, thus it can show only their names.
        rule.monitors().names().forEach(name -> System.out.println("monitor " + name));
    }
}
