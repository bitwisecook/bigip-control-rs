// SPDX-License-Identifier: MIT

import static java.nio.charset.StandardCharsets.UTF_8;

import java.nio.file.Path;
import java.time.Instant;
import java.util.List;
import java.util.Map;
import java.util.OptionalInt;
import java.util.concurrent.CancellationException;
import java.util.concurrent.atomic.AtomicInteger;
import io.github.bitwisecook.bigip.adaptor.Estate;
import io.github.bitwisecook.bigip.adaptor.LogReader;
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

    public static void main(String[] args) {
        checkLogReader();
        checkTmshOverBash();
        checkReads();
        checkInventory();
        checkInterrupt();
    }
}
