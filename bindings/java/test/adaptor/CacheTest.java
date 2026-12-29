// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Caches and lists of drivers in Java, over the fixture device. Run it with -ea and -Xcheck:jni.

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
import io.github.bitwisecook.bigip.driver.CachedDriver;
import io.github.bitwisecook.bigip.driver.Driver;
import io.github.bitwisecook.bigip.driver.DriverList;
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
        namesComeFromTheCache();
        aWriteNeverUsesAKeptAnswer();
        aRecoveryBehindACacheReadsFromTheDevice();
        cachesAndListsNest();
        aNameBelongsToARealDriver();
        theArgumentsAreChecked();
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

    static long ratio(Device device, Duration maxAge) {
        return ratio(device.load(LoadOptions.keys(CHECKOUT.ref()).maxAge(maxAge)));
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
            with(new CachedDriver(counted(lab, calls), HOUR), device -> {
                var start = Instant.now().minusMillis(1);
                device.load(CHECKOUT);
                var answered = Instant.now();
                int requests = calls.get();
                changeElsewhere(lab, 5);

                var view = device.load(CHECKOUT);
                assert ratio(view) == 2 && calls.get() == requests;
                var read = view.readAt().orElseThrow();
                assert read.isAfter(start) && !read.isAfter(answered) : start + " " + read + " " + answered;
                var cache = device.caches().get(0);
                assert device.caches().size() == 1 && cache.entries() > 0 && cache.bytes() > 0 && cache.hits() > 0
                    && cache.misses() > 0 && cache.writes() == 0 : cache;

                // With no age the device answers, and the cache keeps the new answer.
                assert ratio(device, Duration.ZERO) == 5 && ratio(device) == 5;
                changeElsewhere(lab, 6);
                assert ratio(device, HOUR) == 5;
                device.clearCaches();
                assert device.caches().get(0).entries() == 0;
                assert ratio(device) == 6;
            });
            assert new View("east-a", Map.of(), List.of()).readAt().isEmpty();
        }
    }

    static void namesComeFromTheCache() throws Exception {
        var calls = new AtomicInteger();
        try (var lab = fixture()) {
            var driver = new CachedDriver(counted(lab, calls), HOUR);
            with(driver, device -> {
                assert device.names(Pool.class).equals(List.of(CHECKOUT));
                int requests = calls.get();
                assert device.names("ltm/pool").equals(List.of(CHECKOUT.ref())) && calls.get() == requests;
                expect(BigipException.class, () -> device.names("ltm/no-such-kind"));
            });
            try (var adaptor = AsyncAdaptor.open(Map.of("east-a", driver))) {
                var device = adaptor.device("east-a");
                assert device.names(Pool.class).get(10, TimeUnit.SECONDS).equals(List.of(CHECKOUT));
                assert device.caches().get(0).entries() > 0;
                device.clearCaches();
                assert device.caches().get(0).entries() == 0;
            }
        }
    }

    static void aWriteNeverUsesAKeptAnswer() throws Exception {
        try (var lab = fixture()) {
            with(new CachedDriver(new RestDriver(Connection.fixture(lab)), HOUR), device -> {
                var kept = device.load(CHECKOUT);
                changeElsewhere(lab, 5);
                assert ratio(device) == 2;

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
                assert ratio(device) == 7;

                // A revert finds a later change by another program, although the cache does not have it.
                changeElsewhere(lab, 9);
                assert ratio(device) == 7;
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
            try (var adaptor = Adaptor.open(Map.of("east-a", new CachedDriver(rest, HOUR)))) {
                var device = adaptor.device("east-a");
                assert ratio(device) == 2;
                lose.set(true);
                expect(BigipException.class, () -> commit(device, 4));
                assert !lose.get();
                var runs = adaptor.recover();
                assert runs.size() == 1 && runs.get(0).state().equals("committed") : runs;
                assert device.caches().get(0).writes() == 0 && ratio(device) == 4;
            }
        }
    }

    static CachedDriver cached(Driver driver) { return new CachedDriver(driver, HOUR, 1 << 20); }

    static void cachesAndListsNest() throws Exception {
        try (var lab = fixture()) {
            var rest = new RestDriver(Connection.fixture(lab));
            var tmsh = new TmshDriver(Connection.fixture(lab));
            var trees = new LinkedHashMap<Driver, Integer>();
            trees.put(cached(new DriverList(rest, tmsh)), 1);
            trees.put(new DriverList(cached(rest), tmsh), 1);
            trees.put(cached(new DriverList(List.of(cached(rest), cached(tmsh)))), 3);
            for (var tree : trees.entrySet()) {
                with(tree.getKey(), device -> {
                    assert device.caches().size() == tree.getValue() : device.caches();
                    device.load(CHECKOUT);
                    commit(device, 11);
                    assert ratio(device) == 11;
                    commit(device, 12);
                    assert ratio(device) == 12;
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
                () -> Adaptor.open(Map.of("east-a", new DriverList(rest, rest))).close());
            assert twice.code().equals("bigip.adaptor.drivers") : twice;
            with(new DriverList(rest, rest.withName("second")), device -> { assert ratio(device) == 2; });
        }
    }

    static void theArgumentsAreChecked() {
        try (var lab = fixture()) {
            var rest = new RestDriver(Connection.fixture(lab));
            var cache = new CachedDriver(rest, HOUR);
            assert cache.driver() == rest && cache.maxAge().equals(HOUR) && cache.maxBytes() == 64 << 20;
            assert new DriverList(rest, cache).drivers().equals(List.of(rest, cache));
            expect(IllegalArgumentException.class, DriverList::new);
            expect(IllegalArgumentException.class, () -> new CachedDriver(rest, Duration.ofNanos(-1)));
            expect(IllegalArgumentException.class, () -> new CachedDriver(rest, HOUR, 0));
            expect(NullPointerException.class, () -> new CachedDriver(null, HOUR));
            expect(IllegalArgumentException.class, () -> LoadOptions.of(Pool.class).maxAge(Duration.ofSeconds(-1)));
            assert new CachedDriver(rest, Duration.ofSeconds(Long.MAX_VALUE)).maxBytes() > 0;
        }
    }
}
