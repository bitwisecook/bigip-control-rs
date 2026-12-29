// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import java.net.Inet6Address;
import io.github.bitwisecook.bigip.adaptor.Device;
import io.github.bitwisecook.bigip.model.Endpoint;
import io.github.bitwisecook.bigip.model.Ref;
import io.github.bitwisecook.bigip.model.ltm.MonitorTcp;
import io.github.bitwisecook.bigip.model.ltm.Pool;
import io.github.bitwisecook.bigip.model.ltm.Rule;
import io.github.bitwisecook.bigip.model.ltm.Virtual;

/**
 * Shows a virtual server and each object that it uses. The program reads them with tmsh, and it
 * changes nothing. Set BIGIP_TMSH_TRANSPORT to "ssh", or to "rest" for the shell of iControl REST.
 */
public class BigipTmsh {
    private static void showPool(Device device, String name) {
        // Read the pool with its members. This is one command of tmsh.
        var pool = device.load(Ref.to(Pool.class, name)).get(Pool.class, name);
        System.out.println("pool " + pool.name());
        // A member of a node with a host name has no address here.
        pool.members().forEach((memberName, member) -> {
            System.out.println("member " + memberName);
            member.endpoint().ifPresent(endpoint ->
                System.out.println("member address " + BigipConnect.address(endpoint)));
        });

        // The rule tells how many monitors must succeed, and has a link to each monitor.
        var rule = pool.monitor().orElseThrow();
        System.out.println("monitor policy " + (rule.minimum().isPresent() ? "at_least" : "all_of"));
        // The name of a monitor does not tell its kind. This example knows that its monitors are TCP
        // monitors, thus it reads each of them by name.
        for (var path : rule.monitors().names()) {
            var monitor = device.load(Ref.to(MonitorTcp.class, path)).get(MonitorTcp.class, path);
            System.out.printf("monitor %s tcp interval %d timeout %d%n", path, monitor.interval().orElseThrow(),
                monitor.timeout().orElseThrow());
        }
    }

    public static void main(String[] args) {
        BigipConnect.run(() -> {
            var name = args.length > 0 ? args[0] : "/Common/checkout";
            // Make a driver for tmsh. The library logs in at the first read.
            var driver = BigipConnect.tmsh(BigipConnect.setting("BIGIP_TMSH_TRANSPORT", "ssh"));
            try (var adaptor = BigipConnect.open(driver)) {
                // Read only this virtual server. The example reads each other object by its name, thus it
                // sends few commands to a device with many objects. A load with follow() reads all the
                // objects of a kind in one step, which is better for a program that shows many of them.
                var device = adaptor.device("site");
                var server = device.load(Ref.to(Virtual.class, name)).get(Virtual.class, name);

                // The destination is a value with an address, a route domain and a port. The library reads
                // the text of tmsh, thus the program does not split it.
                var endpoint = server.destination().orElseThrow();
                System.out.println("address " + BigipConnect.address(endpoint));
                System.out.println("family " + (endpoint.host() instanceof Endpoint.Ip ip
                    ? (ip.address() instanceof Inet6Address ? 6 : 4) : 0));
                endpoint.routeDomain().ifPresent(domain -> System.out.println("route domain " + domain));
                endpoint.port().ifPresent(port -> System.out.println("port " + port.number()));

                // Show each iRule and its code, in the order in which BIG-IP runs them.
                for (var path : server.rules().names()) {
                    var rule = device.load(Ref.to(Rule.class, path)).get(Rule.class, path);
                    System.out.println("rule " + path);
                    System.out.println(rule.definition().orElseThrow());
                }

                // A virtual server without a pool is normal, for example if an iRule selects one.
                server.defaultPoolLink().ifPresent(pool -> showPool(device, pool.name()));
            }
        });
    }
}
