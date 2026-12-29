// SPDX-License-Identifier: MIT

import static java.nio.charset.StandardCharsets.UTF_8;

import java.nio.file.Path;
import java.util.List;
import java.util.Map;
import java.util.Optional;
import java.util.OptionalInt;
import java.util.concurrent.CancellationException;
import java.util.concurrent.CompletionException;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicBoolean;
import java.util.concurrent.atomic.AtomicLong;
import java.util.concurrent.atomic.AtomicInteger;
import io.github.bitwisecook.bigip.adaptor.Estate;
import io.github.bitwisecook.bigip.adaptor.InventoryScan;
import io.github.bitwisecook.bigip.adaptor.InventorySnapshot;
import io.github.bitwisecook.bigip.adaptor.InventorySet;
import io.github.bitwisecook.bigip.adaptor.Key;
import io.github.bitwisecook.bigip.adaptor.Providers;
import io.github.bitwisecook.bigip.adaptor.Value;
import io.github.bitwisecook.bigip.driver.InventoryRequest;
import io.github.bitwisecook.bigip.driver.RestDriver;
import io.github.bitwisecook.bigip.driver.RestMethod;
import io.github.bitwisecook.bigip.driver.TmshDriver;
import io.github.bitwisecook.bigip.errors.BigipException;
import io.github.bitwisecook.bigip.errors.InvalidException;
import io.github.bitwisecook.bigip.transport.Connection;
import io.github.bitwisecook.bigip.transport.Exchange;
import io.github.bitwisecook.bigip.transport.RestRequest;
import io.github.bitwisecook.bigip.transport.RestResponse;

public class DriverTest {
    private static final String SECRET = "sentinel-hunter2";
    private static final Map<String, List<String>> HEADERS = Map.of(
        "Content-Type", List.of("application/json"), "Set-Cookie", List.of("a=1", "b=é"), ":status", List.of("200"));

    private interface Call { void run() throws Exception; }

    /** A device in memory that serves REST reads. */
    private static class Device implements Exchange {
        Call beforeResponse = () -> {};
        Map<String, List<String>> headers = HEADERS;
        OptionalInt status = OptionalInt.empty();

        @Override
        public RestResponse send(RestRequest request) throws Exception {
            assert request.headers().keySet().stream().noneMatch("authorization"::equalsIgnoreCase);
            assert !request.toString().contains(SECRET);
            beforeResponse.run();
            return switch (request.target()) {
                case "/mgmt/tm/sys/version" -> response(200, """
                    {"entries":{"version":{"nestedStats":{"entries":{
                        "Version":{"description":"21.1.0.1"},"Build":{"description":"0.0.26"}}}}}}""");
                case "/mgmt/tm/cm/device" -> response(200, "{\"items\":[{\"selfDevice\":true,\"machineId\":\"lab\"}]}");
                case "/mgmt/tm/ltm/monitor/http?%24select=fullPath%2Cgeneration%2Cinterval%2Cname%2Cpartition"
                        + "&%24filter=partition%20eq%20Common&%24top=2&%24skip=0" -> response(200, """
                    {"kind":"tm:ltm:monitor:http:httpcollectionstate","totalItems":1,"items":[
                        {"name":"probe","partition":"Common","fullPath":"/Common/probe","generation":12,"interval":5}]}""");
                case "/mgmt/tm/ltm/virtual?%24select=fullPath%2Cgeneration%2Cname%2Cpartition%2Cpool"
                        + "&%24filter=partition%20eq%20Common&%24top=2&%24skip=0" -> response(200, """
                    {"kind":"tm:ltm:virtual:virtualcollectionstate","totalItems":2,"items":[
                        {"name":"a","partition":"Common","fullPath":"/Common/a","generation":1,"pool":"/Common/back"},
                        {"name":"b","partition":"Common","fullPath":"/Common/b","generation":2,"pool":"/Common/missing"}]}""");
                case "/mgmt/tm/ltm/pool?%24select=fullPath%2Cgeneration%2Cname%2Cpartition"
                        + "&%24filter=partition%20eq%20Common&%24top=2&%24skip=0" -> response(200, """
                    {"kind":"tm:ltm:pool:poolcollectionstate","totalItems":1,"items":[
                        {"name":"back","partition":"Common","fullPath":"/Common/back","generation":42}]}""");
                default -> response(404, "{\"code\":404,\"message\":\"The requested object was not found.\"}");
            };
        }

