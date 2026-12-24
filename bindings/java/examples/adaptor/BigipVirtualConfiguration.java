// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import io.github.bitwisecook.bigip.model.Link;
import io.github.bitwisecook.bigip.model.Ref;
import io.github.bitwisecook.bigip.model.ltm.Virtual;

/**
 * Shows the destination, the pool and the iRules of a virtual server. The program reads one virtual
 * server from a device, and it changes nothing. Set BIGIP_HOST, BIGIP_USERNAME and BIGIP_PASSWORD.
 */
public class BigipVirtualConfiguration {
    public static void main(String[] args) {
        BigipConnect.run(() -> {
            boolean tmsh = args.length == 2 && args[1].equals("--tmsh");
            if (args.length != 1 && !tmsh) {
                throw new IllegalArgumentException("usage: BigipVirtualConfiguration QUALIFIED_VIRTUAL [--tmsh]");
            }
            // Open the device with tmsh or with iControl REST. The two give the same objects, thus the
            // other steps do not change.
            try (var adaptor = BigipConnect.open(tmsh ? BigipConnect.tmsh("rest") : BigipConnect.rest())) {
                // Read only this virtual server. The load does not follow its links.
                var view = adaptor.device("site").load(Ref.to(Virtual.class, args[0]));
                var server = view.get(Virtual.class, args[0]);

                // Read all the values before the program shows one. Thus it shows all of them, or an error.
                // A link has the name of the pool, although the load did not read the pool. A virtual
                // server without a pool is normal, for example if an iRule selects one.
                var destination = server.destination().orElseThrow();
                var pool = server.defaultPoolLink().map(Link::name).orElse("-");

                // BIG-IP runs the iRules in this order.
                var rules = server.rules().names();

                System.out.println(String.join(" ", BigipConnect.address(destination),
                    BigipConnect.routeDomain(destination), BigipConnect.port(destination),
                    BigipConnect.revision(server)));
                System.out.println("pool " + pool);
                rules.forEach(rule -> System.out.println("rule " + rule));
            }
        });
    }
}
