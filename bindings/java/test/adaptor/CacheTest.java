// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Caches and ordered drivers in Java, over the fixture device. Run it with -ea and -Xcheck:jni.

import java.time.Duration;
import java.time.Instant;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicBoolean;
import java.util.concurrent.atomic.AtomicInteger;
import io.github.bitwisecook.bigip.adaptor.Adaptor;
import io.github.bitwisecook.bigip.adaptor.Adoption;
import io.github.bitwisecook.bigip.adaptor.AsyncAdaptor;
import io.github.bitwisecook.bigip.adaptor.Device;
import io.github.bitwisecook.bigip.adaptor.LoadOptions;
import io.github.bitwisecook.bigip.adaptor.Outcome;
import io.github.bitwisecook.bigip.adaptor.Value;
import io.github.bitwisecook.bigip.adaptor.View;
import io.github.bitwisecook.bigip.driver.Driver;
import io.github.bitwisecook.bigip.driver.RestDriver;
import io.github.bitwisecook.bigip.driver.TmshDriver;
import io.github.bitwisecook.bigip.errors.BigipException;
import io.github.bitwisecook.bigip.errors.StaleException;
import io.github.bitwisecook.bigip.model.Ref;
import io.github.bitwisecook.bigip.model.ltm.Pool;
import io.github.bitwisecook.bigip.transport.Connection;
import io.github.bitwisecook.bigip.transport.FixtureDevice;

public class CacheTest {
    static final String POOL = "/P/checkout";
    static final String WEB1 = "/P/web1:8443";
    static final Ref<Pool> CHECKOUT = Ref.to(Pool.class, POOL);
    static final Duration HOUR = Duration.ofHours(1);

    interface Work { void run(Device device) throws Exception; }

    public static void main(String[] args) throws Exception {
        boolean on = false;
        assert on = true;
        if (!on) throw new AssertionError("Run with -ea");
        aKeptAnswerServesALoad();
        namesUseTheCacheOnRequest();
        aWriteNeverUsesAKeptAnswer();
        aRecoveryBehindACacheReadsFromTheDevice();
        cachesAndOrderedDriversNest();
        aNameBelongsToARealDriver();
        System.out.println("cache: ok");
    }

    static FixtureDevice fixture() {
        var members = new LinkedHashMap<String, Long>();
        members.put(WEB1, 2L);
        members.put("/P/web2:8443", 1L);
        return FixtureDevice.pool(POOL, members);
    }

    static void with(Driver driver, Work work) throws Exception {
        try (var adaptor = Adaptor.open(Map.of("east-a", driver))) {
            work.run(adaptor.device("east-a"));
        }
    }

    static Driver counted(FixtureDevice lab, AtomicInteger calls) {
        return new RestDriver(Connection.exchange(request -> {
            calls.incrementAndGet();
            return lab.answer(request);
        }));
    }

    static Outcome commit(Device device, long ratio) {
        try (var tx = device.transaction()) {
            tx.set(CHECKOUT.ref(), List.of("members", WEB1, "ratio"), ratio);
            return tx.commit();
        }
    }

    /** A change by another program, which the caches of this one do not see. */
    static void changeElsewhere(FixtureDevice lab, long ratio) throws Exception {
        with(new RestDriver(Connection.fixture(lab)), device -> commit(device, ratio));
    }

    static long ratio(View view) {
        return view.get(Pool.class, POOL).members().get(WEB1).ratio().orElseThrow();
    }

    static long ratio(Device device) { return ratio(device.load(CHECKOUT)); }

    static long kept(Device device) { return ratio(device, HOUR); }