        private RestResponse response(int normal, String body) {
            return RestResponse.of(status.orElse(normal), headers, body.getBytes(UTF_8));
        }
    }

    private static BigipException fails(Call call) {
        try {
            call.run();
        } catch (BigipException error) {
            assert !error.record().contains("sentinel") : "the record has the secret";
            return error;
        } catch (Exception error) {
            throw new AssertionError("expected an error of the library", error);
        }
        throw new AssertionError("expected an error of the library");
    }

    private static RestResponse version(RestDriver driver) {
        return driver.inspect(RestMethod.GET, "/mgmt/tm/sys/version", List.of(), Map.of());
    }

    private static void checkReads() {
        var device = new Device();
        var offline = new IllegalStateException(SECRET);
        var driver = new RestDriver(Connection.exchange(device));
        var response = version(driver);
        assert response.status() == 200 && new String(response.body(), UTF_8).contains("21.1.0.1");
        var cookies = response.headers().stream().filter(header -> header.name().equals("set-cookie"))
            .map(RestResponse.Header::text).toList();
        assert cookies.equals(List.of("a=1", "b=é")) && response.headers().size() == 3;

        var estate = "{}".getBytes(UTF_8);
        device.beforeResponse = () -> { throw offline; };
        for (Call read : List.<Call>of(() -> version(driver), () -> driver.sampleRuleTiming("/Common/rule"),
                () -> driver.sampleConnections(443), driver::declaredApplications,
                () -> driver.declaredApplication("/Common/shop"))) {
            assert fails(read).getCause() == offline;
        }
        // The exception of one call is not the cause of the next one.
        var invalid = fails(() -> driver.inspect(RestMethod.GET, "not a route", List.of(), Map.of()));
        assert invalid instanceof InvalidException && invalid.getCause() == null;
        assert fails(() -> Estate.preview(estate, Map.of("east", driver), Providers.inMemory()))
            instanceof InvalidException;

        device.beforeResponse = () -> { throw new InterruptedException(); };
        assert fails(() -> version(driver)).getCause() instanceof InterruptedException;
        assert !Thread.interrupted() : "the exchange ran on another thread";
        device.beforeResponse = () -> {};
        for (int status : new int[] {-1, 0, 99, 1000, 65736}) {
            device.status = OptionalInt.of(status);
            assert fails(() -> version(driver)).getCause() instanceof IllegalArgumentException;
        }
        device.status = OptionalInt.empty();
        for (var header : List.of(Map.entry("not a name", "text"), Map.entry("X-Text", "two\nlines"),
                Map.entry("X-Text", "a\0b"), Map.entry("X-Text", "€"))) {
            device.headers = Map.of(header.getKey(), List.of(header.getValue()));
            assert fails(() -> version(driver)).getCause() instanceof IllegalArgumentException;
        }
        device.headers = HEADERS;
        assert version(driver).status() == 200;
        var silent = new RestDriver(Connection.exchange(request -> null));
        assert fails(() -> version(silent)).getCause() instanceof NullPointerException;
    }

    /** An interrupt ends the wait, and the library sends no other request. */
    private static void checkInterrupt() {
        var device = new Device();
        var sent = new AtomicInteger();
        var driver = new RestDriver(Connection.exchange(device));
        device.beforeResponse = () -> {
            sent.incrementAndGet();
            Thread.sleep(200);
        };
        Thread.currentThread().interrupt();
        try {
            version(driver);
            throw new AssertionError("the interrupted request gave a response");
        } catch (CancellationException expected) {
            assert Thread.interrupted() : "the interrupt flag is lost";
        }
        assert sent.get() <= 1 : "the wait sent more requests";
    }

