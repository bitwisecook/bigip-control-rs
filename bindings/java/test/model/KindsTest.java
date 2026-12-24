// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The generated classes of io.github.bitwisecook.bigip.model, over the fixture device. Run it with
// -ea and -Xcheck:jni.

import java.lang.reflect.Modifier;
import java.util.Arrays;
import java.util.HashSet;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Optional;
import java.util.OptionalLong;
import io.github.bitwisecook.bigip.adaptor.Adaptor;
import io.github.bitwisecook.bigip.adaptor.Device;
import io.github.bitwisecook.bigip.adaptor.FieldState;
import io.github.bitwisecook.bigip.driver.RestDriver;
import io.github.bitwisecook.bigip.errors.NotLoadedException;
import io.github.bitwisecook.bigip.model.Access;
import io.github.bitwisecook.bigip.model.BigipObject;
import io.github.bitwisecook.bigip.model.Catalogue;
import io.github.bitwisecook.bigip.model.Endpoint;
import io.github.bitwisecook.bigip.model.ltm.Pool;
import io.github.bitwisecook.bigip.model.ltm.PoolEdit;
import io.github.bitwisecook.bigip.model.ltm.PoolMembers;
import io.github.bitwisecook.bigip.model.ltm.Virtual;
import io.github.bitwisecook.bigip.model.ltm.VirtualEdit;
import io.github.bitwisecook.bigip.transport.Connection;
import io.github.bitwisecook.bigip.transport.FixtureDevice;

public class KindsTest {
    static final String POOL = "/P/checkout";
    static final String WEB1 = "/P/web1:8443";
    static final String WEB2 = "/P/web2:8443";

    static void endpointsAreEqualByTheirParts() {
        for (var pair : List.of(List.of("/Common/10.0.0.1%5:any", "/Common/10.0.0.1%5:0"),
                List.of("[2001:db8:0::1]:443", "2001:db8::1.443"))) {
            var one = Endpoint.parse(pair.get(0));
            var other = Endpoint.parse(pair.get(1));
            assert one.equals(other) && one.hashCode() == other.hashCode() : pair;
        }
        var different = List.of("10.0.0.1:443", "10.0.0.1%0:443", "10.0.0.1%5:443", "10.0.0.1:80", "10.0.0.1",
            "10.0.0.2:443", "/Common/10.0.0.1:443", "/Common/App/10.0.0.1:443", "web.example.test:443");
        var found = new HashSet<Endpoint>();
        for (var text : different) found.add(Endpoint.parse(text));
        assert found.size() == different.size() : found;
    }

    public static void main(String[] args) throws Exception {
        boolean on = false;
        assert on = true;
        if (!on) throw new AssertionError("Run with -ea");
        aClassReadsTypedFieldsOfAnObservation();
        aFieldThatTheLoadDidNotReadIsAnErrorNotEmpty();
        aReadClassHasNoSetters();
        aClassRefusesAnObservationOfAnotherKind();
        anEditClassSetsAndClearsThroughTheTransaction();
        anEditOfAPoolFieldIsInThePreview();
        aFieldThatTheDeviceSetsHasNoEdit();
        everyGeneratedClassLoads();
        endpointsAreEqualByTheirParts();
        System.out.println("kinds: ok");
    }

    static FixtureDevice fixture() {
        var members = new LinkedHashMap<String, Long>();
        members.put(WEB1, 2L);
        members.put(WEB2, 3L);
        return FixtureDevice.pool(POOL, members);
    }

    static <T extends Throwable> T expect(Class<T> type, Runnable call) {
        try {
            call.run();
        } catch (Throwable thrown) {
            if (type.isInstance(thrown)) return type.cast(thrown);
            throw new AssertionError("Expected " + type.getSimpleName() + ", got " + thrown, thrown);
        }
        throw new AssertionError("Expected " + type.getSimpleName());
    }

    static Pool checkout(Device device) {
        var key = device.key(Pool.KIND, POOL);
        return new Pool(device.load(key).get(key).orElseThrow());
    }

    static void aClassReadsTypedFieldsOfAnObservation() {
        try (var lab = fixture(); var adaptor = Adaptor.open(Map.of("east-a", new RestDriver(Connection.fixture(lab))))) {
            var device = adaptor.device("east-a");
            var key = device.key(Pool.KIND, POOL);
            var view = device.load(key);
            var pool = new Pool(view.get(key).orElseThrow());
            assert pool.name().equals(POOL) && pool.key().equals(key);
            assert pool.loadBalancingMode().equals(Optional.of("round-robin")) : pool.loadBalancingMode();
            assert pool.description().isEmpty();
            assert List.copyOf(pool.members().keySet()).equals(List.of(WEB1, WEB2)) : pool.members();
            PoolMembers web1 = pool.members().get(WEB1);
            assert web1.ratio().equals(OptionalLong.of(2)) : web1.ratio();
            assert pool.members().get(WEB2).ratio().equals(OptionalLong.of(3));
            assert web1.node().equals(Optional.of("/P/web1")) : web1.node();
            assert Pool.allIn(view).equals(Map.of(POOL, pool));
            assert pool.equals(checkout(device)) && pool.hashCode() == checkout(device).hashCode();
            BigipObject object = pool;
            var mode = switch (object) {
                case Pool p -> p.loadBalancingMode().orElseThrow();
                default -> "other";
            };
            assert mode.equals("round-robin");
        }
    }

