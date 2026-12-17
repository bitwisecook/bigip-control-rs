// SPDX-License-Identifier: MIT

import java.util.List;
import java.util.Map;
import java.util.Optional;
import io.github.bitwisecook.bigip.driver.Declared;

public class DeclaredTest {
    private static Declared.Declaration shop(String application, String properties) {
        return new Declared.Declaration(application, List.of(new Declared.Resource("tm:ltm:pool", properties)));
    }

    private static Optional<Declared.Declaration> described(String description) {
        return Optional.of(shop("/Common/shop", "{\"name\":\"web\",\"description\":\"" + description + "\"}"));
    }

    private static void refuses(String problem, Optional<Declared.Declaration> previous,
                                Optional<Declared.Declaration> desired) {
        try {
            Declared.plan(previous, desired);
            throw new AssertionError("Invalid plan accepted: " + problem);
        } catch (IllegalArgumentException expected) {
            assert expected.getMessage().contains(problem) : expected.getMessage();
        }
    }

    private static Declared.ApplyException fails(Declared.Plan plan, Optional<Declared.Declaration> current,
                                                 Declared.Fault fault) throws Declared.RequestException {
        try {
            Declared.rehearse(plan, current, fault);
            throw new AssertionError("The rehearsal did not fail");
        } catch (Declared.ApplyException expected) {
            assert expected.application().equals("/Common/shop");
            return expected;
        }
    }

    public static void main(String[] args) throws Declared.RequestException {
        var plan = Declared.plan(described("before"), described("café"));
        assert plan.application().equals("/Common/shop") && plan.action() == Declared.Action.REPLACE;
        assert plan.changes().equals(List.of(new Declared.Change(new Declared.Member("tm:ltm:pool", "web"),
            Declared.ResourceAction.UPDATE, List.of("description"))));
        var inverse = plan.inverse();
        assert inverse.desired().equals(plan.previous()) && inverse.action() == Declared.Action.REPLACE;

        var create = Declared.plan(Optional.empty(), described("after"));
        assert create.action() == Declared.Action.CREATE;
        assert create.inverse().action() == Declared.Action.DELETE;
        assert create.inverse().changes().get(0).action() == Declared.ResourceAction.REMOVE;
        assert Declared.plan(described("after"), described("after")).action() == Declared.Action.UNCHANGED;

        var set = new Declared.Declaration("/Common/shop", described("after").orElseThrow().resources(),
            Optional.of("{\"example\":true}"));
        assert Declared.plan(Optional.empty(), Optional.of(set)).action() == Declared.Action.CREATE;
        refuses("settings", described("after"), Optional.of(set));
        var properties = "{\"name\":\"web\",\"description\":\"after\"}";
        var loaded = new Declared.Resource("tm:ltm:pool", properties, Optional.of("{\"fromData\":{\"text\":\"a\"}}"));
        var load = Declared.plan(described("after"),
            Optional.of(new Declared.Declaration("/Common/shop", List.of(loaded))));
        assert load.changes().get(0).properties().equals(List.of("fromData"));
        var replaced = new Declared.Resource("tm:ltm:pool", properties, Optional.of("{\"kind\":\"other\"}"));
        refuses("kind", Optional.empty(), Optional.of(new Declared.Declaration("/Common/shop", List.of(replaced))));
        refuses("declaration", Optional.empty(), Optional.empty());
        refuses("/Common/other", described("after"), Optional.of(shop("/Common/other", "{\"name\":\"web\"}")));
        refuses("generation", Optional.empty(),
            Optional.of(shop("/Common/shop", "{\"name\":\"web\",\"generation\":4}")));
        refuses("expected", Optional.empty(), Optional.of(shop("/Common/shop", "text")));
        refuses("resource", Optional.empty(), Optional.of(new Declared.Declaration("/Common/shop", List.of())));
    
        try {
            Declared.plan(Optional.empty(), Optional.of(shop("/Common/shop", "{\"name\":\"web\",\"generation\":4}")));
            throw new AssertionError("Read-only property accepted");
        } catch (Declared.DeclarationException expected) {
            assert expected.reason() == Declared.DeclarationReason.READ_ONLY;
            assert expected.fields().equals(Map.of("kind", "tm:ltm:pool", "name", "web", "property", "generation"));
        }
        var empty = Optional.of(new Declared.Declaration("/Common/shop", List.of()));
        assert Declared.plan(described("before"), empty).action() == Declared.Action.REPLACE;

        var applied = Declared.rehearse(plan);
        assert applied.action() == Declared.Action.REPLACE && applied.comparison().orElseThrow().isConfirmed();
        var blocked = fails(plan, Optional.of(shop("/Common/other", "{\"name\":\"web\"}")), Declared.Fault.NONE);
        assert blocked.outcome() == Declared.Outcome.BLOCKED && blocked.delivery() == Declared.Delivery.NOT_SENT;
        assert blocked.failure() == Declared.Failure.DEPLOYMENT_BLOCKED;
        assert blocked.blockers().get(0).reason() == Declared.BlockerReason.ABSENT;
        var refused = fails(plan, Optional.empty(), Declared.Fault.REFUSE);
        assert refused.outcome() == Declared.Outcome.REFUSED && refused.delivery() == Declared.Delivery.ANSWERED;
        var lost = fails(plan, Optional.empty(), Declared.Fault.LOSE_RESPONSE);
        assert lost.outcome() == Declared.Outcome.UNCERTAIN && lost.delivery() == Declared.Delivery.MAYBE_DELIVERED;
        assert lost.observed().orElseThrow().resources().size() == 2;

        var compared = Declared.compare(described("after").orElseThrow(), """
            {"name": "/Common/shop", "partition": "Common", "resources": [{"kind": "tm:ltm:pool",
             "properties": {"fullPath": "/Common/shop/web", "description": "other"}}]}""");
        assert compared.application().resources().get(0).path().equals("/Common/shop/web");
        assert compared.comparison().unconfirmed().get(0).doubt() == Declared.Doubt.DIFFERENT;
    }
}
