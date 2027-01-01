// SPDX-License-Identifier: MIT

import static java.nio.charset.StandardCharsets.UTF_8;

import java.math.BigInteger;
import java.net.Inet6Address;
import java.nio.file.Path;
import java.time.Instant;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.Optional;
import java.util.OptionalInt;
import java.util.OptionalLong;
import java.util.concurrent.CancellationException;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.CompletionException;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicInteger;
import io.github.bitwisecook.bigip.adaptor.Estate;
import io.github.bitwisecook.bigip.adaptor.LogReader;
import java.util.concurrent.atomic.AtomicBoolean;
import java.util.concurrent.atomic.AtomicLong;
import io.github.bitwisecook.bigip.adaptor.InventoryScan;
import io.github.bitwisecook.bigip.adaptor.InventorySnapshot;
import io.github.bitwisecook.bigip.adaptor.InventorySet;
import io.github.bitwisecook.bigip.adaptor.InventorySearch;
import io.github.bitwisecook.bigip.adaptor.Key;
import io.github.bitwisecook.bigip.adaptor.Providers;
import io.github.bitwisecook.bigip.adaptor.Value;
import io.github.bitwisecook.bigip.driver.InventoryRequest;
import io.github.bitwisecook.bigip.driver.RestDriver;
import io.github.bitwisecook.bigip.driver.RestMethod;
import io.github.bitwisecook.bigip.driver.RrdDataset;
import io.github.bitwisecook.bigip.driver.RrdQuery;
import io.github.bitwisecook.bigip.driver.TmshDriver;
import io.github.bitwisecook.bigip.errors.BigipException;
import io.github.bitwisecook.bigip.errors.InvalidException;
import io.github.bitwisecook.bigip.errors.IntegrityException;
import io.github.bitwisecook.bigip.profile.ConnectionLookup;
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
                case "/mgmt/tm/ltm/virtual?%24select=destination%2CfullPath%2Cgeneration%2Cname%2Cpartition%2Cpool"
                        + "&%24filter=partition%20eq%20Common&%24top=2&%24skip=0" -> response(200, """
                    {"kind":"tm:ltm:virtual:virtualcollectionstate","totalItems":2,"items":[
                        {"name":"a","partition":"Common","fullPath":"/Common/a","generation":1,"pool":"/Common/back","destination":"/Common/192.0.2.1%42:443"},
                        {"name":"b","partition":"Common","fullPath":"/Common/b","generation":2,"pool":"/Common/missing","destination":"/Common/192.0.2.1:443"}]}""");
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

    private static final class RrdDevice extends Device {
        final AtomicInteger reads = new AtomicInteger();
        final AtomicInteger exchanges = new AtomicInteger();
        final CountDownLatch started = new CountDownLatch(1);
        final CountDownLatch release = new CountDownLatch(1);
        final boolean changeMember;
        final boolean hold;
        long resolution = 30;

        RrdDevice(boolean changeMember, boolean hold) {
            this.changeMember = changeMember;
            this.hold = hold;
        }

        @Override public boolean verifiesTls() { return true; }

        @Override public RestResponse send(RestRequest request) throws Exception {
            exchanges.incrementAndGet();
            if (request.target().equals("/mgmt/tm/util/bash")) {
                reads.incrementAndGet();
                assert request.method().equals("POST");
                assert new String(request.body(), UTF_8).contains(
                    "rrdtool fetch /var/rrd/memory AVERAGE --resolution " + resolution + " --start 1700000000 --end 1700000110");
                started.countDown();
                if (hold) assert release.await(10, TimeUnit.SECONDS) : "fixture release did not arrive";
                return RestResponse.of(200, HEADERS, """
                    {"kind":"tm:util:bash:runstate","commandResult":"Rtmmused Rtmmmemory\\n1700000040: NaN 0\\n1700000100: 25.25 90\\n\\n__bigip_shell_status=0\\n"}
                    """.getBytes(UTF_8));
            }
            if (changeMember && reads.get() != 0 && request.target().equals("/mgmt/tm/cm/device")) {
                return RestResponse.of(200, HEADERS,
                    "{\"items\":[{\"selfDevice\":true,\"machineId\":\"other\"}]}".getBytes(UTF_8));
            }
            return super.send(request);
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

    private static final String LOOKUP_TARGET = "/mgmt/tm/sys/connection?options=" +
        "cs-client-addr,2001:db8::80%257,cs-client-port,4321,ss-server-port,8443,all-properties";

    private static final class LookupDevice extends Device {
        final AtomicInteger reads = new AtomicInteger();
        final AtomicInteger lookups = new AtomicInteger();
        int originPort = 8443;
        Call beforeLookup = () -> {};

        @Override public RestResponse send(RestRequest request) throws Exception {
            reads.incrementAndGet();
            assert request.method().equals("GET");
            if (!request.target().equals(LOOKUP_TARGET)) return super.send(request);
            lookups.incrementAndGet();
            beforeLookup.run();
            String body = """
                {"kind":"tm:sys:connection:connectionstats","selfLink":"https://localhost%s&ver=21.1.0.1",
                 "entries":{"row":{"nestedStats":{"entries":{
                     "csClientAddr":{"description":"2001:db8::80%%7"},"csClientPort":{"value":4321},
                     "csServerAddr":{"description":"192.0.2.9"},"csServerPort":{"value":443},
                     "ssClientAddr":{"description":"192.0.2.10"},"ssClientPort":{"value":3210},
                     "ssServerAddr":{"description":"198.51.100.10"},"ssServerPort":{"value":%d},
                     "csBytesIn":{"value":18446744073709551615},"protocol":{"value":6},"slot":{"description":"1"}
                 }}}}}""".formatted(LOOKUP_TARGET, originPort);
            return RestResponse.of(200, Map.of("X-F5-API-Status", List.of("sampled")), body.getBytes(UTF_8));
        }
    }

    private static void checkConnectionLookup() throws Exception {
        var device = new LookupDevice();
        var driver = new RestDriver(Connection.exchange(device));
        var address = Inet6Address.getByAddress(null,
            new byte[] {0x20, 1, 0x0d, (byte)0xb8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, (byte)0x80}, -1);
        var client = ConnectionLookup.Match.socket(address, OptionalLong.of(7), 4321);
        var filters = new HashMap<>(Map.of(ConnectionLookup.End.CLIENT, client, ConnectionLookup.End.ORIGIN,
            ConnectionLookup.Match.port(8443)));
        var query = new ConnectionLookup(filters, 10);
        filters.clear();
        try {
            driver.lookupConnections(new ConnectionLookup(Map.of(), 10));
            throw new AssertionError("an empty lookup was accepted");
        } catch (IllegalArgumentException expected) {
            assert device.reads.get() == 0;
        }
        try {
            ConnectionLookup.Match.port(0);
            throw new AssertionError("a zero port was accepted");
        } catch (IllegalArgumentException expected) {
            assert device.reads.get() == 0;
        }

        Thread.currentThread().interrupt();
        try {
            driver.lookupConnections(query);
            throw new AssertionError("an interrupted lookup returned");
        } catch (CancellationException expected) {
            assert Thread.currentThread().isInterrupted() && device.reads.get() == 0;
        } finally {
            Thread.interrupted();
        }

        var before = Instant.now();
        var found = driver.lookupConnections(query);
        var readStarted = found.readStartedAt().orElseThrow();
        assert readStarted.compareTo(before) >= 0 && readStarted.compareTo(Instant.now()) <= 0 : readStarted;
        assert found.query().equals(query) && found.query().endpoints().get(ConnectionLookup.End.CLIENT).equals(client);
        assert found.device().member().equals("machineId:lab") && found.device().build().equals("0.0.26");
        assert found.warning().orElseThrow().equals("sampled");
        assert device.lookups.get() == 1 && found.connections().size() == 1;
        var row = found.connections().getFirst();
        assert row.client().routeDomain().orElseThrow() == 7 && row.origin().orElseThrow().port().orElseThrow() == 8443;
        assert row.clientLeg().bytesReceived().orElseThrow().equals(BigInteger.ONE.shiftLeft(64).subtract(BigInteger.ONE));
        assert row.originLeg().bytesReceived().isEmpty() && row.ipProtocol().orElseThrow() == 6;
        assert row.slot().orElseThrow().equals("1");

        device.originPort = 8444;
        var refused = fails(() -> driver.lookupConnections(query));
        assert refused instanceof IntegrityException && refused.code().equals("bigip.rest.reply") : refused;
        assert device.lookups.get() == 2;

        var entered = new CountDownLatch(1);
        var release = new CountDownLatch(1);
        device.beforeLookup = () -> {
            entered.countDown();
            release.await();
        };
        var result = new CompletableFuture<Boolean>();
        var waiter = Thread.ofPlatform().daemon().start(() -> {
            try {
                driver.lookupConnections(query);
                result.complete(false);
            } catch (CancellationException expected) {
                result.complete(Thread.currentThread().isInterrupted());
            } catch (Throwable error) {
                result.completeExceptionally(error);
            }
        });
        try {
            assert entered.await(5, TimeUnit.SECONDS) : "lookup did not reach the device";
            waiter.interrupt();
            assert result.get(5, TimeUnit.SECONDS) : "lookup did not preserve the interrupt";
            assert device.lookups.get() == 3 : "lookup sent another request";
        } finally {
            release.countDown();
            waiter.join(5000);
        }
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

    private static void checkRrdHistory() throws Exception {
        var query = new RrdQuery(RrdDataset.MEMORY, Instant.ofEpochSecond(1_700_000_000),
            Instant.ofEpochSecond(1_700_000_110), 30);
        var device = new RrdDevice(false, false);
        var driver = new RestDriver(Connection.exchange(device));
        try {
            driver.rrdHistory(new RrdQuery(query.dataset(), query.start().plusNanos(1), query.end(), 30));
            throw new AssertionError("fractional timestamp was accepted");
        } catch (IllegalArgumentException expected) {
            assert device.exchanges.get() == 0;
        }
        var result = driver.rrdHistory(query).get(5, TimeUnit.SECONDS);
        assert result.query().equals(query) && result.readStartedAt().toEpochMilli() > 0;
        assert result.member().equals("machineId:lab") && result.version().equals("21.1.0.1");
        assert result.build().equals("0.0.26") && device.reads.get() == 1;
        assert result.columns().equals(List.of("Rtmmmemory", "Rtmmused"));
        assert result.observedStepSeconds().orElseThrow() == 60L && result.rows().size() == 2;
        var first = result.rows().getFirst();
        assert first.time().equals(Instant.ofEpochSecond(1_700_000_040));
        assert first.first().orElseThrow() == 0 && first.second().isEmpty();
        var last = result.rows().getLast();
        assert last.time().equals(Instant.ofEpochSecond(1_700_000_100));
        assert last.first().orElseThrow() == 90 && last.second().orElseThrow() == 25.25;

        device.resolution = 0xffff_ffffL;
        var wide = new RrdQuery(query.dataset(), query.start(), query.end(), device.resolution);
        assert driver.rrdHistory(wide).get(5, TimeUnit.SECONDS).query().resolutionSeconds() == 0xffff_ffffL;

        var changed = new RrdDevice(true, false);
        try {
            new RestDriver(Connection.exchange(changed)).rrdHistory(query).join();
            throw new AssertionError("a changed member returned RRD history");
        } catch (CompletionException failure) {
            assert failure.getCause() instanceof BigipException error
                && error.code().equals("bigip.device.identity-changed") : failure;
        }
        assert changed.reads.get() == 1;

        var held = new RrdDevice(false, true);
        var waiting = new RestDriver(Connection.exchange(held)).rrdHistory(query);
        try {
            assert held.started.await(5, TimeUnit.SECONDS) : "no RRD utility dispatch";
            assert waiting.cancel(true) && waiting.isCancelled();
            assert held.reads.get() == 1;
        } finally {
            held.release.countDown();
        }
    }

    private static void checkTmshOverBash() {
        var ssh = Connection.ssh("bigip.invalid", "admin", Path.of("known_hosts"));
        new TmshDriver(Connection.tmshOverBash(ssh));
        assert fails(() -> Connection.tmshOverBash(Connection.https("bigip.invalid", "admin")))
            .code().equals("bigip.connection.carrier");
    }

    private static void checkLogReader() {
        var scope = new LogReader.Origin(LogReader.Source.AUDIT, "site", "machineId:lab", "21.1.0.4", "0.0.3");
        var at = Instant.ofEpochSecond(100, 123456789);
        var head = "Dec 28 04:14:30 foreign-host notice tmsh[4]: 01420002:5: AUDIT - pid=4 status=[Command OK] ";
        var tail = "cmd_data=modify ltm pool /Common/backend description never-retained\n";
        LogReader.Batch batch;
        try (var reader = new LogReader(scope)) {
            assert reader.push(head.getBytes(UTF_8), at).evidence().isEmpty();
            try {
                reader.push(new byte[16385], at);
                throw new AssertionError("Oversized input was accepted");
            } catch (IllegalArgumentException expected) {
                assert expected.getMessage().contains("16 KiB");
            }
            try {
                reader.push(tail.getBytes(UTF_8), Instant.EPOCH.minusNanos(1));
                throw new AssertionError("Pre-epoch receipt time was accepted");
            } catch (IllegalArgumentException expected) {
                assert expected.getMessage().contains("Unix epoch");
            }
            batch = reader.push(tail.getBytes(UTF_8), at);
            assert reader.push(head.getBytes(UTF_8), at).evidence().isEmpty();
            var gap = reader.interrupted(at).evidence().getFirst();
            assert gap.kind() == LogReader.Kind.INTERRUPTED && gap.code().isEmpty();
            assert reader.push(tail.getBytes(UTF_8), at).evidence().isEmpty();
            assert reader.push(new byte[16384], at).evidence().isEmpty();
            assert reader.push("overflow\n".getBytes(UTF_8), at).evidence().getFirst().kind()
                == LogReader.Kind.OVERSIZE_FRAME;
            reader.close();
            try {
                reader.interrupted(at);
                throw new AssertionError("Closed reader was used");
            } catch (IllegalStateException expected) {
                assert expected.getMessage().contains("closed");
            }
        }
        assert batch.origin().equals(scope);
        assert batch.receivedAt().equals(Instant.ofEpochMilli(100123));
        assert batch.evidence().size() == 1;
        var hint = batch.evidence().getFirst();
        assert hint.kind() == LogReader.Kind.MODIFIED;
        assert hint.code().orElseThrow().equals("01420002");
        assert hint.pool().orElseThrow().equals("/Common/backend") && hint.member().isEmpty();
        assert !batch.toString().contains("never-retained");
    }

    private static void checkInventorySnapshot() {
        var device = new Device();
        var calls = new AtomicInteger();
        device.beforeResponse = calls::incrementAndGet;
        var driver = new RestDriver(Connection.exchange(device));
        var pool = new InventoryRequest("site", "ltm/pool", "Common", List.of(), 2, 2);
        var virtual = new InventoryRequest("site", "ltm/virtual", "Common", List.of("default-pool", "destination"), 2, 2);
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
            selected = snapshot.search(new InventorySearch(List.of(
                new InventorySearch.Address("192.0.2.1", Optional.empty(), InventorySearch.WrittenDomain.ANY)),
                Optional.of("ltm/virtual"), Optional.of("Common"), Optional.of(List.of()))).join();
            var exact = new InventorySearch(List.of(new InventorySearch.Name("/Common/aa", 1),
                new InventorySearch.Address("192.0.2.1", Optional.of("destination"), new InventorySearch.ExactDomain(42)),
                new InventorySearch.Field("destination", new InventorySearch.Equals(new Value.Endpoint("192.0.2.1%42:443")))));
            var unqualified = new InventorySearch(List.of(new InventorySearch.Address(
                "192.0.2.1", Optional.empty(), InventorySearch.WrittenDomain.UNQUALIFIED)));
            try (var match = snapshot.search(exact).join(); var plain = snapshot.search(unqualified).join();
                 var matchPage = match.page(2).join(); var plainPage = plain.page(2).join()) {
                assert match.sharesRevision(plain) && !match.hasCoverage();
                assert matchPage.rows().size() == 1 && matchPage.rows().getFirst().key().equals(front);
                assert matchPage.next().isEmpty();
                assert plainPage.rows().size() == 1 && plainPage.rows().getFirst().key().equals(pending);
            }
            try {
                snapshot.search(new InventorySearch(List.of())).join();
                throw new AssertionError("An empty search was accepted");
            } catch (CompletionException error) {
                assert ((BigipException) error.getCause()).code().equals("bigip.inventory.search");
            }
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
        checkLogReader();
        checkTmshOverBash();
        checkReads();
        checkConnectionLookup();
        checkInventory();
        checkRrdHistory();
        checkInventorySnapshot();
        checkScopedInventoryRefresh();
        checkInterrupt();
    }
}