    private static void checkInventory() {
        var driver = new RestDriver(Connection.exchange(new Device()));
        var request = new InventoryRequest("site", "ltm/monitor/http", "Common", List.of("interval"), 2, 2);
        var inventory = driver.inventory(request).join();
        assert inventory.authority().equals("site") && inventory.member().equals("machineId:lab");
        assert inventory.version().equals("21.1.0.1") && inventory.build().equals("0.0.26");
        assert inventory.readAt().toEpochMilli() > 0 && inventory.observations().size() == 1;
        var row = inventory.observations().getFirst();
        assert row.key().name().equals("/Common/probe") && row.revision().orElseThrow() == 12;
        assert row.fields().size() == 1 && row.value("interval").orElseThrow().equals(new Value.Number(5));
    }

    private static void checkTmshOverBash() {
        var ssh = Connection.ssh("bigip.invalid", "admin", Path.of("known_hosts"));
        new TmshDriver(Connection.tmshOverBash(ssh));
        assert fails(() -> Connection.tmshOverBash(Connection.https("bigip.invalid", "admin")))
            .code().equals("bigip.connection.carrier");
    }

    private static void checkInventorySnapshot() {
        var device = new Device();
        var calls = new AtomicInteger();
        device.beforeResponse = calls::incrementAndGet;
        var driver = new RestDriver(Connection.exchange(device));
        var pool = new InventoryRequest("site", "ltm/pool", "Common", List.of(), 2, 2);
        var virtual = new InventoryRequest("site", "ltm/virtual", "Common", List.of("default-pool"), 2, 2);
        var front = new Key("ltm/virtual", "/Common/a");
        var pending = new Key("ltm/virtual", "/Common/b");
        var backend = new Key("ltm/pool", "/Common/back");
        InventoryScan selected;
        InventoryScan all;
        int before;
        try (var snapshot = driver.inventorySnapshot(List.of(pool, virtual)).join()) {
            assert snapshot.authority().equals("site") && snapshot.member().equals("machineId:lab");
            assert snapshot.version().equals("21.1.0.1") && snapshot.build().equals("0.0.26");
            assert snapshot.readAt().toEpochMilli() > 0;
            before = calls.get();
            var link = snapshot.link(front, "default-pool");
            assert link.state() == InventorySnapshot.LinkState.RESOLVED;
            assert link.target().orElseThrow().equals(snapshot.observation(backend).orElseThrow());
            assert snapshot.link(pending, "default-pool").state() == InventorySnapshot.LinkState.NOT_LOADED;
            selected = snapshot.scan(new InventoryScan.Query("ltm/virtual",
                Optional.of("Common"), Optional.of(List.of()))).join();
            all = snapshot.scan(new InventoryScan.Query("ltm/virtual")).join();
        }
        try (selected; all; var first = selected.page(1).join()) {
            assert selected.sharesRevision(all) && !selected.hasCoverage();
            assert first.rows().getFirst().key().equals(front) && first.rows().getFirst().fields().isEmpty();
            var cursor = first.next().orElseThrow();
            try {
                all.page(1, cursor).join();
                throw new AssertionError("A different scan accepted the cursor");
            } catch (CompletionException error) {
                assert ((BigipException) error.getCause()).code().equals("bigip.inventory.continuation");
            }
            try (var second = selected.page(1, cursor).join(); var allRows = all.page(2).join()) {
                assert second.rows().getFirst().key().equals(pending) && second.next().isEmpty();
                assert allRows.rows().getFirst().value("default-pool").orElseThrow()
                    .equals(new Value.Text("/Common/back"));
            }
        }
        assert calls.get() == before;
        try {
            driver.inventorySnapshot(List.of(pool, pool)).join();
            throw new AssertionError("Duplicate object keys were accepted");
        } catch (CompletionException error) {
            assert ((BigipException) error.getCause()).code().equals("bigip.inventory.duplicate");
        }
    }

