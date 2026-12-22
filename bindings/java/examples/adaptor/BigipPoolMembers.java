// SPDX-License-Identifier: MIT

import java.util.Locale;
import io.github.bitwisecook.bigip.adaptor.Value;
import io.github.bitwisecook.bigip.model.Endpoint;
import io.github.bitwisecook.bigip.model.MonitorPolicy;
import io.github.bitwisecook.bigip.model.ltm.Pool;

public class BigipPoolMembers {
    public static void main(String[] args) {
        BigipConnect.run(() -> {
            boolean withMonitor = args.length == 2 && args[1].equals("--with-monitor");
            if (args.length != 1 && !withMonitor) {
                throw new IllegalArgumentException("usage: BigipPoolMembers QUALIFIED_POOL [--with-monitor]");
            }
            try (var adaptor = BigipConnect.open(BigipConnect.rest())) {
                var device = adaptor.device("site");
                // One load reads the pool with its members.
                var key = device.key(Pool.KIND, args[0]);
                var observed = device.load(key).get(key).orElseThrow();
                if (observed.value("members").isEmpty()) {
                    throw new IllegalStateException("The member list of the pool is not known");
                }
                var pool = new Pool(observed);
                pool.members().forEach((name, member) -> {
                    // Without an address, the name of the member has it.
                    var address = member.observation().value("address").map(Value::toString);
                    System.out.println(Endpoint.poolMember(name, address)
                        .map(endpoint -> String.join(" ", name, BigipConnect.address(endpoint),
                            BigipConnect.routeDomain(endpoint), BigipConnect.port(endpoint)))
                        .orElse(name + " -"));
                });
                if (!withMonitor) return;
                var policy = MonitorPolicy.parse(pool.monitor().orElse("default"));
                var mode = policy.mode().name().toLowerCase(Locale.ROOT);
                System.out.println("policy " + mode
                    + (policy.minimum().isPresent() ? ":" + policy.minimum().getAsInt() : ""));
                System.out.println("revision " + BigipConnect.revision(observed));
                policy.monitors().forEach(monitor -> System.out.println("monitor " + monitor));
            }
        });
    }
}