    static long ratio(Device device, Duration maxAge) {
        return ratio(device.loadKept(LoadOptions.keys(CHECKOUT.ref()), maxAge));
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

    static void aKeptAnswerServesALoad() throws Exception {
        var calls = new AtomicInteger();
        try (var lab = fixture()) {
            with(cached(counted(lab, calls)), device -> {
                var start = Instant.now().minusMillis(1);
                device.load(CHECKOUT);
                var answered = Instant.now();
                int requests = calls.get();
                changeElsewhere(lab, 5);

                var view = device.loadKept(LoadOptions.keys(CHECKOUT.ref()), HOUR);
                assert ratio(view) == 2 && calls.get() == requests;
                var read = view.readAt().orElseThrow();
                assert read.isAfter(start) && !read.isAfter(answered) : start + " " + read + " " + answered;
                var cache = device.caches().get(0);
                assert device.caches().size() == 1 && cache.entries() > 0 && cache.bytes() > 0 && cache.hits() > 0
                    && cache.misses() > 0 && cache.writes() == 0 : cache;

                // A plain load asks the device, and the cache keeps the new answer.
                assert ratio(device) == 5 && kept(device) == 5;
                changeElsewhere(lab, 6);
                assert kept(device) == 5 && ratio(device, Duration.ZERO) == 6;
                changeElsewhere(lab, 7);
                device.clearCaches();
                assert device.caches().get(0).entries() == 0;
                assert kept(device) == 7;
            });
            assert new View("east-a", Map.of(), List.of()).readAt().isEmpty();
        }
    }

    static void namesUseTheCacheOnRequest() throws Exception {
        var calls = new AtomicInteger();
        try (var lab = fixture()) {
            var driver = cached(counted(lab, calls));
            with(driver, device -> {
                assert device.names(Pool.class).equals(List.of(CHECKOUT));
                int requests = calls.get();
                assert device.namesKept("ltm/pool", HOUR).equals(List.of(CHECKOUT.ref()));
                assert device.namesKept(Pool.class, HOUR).equals(List.of(CHECKOUT)) && calls.get() == requests;
                assert device.names("ltm/pool").equals(List.of(CHECKOUT.ref())) && calls.get() > requests;
                expect(IllegalArgumentException.class, () -> device.namesKept(Pool.class, HOUR.negated()));
                expect(BigipException.class, () -> device.names("ltm/no-such-kind"));
            });
            try (var adaptor = AsyncAdaptor.open(Map.of("east-a", driver))) {
                var device = adaptor.device("east-a");
                assert device.names(Pool.class).get(10, TimeUnit.SECONDS).equals(List.of(CHECKOUT));
                assert device.namesKept(Pool.class, HOUR).get(10, TimeUnit.SECONDS).equals(List.of(CHECKOUT));
                assert device.caches().get(0).entries() > 0;
                device.clearCaches();
                assert device.caches().get(0).entries() == 0;
            }
        }
    }

    static void aWriteNeverUsesAKeptAnswer() throws Exception {
        try (var lab = fixture()) {
            with(cached(new RestDriver(Connection.fixture(lab))), device -> {
                var kept = device.load(CHECKOUT);
                changeElsewhere(lab, 5);
                assert kept(device) == 2;

                // The value before the change is that of the device, and not the kept one.
                try (var tx = device.transaction()) {
                    tx.set(CHECKOUT.ref(), List.of("members", WEB1, "ratio"), 7);
                    tx.load();
                    var before = tx.preview().changes().get(0).before().orElseThrow();
                    assert before.equals(new Value.Number(5)) : before;
                }

                // An adoption finds that the device changed after the kept view.
                var stale = expect(StaleException.class, () -> device.adopt(List.of(CHECKOUT.ref()),
                    Adoption.of("shop", "ops", "CHG-1").expected(kept)));
                assert stale.code().equals("bigip.adopt.changed") : stale;

                // The write empties the cache.
                var outcome = commit(device, 7);
                assert kept(device) == 7;

                // A revert finds a later change by another program, although the cache does not have it.
                changeElsewhere(lab, 9);
                assert kept(device) == 7;
                expect(BigipException.class, outcome::revert);
                assert lab.ratio(POOL, WEB1).orElseThrow() == 9;
            });
        }
    }

    static void aRecoveryBehindACacheReadsFromTheDevice() throws Exception {
        var lose = new AtomicBoolean();
        try (var lab = fixture()) {
            var rest = new RestDriver(Connection.exchange(request -> {
                var reply = lab.answer(request);
                if (request.method().equals("PATCH") && request.target().startsWith("/mgmt/tm/transaction/")
                    && lose.compareAndSet(true, false)) throw new IllegalStateException("the reply is lost");
                return reply;
            }));
            try (var adaptor = Adaptor.open(Map.of("east-a", cached(rest)))) {
                var device = adaptor.device("east-a");
                assert ratio(device) == 2;
                lose.set(true);
                expect(BigipException.class, () -> commit(device, 4));
                assert !lose.get();
                var runs = adaptor.recover();
                assert runs.size() == 1 && runs.get(0).state().equals("committed") : runs;
                assert device.caches().get(0).writes() == 0 && kept(device) == 4;
            }
        }
    }

    static Driver cached(Driver driver) { return driver.cached(HOUR, 1 << 20); }

    static void cachesAndOrderedDriversNest() throws Exception {
        try (var lab = fixture()) {
            var rest = new RestDriver(Connection.fixture(lab));
            var tmsh = new TmshDriver(Connection.fixture(lab));
            var trees = new LinkedHashMap<Driver, Integer>();
            trees.put(cached(Driver.ordered(List.of(rest, tmsh))), 1);
            trees.put(Driver.ordered(List.of(cached(rest), tmsh)), 1);
            trees.put(cached(Driver.ordered(List.of(cached(rest), cached(tmsh)))), 3);
            for (var tree : trees.entrySet()) {
                with(tree.getKey(), device -> {
                    assert device.caches().size() == tree.getValue() : device.caches();
                    device.load(CHECKOUT);
                    commit(device, 11);
                    assert kept(device) == 11;
                    commit(device, 12);
                    assert kept(device) == 12;
                });
            }
        }
    }

    static void aNameBelongsToARealDriver() throws Exception {
        try (var lab = fixture()) {
            var rest = new RestDriver(Connection.fixture(lab));
            assert rest.name().isEmpty() && rest.withName("main").name().orElseThrow().equals("main");
            with(cached(rest.withName("main")), device -> {
                assert device.load(CHECKOUT).observation(CHECKOUT.ref()).orElseThrow().source().equals("main");
            });
            var twice = expect(BigipException.class,
                () -> Adaptor.open(Map.of("east-a", Driver.ordered(List.of(rest, rest)))).close());
            assert twice.code().equals("bigip.adaptor.drivers") : twice;
            with(Driver.ordered(List.of(rest, rest.withName("second"))), device -> { assert ratio(device) == 2; });
        }
    }
}