    private static void checkScopedInventoryRefresh() throws Exception {
        final String target = "/mgmt/tm/ltm/monitor/http?%24select=fullPath%2Cgeneration%2Cinterval%2Cname%2Cpartition"
            + "&%24filter=partition%20eq%20Common&%24top=2&%24skip=0";
        var generation = new AtomicLong(9_007_199_254_740_993L);
        var reads = new AtomicInteger();
        var holdNext = new AtomicBoolean();
        var started = new CountDownLatch(1);
        var release = new CountDownLatch(1);
        var driver = new RestDriver(Connection.exchange(new Device() {
            @Override
            public RestResponse send(RestRequest request) throws Exception {
                if (!request.target().equals(target)) return super.send(request);
                reads.incrementAndGet();
                if (holdNext.getAndSet(false)) {
                    started.countDown();
                    if (!release.await(10, TimeUnit.SECONDS)) throw new IllegalStateException("Refresh fixture held");
                }
                return RestResponse.of(200, HEADERS, """
                    {"kind":"tm:ltm:monitor:http:httpcollectionstate","totalItems":1,"items":[
                        {"name":"probe","partition":"Common","fullPath":"/Common/probe",
                         "generation":%d,"interval":5}]}""".formatted(generation.get()).getBytes(UTF_8));
            }
        }));
        var request = new InventoryRequest("site", "ltm/monitor/http", "Common", List.of("interval"), 2, 2);
        var scope = new InventorySet.Scope(request.kind(), request.partition());
        var query = new InventoryScan.Query(scope.kind());
        InventoryScan prior;
        InventoryScan updated;
        try (var set = driver.inventorySet(List.of(request)).join(); var snapshot = set.snapshot().join()) {
            var stored = set.projection(scope);
            assert snapshot.authority().equals("site") && snapshot.member().equals("machineId:lab");
            assert snapshot.version().equals("21.1.0.1") && snapshot.build().equals("0.0.26");
            assert snapshot.readAt().equals(stored.readAt());
            set.refresh(List.of()).join();
            assert reads.get() == 1;
            prior = snapshot.scan(query).join();

            generation.incrementAndGet();
            holdNext.set(true);
            var pending = set.refresh(List.of(scope));
            try {
                assert started.await(5, TimeUnit.SECONDS);
                assert pending.cancel(false);
                try (var retained = snapshotAfterWait(set); var scan = retained.scan(query).join()) {
                    assert prior.sharesRevision(scan);
                }
            } finally {
                release.countDown();
            }
            set.refresh(List.of(scope, scope)).join();
            assert reads.get() == 3;
            try (var after = set.snapshot().join()) {
                updated = after.scan(query).join();
                assert !prior.sharesRevision(updated);
            }
        }
        try (prior; updated; var oldPage = prior.page(2).join(); var newPage = updated.page(2).join()) {
            assert oldPage.rows().getFirst().revision().orElseThrow() == 9_007_199_254_740_993L;
            assert newPage.rows().getFirst().revision().orElseThrow() == 9_007_199_254_740_994L;
        }
    }

    private static InventorySnapshot snapshotAfterWait(InventorySet set) throws InterruptedException {
        long deadline = System.nanoTime() + TimeUnit.SECONDS.toNanos(5);
        for (;;) {
            try {
                return set.snapshot().join();
            } catch (CompletionException failure) {
                if (!(failure.getCause() instanceof BigipException error)
                    || !error.code().equals("bigip.inventory.busy") || System.nanoTime() >= deadline) {
                    throw failure;
                }
                Thread.sleep(5);
            }
        }
    }

    public static void main(String[] args) throws Exception {
        checkTmshOverBash();
        checkReads();
        checkInventory();
        checkInventorySnapshot();
        checkScopedInventoryRefresh();
        checkInterrupt();
    }
}
