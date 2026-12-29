// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import java.nio.file.Path;
import java.util.Collection;
import java.util.Locale;
import io.github.bitwisecook.bigip.adaptor.Device;
import io.github.bitwisecook.bigip.adaptor.LoadOptions;
import io.github.bitwisecook.bigip.driver.ArchiveDriver;
import io.github.bitwisecook.bigip.driver.ArchiveFormat;
import io.github.bitwisecook.bigip.errors.BigipException;
import io.github.bitwisecook.bigip.model.gtm.PoolA;
import io.github.bitwisecook.bigip.model.gtm.WideipA;
import io.github.bitwisecook.bigip.model.ltm.MonitorTcp;
import io.github.bitwisecook.bigip.model.ltm.Pool;
import io.github.bitwisecook.bigip.model.ltm.Virtual;
import io.github.bitwisecook.bigip.transport.Connection;

/**
 * Shows a virtual server with its pool, its monitors and its iRules from an archive. The program does
 * not connect to a device, and it changes nothing. The archive must have the objects of the example
 * in one folder. The default folder is /Tenant/App.
 */
public class BigipArchive {
    static void print(Device device, String folder) {
        // Load the virtual servers. Follow the links to the pools, the monitors and the iRules.
        // The steps after this one use the view, and do not read the archive.
        // @start region="loadSavedListener"
        var view = device.load(LoadOptions.of(Virtual.class).follow("default-pool.monitor", "rules")); // @link substring="load" target="Device#load(LoadOptions)"
        var server = view.get(Virtual.class, folder + "/checkout"); // @link substring="get" target="View#get(Class,String)"
        // @end
        System.out.println(server.destination().orElseThrow());

        // Follow the link to the default pool. The value is empty for a virtual server without a pool.
        var pool = server.defaultPool().orElseThrow();
        System.out.println(pool.name());

        // Show each iRule and its code, in the order in which BIG-IP runs them.
        for (var rule : server.rules()) {
            System.out.println(rule.name());
            System.out.println(rule.definition().orElseThrow());
        }

        // Show the node of each member. The program did not load the nodes, so it uses only their names.
        pool.members().forEach((name, member) ->
            System.out.println(name + " " + member.nodeLink().orElseThrow().name()));

        showMonitors(pool);
        showDns(device, folder);

        // A QKView can leave data out. Then the list of the iRules throws an exception, and is not empty.
        // Thus the program can tell no iRules from iRules that are not known.
        try {
            var rules = view.get(Virtual.class, folder + "/without-rules").rules();
            System.out.println(rules.isEmpty() ? "no rules" : rules);
        } catch (BigipException unread) {
            System.out.println("rules are unread");
        }
    }

    private static void showMonitors(Pool pool) {
        // The monitor rule tells how many monitors must succeed.
        var rule = pool.monitor().orElseThrow();
        System.out.println(rule.minimum().isPresent() ? "at_least " + rule.minimum().getAsInt() : "all_of");

        // The rule also has a link to each monitor. A monitor can have one of many kinds, thus use a
        // pattern for each class. This example shows only the timing of TCP monitors.
        for (var monitor : rule.monitors()) {
            if (monitor instanceof MonitorTcp tcp) {
                System.out.printf("tcp %d %d%n", tcp.interval().orElseThrow(), tcp.timeout().orElseThrow());
            }
        }
    }

    private static void showDns(Device device, String folder) {
        // Load the DNS objects of the archive. A wide IP has pools, and a DNS pool has members.
        var view = device.load(WideipA.class, PoolA.class);
        var wideIp = view.get(WideipA.class, folder + "/checkout.example.test");
        showAnswers(wideIp.kind(), wideIp.poolLbMode().orElseThrow().text(), wideIp.pools().keySet());
        for (var pool : view.all(PoolA.class)) {
            showAnswers(pool.kind(), pool.loadBalancingMode().orElseThrow().text(), pool.members().keySet());
        }
    }

    private static void showAnswers(String kind, String mode, Collection<String> names) {
        System.out.println(kind + " " + mode + " " + String.join(" ", names));
    }

    public static void main(String[] args) {
        BigipConnect.run(() -> {
            if (args.length < 2) throw new IllegalArgumentException("usage: BigipArchive scf|ucs|qkview PATH [FOLDER]");
            // Open the archive as a device. The steps after this one are the same for a live device.
            var driver = new ArchiveDriver(Connection.file(Path.of(args[1])))
                .withFormat(ArchiveFormat.valueOf(args[0].toUpperCase(Locale.ROOT)));
            try (var adaptor = BigipConnect.open(driver)) {
                print(adaptor.device("site"), args.length > 2 ? args[2] : "/Tenant/App");
            }
        });
    }
}
