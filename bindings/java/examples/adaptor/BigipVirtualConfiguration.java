// SPDX-License-Identifier: MIT

import java.util.List;
import io.github.bitwisecook.bigip.model.ltm.Virtual;

public class BigipVirtualConfiguration {
    public static void main(String[] args) {
        BigipConnect.run(() -> {
            boolean tmsh = args.length == 2 && args[1].equals("--tmsh");
            if (args.length != 1 && !tmsh) {
                throw new IllegalArgumentException("usage: BigipVirtualConfiguration QUALIFIED_VIRTUAL [--tmsh]");
            }
            try (var adaptor = BigipConnect.open(tmsh ? BigipConnect.tmsh("rest") : BigipConnect.rest())) {
                var device = adaptor.device("site");
                var key = device.key(Virtual.KIND, args[0]);
                var observed = device.load(key).get(key).orElseThrow();
                var virtual = new Virtual(observed);
                var rules = virtual.rules().orElse(List.of()); // throws if the device gave a rule without its folder
                var destination = virtual.destination().orElseThrow();
                System.out.println(String.join(" ", BigipConnect.address(destination),
                    BigipConnect.routeDomain(destination), BigipConnect.port(destination),
                    BigipConnect.revision(observed)));
                System.out.println("pool " + virtual.defaultPool().orElse("-"));
                rules.forEach(rule -> System.out.println("rule " + rule));
            }
        });
    }
}
