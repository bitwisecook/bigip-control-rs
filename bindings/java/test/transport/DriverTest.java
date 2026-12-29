// SPDX-License-Identifier: MIT

import static java.nio.charset.StandardCharsets.UTF_8;

import java.nio.file.Path;
import java.time.Instant;
import java.util.List;
import java.util.Map;
import java.util.OptionalInt;
import java.util.concurrent.CancellationException;
import java.util.concurrent.CompletionException;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicInteger;
import io.github.bitwisecook.bigip.adaptor.Estate;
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

    public static void main(String[] args) throws Exception {
        checkTmshOverBash();
        checkReads();
        checkInventory();
        checkRrdHistory();
        checkInterrupt();
    }
}
