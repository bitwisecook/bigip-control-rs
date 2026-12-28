// SPDX-License-Identifier: MIT

import static java.nio.charset.StandardCharsets.UTF_8;

import java.nio.file.Path;
import java.util.List;
import java.util.Map;
import java.util.OptionalInt;
import java.util.concurrent.CancellationException;
import java.util.concurrent.atomic.AtomicInteger;
import io.github.bitwisecook.bigip.adaptor.Estate;
import io.github.bitwisecook.bigip.adaptor.Providers;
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

    private static void checkTmshOverBash() {
        var ssh = Connection.ssh("bigip.invalid", "admin", Path.of("known_hosts"));
        new TmshDriver(Connection.tmshOverBash(ssh));
        assert fails(() -> Connection.tmshOverBash(Connection.https("bigip.invalid", "admin")))
            .code().equals("bigip.connection.carrier");
    }

    public static void main(String[] args) {
        checkTmshOverBash();
        checkReads();
        checkInterrupt();
    }
}
