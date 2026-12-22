// SPDX-License-Identifier: MIT

import java.nio.file.Path;
import java.util.Locale;
import java.util.stream.Collectors;
import io.github.bitwisecook.bigip.adaptor.Device;
import io.github.bitwisecook.bigip.adaptor.FieldState;
import io.github.bitwisecook.bigip.adaptor.LoadOptions;
import io.github.bitwisecook.bigip.adaptor.Observation;
import io.github.bitwisecook.bigip.driver.ArchiveDriver;
import io.github.bitwisecook.bigip.driver.ArchiveFormat;
import io.github.bitwisecook.bigip.model.MonitorPolicy;
import io.github.bitwisecook.bigip.model.gtm.PoolA;
import io.github.bitwisecook.bigip.model.gtm.WideipA;
import io.github.bitwisecook.bigip.model.ltm.Pool;
import io.github.bitwisecook.bigip.model.ltm.Rule;
import io.github.bitwisecook.bigip.model.ltm.Virtual;
import io.github.bitwisecook.bigip.transport.Connection;

/** Reads a virtual server with its pool, monitors and iRules from an archive. */
public class BigipArchive {
    private static final String MONITOR = "ltm/monitor/";

    /** Shows the mode of a wide IP or a DNS pool, and the names of its pools or members. */
    private static void printAnswers(Observation found, String mode) {
        System.out.println(found.key().kind() + " " + mode + found.parts().values().stream()
            .map(part -> " " + part.key().name()).collect(Collectors.joining()));
    }

    static void print(Device device, String folder) {
        var view = device.load(LoadOptions.kind(Virtual.KIND).follow("default-pool.monitor", "rules"));
        var virtual = new Virtual(view.get(device.key(Virtual.KIND, folder + "/checkout")).orElseThrow());
        var pool = new Pool(view.get(device.key(Pool.KIND, virtual.defaultPool().orElseThrow())).orElseThrow());
        System.out.println(virtual.observation().value("destination").orElseThrow());
        System.out.println(pool.name());
        for (var name : virtual.rules().orElseThrow()) {
            var rule = view.get(device.key(Rule.KIND, name)).orElseThrow();
            System.out.println(name);
            System.out.println(rule.value("code").orElseThrow());
        }
        pool.members().forEach((name, member) -> System.out.println(name + " " + member.node().orElseThrow()));

        var policy = MonitorPolicy.parse(pool.monitor().orElseThrow());
        System.out.println(policy.mode().name().toLowerCase(Locale.ROOT));
        view.objects().forEach((key, monitor) -> {
            // A monitor name does not tell its kind.
            if (!key.kind().startsWith(MONITOR) || !policy.monitors().contains(key.name())) return;
            System.out.println(String.join(" ", key.kind().substring(MONITOR.length()),
                monitor.value("interval").orElseThrow().toString(), monitor.value("timeout").orElseThrow().toString()));
        });

        var key = device.key(WideipA.KIND, folder + "/checkout.example.test");
        var wideIp = device.load(key).get(key).orElseThrow();
        printAnswers(wideIp, new WideipA(wideIp).poolLbMode().orElseThrow());
        PoolA.allIn(device.load(LoadOptions.kind(PoolA.KIND))).values().forEach(found ->
            printAnswers(found.observation(), found.loadBalancingMode().orElseThrow()));

        // A QKView can leave data out. Then the field is unread, and Virtual.rules() throws.
        var omitted = view.get(device.key(Virtual.KIND, folder + "/without-rules")).orElseThrow().field("rules");
        System.out.println(omitted.filter(field -> field.state() == FieldState.UNSET).isPresent()
            ? "no rules" : "rules are unread");
    }

    public static void main(String[] args) {
        BigipConnect.run(() -> {
            if (args.length < 2) throw new IllegalArgumentException("usage: BigipArchive scf|ucs|qkview PATH [FOLDER]");
            var driver = new ArchiveDriver(Connection.file(Path.of(args[1])))
                .withFormat(ArchiveFormat.valueOf(args[0].toUpperCase(Locale.ROOT)));
            try (var adaptor = BigipConnect.open(driver)) {
                print(adaptor.device("site"), args.length > 2 ? args[2] : "/Tenant/App");
            }
        });
    }
}
