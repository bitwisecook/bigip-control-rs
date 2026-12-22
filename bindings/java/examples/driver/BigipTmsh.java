// SPDX-License-Identifier: MIT

import java.net.Inet6Address;
import java.util.List;
import java.util.Locale;
import io.github.bitwisecook.bigip.adaptor.Device;
import io.github.bitwisecook.bigip.adaptor.Observation;
import io.github.bitwisecook.bigip.adaptor.Value;
import io.github.bitwisecook.bigip.model.Endpoint;
import io.github.bitwisecook.bigip.model.MonitorPolicy;
import io.github.bitwisecook.bigip.model.ltm.MonitorTcp;
import io.github.bitwisecook.bigip.model.ltm.Pool;
import io.github.bitwisecook.bigip.model.ltm.Rule;
import io.github.bitwisecook.bigip.model.ltm.Virtual;

/** Reads a virtual server and each object that it uses with tmsh, over SSH or the REST utility. */
public class BigipTmsh {
    private static Observation read(Device device, String kind, String name) {
        var key = device.key(kind, name);
        return device.load(key).get(key).orElseThrow();
    }

    private static void printPool(Device device, String name) {
        var pool = new Pool(read(device, Pool.KIND, name));
        System.out.println("pool " + name);
        pool.members().forEach((memberName, member) -> {
            System.out.println("member " + memberName);
            Endpoint.poolMember(memberName, member.observation().value("address").map(Value::toString))
                .ifPresent(endpoint -> System.out.println("member address " + BigipConnect.address(endpoint)));
        });
        var policy = MonitorPolicy.parse(pool.monitor().orElse("default"));
        System.out.println("monitor policy " + policy.mode().name().toLowerCase(Locale.ROOT));
        for (var path : policy.monitors()) {
            // This program knows that its monitors are TCP monitors. A monitor name does not tell its kind.
            var monitor = new MonitorTcp(read(device, MonitorTcp.KIND, path));
            System.out.printf("monitor %s tcp interval %d timeout %d%n", path, monitor.interval().orElseThrow(),
                monitor.timeout().orElseThrow());
        }
    }

    public static void main(String[] args) {
        BigipConnect.run(() -> {
            var driver = BigipConnect.tmsh(BigipConnect.setting("BIGIP_TMSH_TRANSPORT", "ssh"));
            try (var adaptor = BigipConnect.open(driver)) {
                var device = adaptor.device("site");
                var virtual = new Virtual(read(device, Virtual.KIND, args.length > 0 ? args[0] : "/Common/checkout"));
                var endpoint = virtual.destination().orElseThrow();
                System.out.println("address " + BigipConnect.address(endpoint));
                System.out.println("family " + (endpoint.host() instanceof Endpoint.Ip ip
                    ? (ip.address() instanceof Inet6Address ? 6 : 4) : 0));
                endpoint.routeDomain().ifPresent(domain -> System.out.println("route domain " + domain));
                endpoint.port().ifPresent(port -> System.out.println("port " + port.number()));
                for (var name : virtual.rules().orElse(List.of())) {
                    System.out.println("rule " + name);
                    System.out.println(read(device, Rule.KIND, name).value("code").orElseThrow());
                }
                virtual.defaultPool().ifPresent(name -> printPool(device, name));
            }
        });
    }
}
