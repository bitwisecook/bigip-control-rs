// SPDX-License-Identifier: MIT

import static java.nio.charset.StandardCharsets.UTF_8;

import java.io.IOException;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import java.util.Optional;
import java.util.OptionalInt;
import io.github.bitwisecook.bigip.profile.ConnectionSample;
import io.github.bitwisecook.bigip.driver.Declared;
import io.github.bitwisecook.bigip.adaptor.ReadSession;
import io.github.bitwisecook.bigip.adaptor.ReadSession.RestMethod;
import io.github.bitwisecook.bigip.transport.RestDriver;
import io.github.bitwisecook.bigip.transport.RestRequest;
import io.github.bitwisecook.bigip.transport.RestResponse;
import io.github.bitwisecook.bigip.secret.SecretException;
import io.github.bitwisecook.bigip.secret.SecretException.Reason;
import io.github.bitwisecook.bigip.secret.SecretResolver;
import io.github.bitwisecook.bigip.secret.SecretState;
import io.github.bitwisecook.bigip.secret.SecretToken;
import io.github.bitwisecook.bigip.secret.SecretValue;
import io.github.bitwisecook.bigip.profile.TimingSample;

public class DriverTest {
    private static final String SECRET = "sentinel-hunter2";
    private static final SecretToken PROBE = SecretToken.named("checkout-probe");
    private static final Map<String, List<String>> HEADERS = Map.of(
        "Content-Type", List.of("application/json"), "Set-Cookie", List.of("a=1", "b=é"), ":status", List.of("200"));

    private interface Call { void run() throws Exception; }

    /** A device in memory that has one monitor. */
    private static class Device implements RestDriver {
        Call beforeResponse = () -> {};
        Map<String, List<String>> headers = HEADERS;
        OptionalInt status = OptionalInt.empty();
        String shown = "$M$ab$sealed";
        boolean verifies = true; // the device is in this process
        final List<String> changes = new ArrayList<>();
        byte[] lastBody;

        @Override
        public boolean verifiesTls() {
            return verifies;
        }

        @Override
        public RestResponse send(RestRequest request) throws Exception {
            assert request.headers().keySet().stream().noneMatch("authorization"::equalsIgnoreCase);
            assert !request.toString().contains(SECRET);
            lastBody = request.body();
            beforeResponse.run();
            return switch (request.target()) {
                case "/mgmt/tm/sys/version" -> response(200, """
                    {"entries":{"version":{"nestedStats":{"entries":{
                        "Version":{"description":"21.1.0.1"},"Build":{"description":"0.0.26"}}}}}}""");
                case "/mgmt/tm/cm/device" -> response(200, "{\"items\":[{\"selfDevice\":true,\"machineId\":\"lab\"}]}");
                case "/mgmt/tm/ltm/monitor/http/~Common~probe" -> {
                    if (request.method().equals("PATCH")) changes.add(new String(request.body(), UTF_8));
                    yield response(200, """
                        {"kind":"tm:ltm:monitor:http:httpstate","name":"probe","fullPath":"/Common/probe"%s}"""
                        .formatted(changes.isEmpty() ? "" : ",\"password\":\"" + shown + '"'));
                }
                default -> response(404, "{\"code\":404,\"message\":\"The requested object was not found.\"}");
            };
        }

        private RestResponse response(int normal, String body) {
            return RestResponse.of(status.orElse(normal), headers, body.getBytes(UTF_8));
        }
    }

    private static <T extends Exception> T fails(Class<T> type, Call call) {
        try {
            call.run();
        } catch (Exception error) {
            if (!type.isInstance(error)) throw new AssertionError("expected " + type, error);
            assert !String.valueOf(error.getMessage()).contains("sentinel") : "the message has the secret";
            return type.cast(error);
        }
        throw new AssertionError("expected " + type);
    }

    private static RestResponse version(ReadSession session) throws IOException {
        return session.inspect(RestMethod.GET, "/mgmt/tm/sys/version", List.of(), Map.of());
    }

