// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Fields that hold nested blocks. Run it with -ea and -Xcheck:jni, and give it the path of
// fixtures/blocks.scf.

import java.nio.file.Path;
import java.util.List;
import java.util.Map;
import io.github.bitwisecook.bigip.adaptor.Adaptor;
import io.github.bitwisecook.bigip.adaptor.LoadOptions;
import io.github.bitwisecook.bigip.adaptor.View;
import io.github.bitwisecook.bigip.driver.ArchiveDriver;
import io.github.bitwisecook.bigip.driver.ArchiveFormat;
import io.github.bitwisecook.bigip.errors.BigipException;
import io.github.bitwisecook.bigip.model.apm.PolicyPolicyItem;
import io.github.bitwisecook.bigip.model.ltm.ProfileHttp;
import io.github.bitwisecook.bigip.model.net.DnsResolver;
import io.github.bitwisecook.bigip.model.net.TunnelsTunnel;
import io.github.bitwisecook.bigip.transport.Connection;

public class BlocksTest {
    static void oneBlockHasTypedFieldsAndLinks(View view) {
        // The file leaves out the block, so each of its fields is unknown.
        var plain = view.get(ProfileHttp.class, "/Common/plain").explicitProxy().orElseThrow();
        try {
            throw new AssertionError(plain.enabled());
        } catch (BigipException error) {
            assert error.code().equals("bigip.view.not-provided") : error;
        }
        var profile = view.get(ProfileHttp.class, "/Common/proxy");
        var proxy = profile.explicitProxy().orElseThrow();
        assert proxy.enabled().orElseThrow();
        assert proxy.hostNames().orElseThrow().equals(List.of("proxy.example.com", "proxy.example.net"));
        assert proxy.parent().orElseThrow().equals(profile) : proxy.parent();
        assert view.object(proxy.ref()).equals(proxy);
        var users = proxy.tunnelName().orElseThrow().usedBy().users();
        assert users.size() == 1 && users.get(0).field().equals("explicit-proxy.tunnel-name") : users;
        assert users.get(0).owner().equals(profile) : users;
    }

    static void blocksWithNamesAreAMapAtEachDepth(View view) {
        var zones = view.get(DnsResolver.class, "/Common/names").forwardZones();
        assert List.copyOf(zones.keySet()).equals(List.of("example.com", "example.net")) : zones;
        var servers = zones.get("example.com").nameservers();
        assert List.copyOf(servers.keySet()).equals(List.of("192.0.2.53:53", "192.0.2.54:53")) : servers;
    }

    static void blocksWithoutNamesKeepTheirOrder(View view) {
        var rules = view.get(PolicyPolicyItem.class, "/Common/start").rules();
        var next = rules.stream().map(rule -> rule.nextItem().orElseThrow().name()).toList();
        assert next.equals(List.of("/Common/allow", "/Common/deny")) : next;
        assert rules.getFirst().caption().orElseThrow().equals("Successful");
    }

    public static void main(String[] args) {
        var driver = new ArchiveDriver(Connection.file(Path.of(args[0]))).withFormat(ArchiveFormat.SCF);
        try (var adaptor = Adaptor.open(Map.of("backup", driver))) {
            var view = adaptor.device("backup").load(LoadOptions.of(
                ProfileHttp.class, DnsResolver.class, TunnelsTunnel.class, PolicyPolicyItem.class));
            oneBlockHasTypedFieldsAndLinks(view);
            blocksWithNamesAreAMapAtEachDepth(view);
            blocksWithoutNamesKeepTheirOrder(view);
        }
        System.out.println("blocks: ok");
    }
}