    static void aFieldThatTheLoadDidNotReadIsAnErrorNotEmpty() {
        try (var lab = fixture(); var adaptor = Adaptor.open(Map.of("east-a", new RestDriver(Connection.fixture(lab))))) {
            var pool = checkout(adaptor.device("east-a"));
            assert pool.fieldState("traffic-acceleration-status") == FieldState.UNREAD : pool.fieldState("traffic-acceleration-status");
            var error = expect(NotLoadedException.class, pool::trafficAccelerationStatus);
            assert error.code().equals("bigip.view.not-loaded") && error.errorClass().equals("invalid");
            assert !error.retryable() && error.retry().equals("refresh");
        }
    }

    static boolean has(Class<?> type, String method) {
        return Arrays.stream(type.getMethods()).anyMatch(m -> m.getName().equals(method));
    }

    static void aReadClassHasNoSetters() {
        for (var type : List.of(Pool.class, PoolMembers.class, PoolEdit.class)) {
            assert Modifier.isFinal(type.getModifiers()) : type;
        }
        assert Arrays.stream(Pool.class.getMethods()).noneMatch(m -> m.getName().startsWith("set")
            || m.getName().startsWith("clear"));
        assert !has(PoolEdit.class, "loadBalancingMode") && !has(PoolEdit.class, "description");
    }

    static void aClassRefusesAnObservationOfAnotherKind() {
        try (var lab = fixture(); var adaptor = Adaptor.open(Map.of("east-a", new RestDriver(Connection.fixture(lab))))) {
            var pool = checkout(adaptor.device("east-a"));
            expect(IllegalArgumentException.class, () -> new Virtual(pool.observation()));
            try (var tx = adaptor.device("east-a").transaction()) {
                expect(IllegalArgumentException.class, () -> new VirtualEdit(tx, pool.key()));
            }
        }
    }

    static void anEditClassSetsAndClearsThroughTheTransaction() {
        try (var lab = fixture(); var adaptor = Adaptor.open(Map.of("east-a", new RestDriver(Connection.fixture(lab))))) {
            var device = adaptor.device("east-a");
            try (var tx = device.transaction()) {
                var edit = new PoolEdit(tx, device.key(Pool.KIND, POOL));
                edit.members().get(WEB1).setRatio(7);
                edit.members().get(WEB2).clearRatio();
                var refused = expect(NullPointerException.class, () -> edit.setDescription(null));
                assert refused.getMessage().contains("clearDescription") : refused.getMessage();
                assert tx.commit().committed();
            }
            assert lab.ratio(POOL, WEB1).getAsLong() == 7;
            assert lab.ratio(POOL, WEB2).getAsLong() == 1;
        }
    }

    static void anEditOfAPoolFieldIsInThePreview() {
        // The fixture device writes only members, so this checks the preview.
        try (var lab = fixture(); var adaptor = Adaptor.open(Map.of("east-a", new RestDriver(Connection.fixture(lab))))) {
            var device = adaptor.device("east-a");
            try (var tx = device.transaction()) {
                new PoolEdit(tx, device.key(Pool.KIND, POOL)).setDescription("checkout");
                tx.load();
                var paths = tx.preview().changes().stream().map(c -> c.path()).toList();
                assert paths.equals(List.of(List.of("description"))) : paths;
            }
        }
    }

    static void aFieldThatTheDeviceSetsHasNoEdit() {
        assert has(Virtual.class, "fwActive");
        assert !has(VirtualEdit.class, "setFwActive") && !has(VirtualEdit.class, "clearFwActive");
        assert has(PoolEdit.class, "setLoadBalancingMode") && has(PoolEdit.class, "clearLoadBalancingMode");
        assert Pool.KIND.equals("ltm/pool") && PoolEdit.KIND.equals("ltm/pool");
        assert Pool.ACCESS == Access.MANAGE;
    }

    static void everyGeneratedClassLoads() throws Exception {
        assert Catalogue.DIGEST.startsWith("sha256:");
        assert Catalogue.CLASSES.size() > 1000 : Catalogue.CLASSES.size();
        for (var entry : Catalogue.CLASSES.entrySet()) {
            var type = Class.forName(entry.getValue());
            assert BigipObject.class.isAssignableFrom(type) : type;
            assert type.getField("KIND").get(null).equals(entry.getKey()) : type;
            assert Catalogue.PACKAGES.contains(type.getPackageName()) : type;
            if (type.getField("ACCESS").get(null) == Access.MANAGE) Class.forName(entry.getValue() + "Edit");
        }
    }
}