    private static void checkReads() throws Exception {
        var device = new Device();
        var offline = new IllegalStateException(SECRET);
        try (var session = ReadSession.open(device)) {
            var response = version(session);
            assert response.status() == 200 && new String(response.body(), UTF_8).contains("21.1.0.1");
            var cookies = response.headers().stream().filter(header -> header.name().equals("set-cookie"))
                .map(RestResponse.Header::text).toList();
            assert cookies.equals(List.of("a=1", "b=é")) && response.headers().size() == 3;
            var refused = fails(SecretException.class, () -> session.writeSecret("ltm monitor http", "/Common/probe", "password", PROBE));
            assert refused.reason() == Reason.NO_RESOLVER;

            device.beforeResponse = () -> { throw offline; };
            assert fails(IOException.class, () -> version(session)).getCause() == offline;
            assert fails(IOException.class, () -> session.poolMembers("/Common/web")).getCause() == offline;
            assert fails(TimingSample.ReadException.class, () -> session.sampleRuleTiming("/Common/rule")).getCause() == offline;
            assert fails(ConnectionSample.ReadException.class, () -> session.sampleConnections(443)).getCause() == offline;
            assert fails(Declared.RequestException.class, session::declaredApplications).getCause() == offline;
            assert fails(IOException.class, () -> ReadSession.open(device)).getCause() == offline;
            // The exception of one call is not the cause of the next one.
            assert fails(IOException.class, () -> session.inspect(RestMethod.GET, "not a route", List.of(), Map.of())).getCause() == null;

            device.beforeResponse = () -> { throw new InterruptedException(); };
            assert fails(IOException.class, () -> version(session)).getCause() instanceof InterruptedException;
            assert Thread.interrupted();
            device.beforeResponse = () -> {};
            for (int status : new int[] {-1, 0, 99, 1000, 65736}) {
                device.status = OptionalInt.of(status);
                assert fails(IOException.class, () -> version(session)).getCause() instanceof IllegalArgumentException;
            }
            device.status = OptionalInt.empty();
            for (var header : List.of(Map.entry("not a name", "text"), Map.entry("X-Text", "two\nlines"),
                    Map.entry("X-Text", "a\0b"), Map.entry("X-Text", "€"))) {
                device.headers = Map.of(header.getKey(), List.of(header.getValue()));
                assert fails(IOException.class, () -> version(session)).getCause() instanceof IllegalArgumentException;
            }
            device.headers = HEADERS;
            assert version(session).status() == 200;
        }
        assert fails(IOException.class, () -> ReadSession.open(request -> null)).getCause() instanceof NullPointerException;
        fails(NullPointerException.class, () -> ReadSession.open(null));
    }

    private static SecretState write(Device device, String object, String field, SecretResolver secrets) throws Exception {
        try (var session = ReadSession.open(device, secrets)) {
            return session.writeSecret("ltm monitor http", object, field, PROBE);
        }
    }

    private static SecretException refuses(Reason reason, Device device, SecretResolver secrets) {
        var error = fails(SecretException.class, () -> write(device, "/Common/probe", "password", secrets));
        assert error.reason() == reason : error.reason();
        return error;
    }

    private static void checkWrites() throws Exception {
        SecretResolver secrets = lookup -> Optional.of(SecretValue.of(SECRET));
        var device = new Device();
        assert write(device, "/Common/probe", "password", secrets) == SecretState.ENCRYPTED;
        assert device.changes.equals(List.of("{\"password\":\"" + SECRET + "\"}"));

        // A driver that does not say that it verifies the appliance gets no secret.
        var unverified = new Device();
        unverified.verifies = false;
        refuses(Reason.NOT_WRITTEN, unverified, secrets);
        assert unverified.changes.isEmpty();

        var sent = new ArrayList<byte[]>();
        var lost = new IOException(SECRET);
        var breaks = new Device();
        breaks.beforeResponse = () -> {
            if (breaks.lastBody.length == 0) return;
            sent.add(breaks.lastBody);
            throw lost;
        };
        assert refuses(Reason.UNCERTAIN, breaks, secrets).getCause() == lost;
        for (byte unit : sent.get(0)) assert unit == 0; // the library overwrote the body

        var clear = new Device();
        clear.shown = SECRET;
        refuses(Reason.NOT_ENCRYPTED, clear, secrets);
        refuses(Reason.NOT_FOUND, device, lookup -> Optional.empty());
        refuses(Reason.INVALID_VALUE, device, lookup -> Optional.of(SecretValue.of("$M$ab$" + SECRET)));
        var whole = new Device();
        assert write(whole, "/Common/probe", "password", lookup -> Optional.of(SecretValue.of("a\0" + SECRET)))
            == SecretState.ENCRYPTED;
        assert whole.changes.get(0).endsWith(SECRET + "\"}"); // a null byte does not end the value
        var absent = fails(SecretException.class, () -> write(device, "/Common/absent", "password", secrets));
        assert absent.reason() == Reason.NOT_WRITTEN && absent.getCause() == null;
        fails(IOException.class, () -> write(device, "/Common/probe", "description", secrets));
        assert device.changes.size() == 1;
    }

    public static void main(String[] args) throws Exception {
        checkReads();
        checkWrites();
    }
}
