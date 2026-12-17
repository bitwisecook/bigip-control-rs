// SPDX-License-Identifier: MIT

import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.List;
import io.github.bitwisecook.bigip.application.Application;
import io.github.bitwisecook.bigip.model.ObjectIdentity;
import io.github.bitwisecook.bigip.model.ObjectKind;

public class RolloutTest {
    public static void main(String[] args) throws Exception {
        var source = Path.of(args[0]);
        var plan = Application.plan(source);
        var first = plan.stages().get(0);
        var east = first.allocations().get(0);
        var green = east.after().get(1);
        assert east.site().equals("east");
        assert east.ingress().kind() == ObjectKind.VIRTUAL_SERVER;
        assert green.object().kind() == ObjectKind.POOL && green.basisPoints() == 500;
        assert green.object().path().orElseThrow().toString().equals("/Common/checkout-green");
        try {
            east.after().clear();
            throw new AssertionError("traffic weights were mutable");
        } catch (UnsupportedOperationException expected) {
            assert east.after().size() == 2;
        }
        var nested = new ObjectIdentity("dns", "Tenant", ObjectKind.WIDE_IP, "/Tenant/apps/edge/name");
        assert nested.path().orElseThrow().folders().equals(List.of("apps", "edge"));
        var shortName = new ObjectIdentity("dns", "Tenant", ObjectKind.WIDE_IP, "checkout.example.test");
        assert shortName.path().isEmpty();
        var wrongPartition = new ObjectIdentity("dns", "Tenant", ObjectKind.WIDE_IP, "/Common/checkout");
        assert wrongPartition.path().isEmpty();
        var modified = Files.readString(source).replace("\"application\": \"checkout\"", "\"application\": \"café 🧭\"");
        assert Application.plan(modified.getBytes(StandardCharsets.UTF_8)).application().equals("café 🧭");
        try {
            Application.plan(new byte[0]);
            throw new AssertionError("an empty release was accepted");
        } catch (IllegalArgumentException expected) {
            assert expected.getMessage().contains("nonempty release document");
        }
    }
}
