// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import io.github.bitwisecook.bigip.Json;
import io.github.bitwisecook.bigip.adaptor.Adaptor;
import io.github.bitwisecook.bigip.adaptor.OnboardingTask;
import io.github.bitwisecook.bigip.driver.RestDriver;
import io.github.bitwisecook.bigip.errors.InvalidException;
import io.github.bitwisecook.bigip.errors.NotFoundException;
import io.github.bitwisecook.bigip.secret.SecretToken;
import io.github.bitwisecook.bigip.transport.Connection;
import io.github.bitwisecook.bigip.transport.RestResponse;

public class OnboardingTest {
    private static final String ROOT = "/mgmt/shared/declarative-onboarding";
    private static final String TASK = "d7b29a78-374f-4d15-ae25-90e23bfc312c";
    private static final String SCOPE = """
        {"class":"Device","schemaVersion":"1.9.0","async":true,"Common":{"class":"Tenant",
        "internal":{"class":"VLAN","tag":10,"mtu":9000},
        "license":{"class":"License","regKey":"fixture-document-value"}}}
        """;

    public static void main(String[] args) {
        var requests = new ArrayList<String>();
        var missing = new RestDriver(Connection.exchange(request -> {
            assert request.method().equals("GET") && request.target().equals(ROOT + "/info");
            return response(404, "{}");
        }));
        try (var adaptor = Adaptor.open(Map.of("edge", missing))) {
            try {
                adaptor.device("edge").onboardingExtension();
                throw new AssertionError("a missing extension was accepted");
            } catch (NotFoundException expected) {
                assert expected.getMessage().contains("not installed") : expected;
            }
        }

        var rest = new RestDriver(Connection.exchange(request -> {
            assert request.method().equals("GET") && request.body().length == 0 : request;
            requests.add(request.target());
            var path = request.target().split("\\?", 2)[0];
            return switch (path) {
                case ROOT + "/info" ->
                    response(200, "{\"version\":\"1.49.0\",\"schemaCurrent\":\"1.49.0\",\"schemaMinimum\":\"1.0.0\"}");
                case ROOT, ROOT + "/config" -> response(200, "[]");
                case ROOT + "/inspect" -> response(200, """
                    [{"result":{"status":"OK","code":200},"declaration":{"class":"DO","declaration":{
                    "class":"Device","schemaVersion":"1.9.0","Common":{"class":"Tenant"}}}}]
                    """);
                case ROOT + "/task/" + TASK -> response(200, """
                    {"id":"%s","result":{"status":"OK","code":200}}
                    """.formatted(TASK));
                case "/mgmt/tm/net/vlan/~Common~internal" -> response(200, """
                    {"kind":"tm:net:vlan:vlanstate","name":"internal","partition":"Common",
                    "fullPath":"/Common/internal","generation":3,"mtu":1500,"tag":10,"failsafe":"disabled"}
                    """);
                case "/mgmt/tm/net/vlan", "/mgmt/tm/net/self", "/mgmt/tm/net/route",
                     "/mgmt/tm/net/tunnels/tunnel", "/mgmt/tm/sys/provision" ->
                    response(200, "{\"kind\":\"fixture\",\"items\":[]}");
                default -> throw new AssertionError("unexpected read: " + request);
            };
        }));
        try (var adaptor = Adaptor.open(Map.of("edge", rest))) {
            var device = adaptor.device("edge");
            var extension = device.onboardingExtension();
            assert extension.version().equals("1.49.0");
            assert extension.schemaCurrent().equals("1.49.0") && extension.schemaMinimum().equals("1.0.0");

            var scope = device.onboardingPreview(SCOPE);
            assert scope.contains("\"possible_restores\"") && scope.contains("\"VLAN\"") : scope;
            assert !scope.contains("fixture-document-value") : scope;
            var changes = device.onboardingChanges(SCOPE);
            var fields = (List<?>) ((Map<?, ?>) Json.read(changes)).get("fields");
            var mtu = fields.stream().map(field -> (Map<?, ?>) field)
                .filter(field -> "mtu".equals(field.get("field"))).findFirst().orElseThrow();
            assert "change".equals(mtu.get("effect")) : mtu;
            assert ((Map<?, ?>) mtu.get("now")).get("value").equals(1500L) : mtu;
            assert ((Map<?, ?>) mtu.get("after")).get("value").equals(9000L) : mtu;
            assert !changes.contains("fixture-document-value") : changes;

            var task = device.onboardingTask(TASK);
            assert task.id().equals(TASK) && task.state() == OnboardingTask.State.SUCCEEDED : task;
            assert task.resultCode().orElseThrow() == 200 && !task.rolledBack() && task.messageId().isEmpty() : task;

            var baseline = List.copyOf(requests);
            var token = SecretToken.named("fixture-document");
            invalid(() -> device.onboardingTask("../info"));
            invalid(() -> device.onboardingPreview("{\"secret\": malformed-fixture-value}"));
            invalid(() -> device.onboardingDeployment(SCOPE, token, "unversioned"));
            try (var draft = device.onboardingDeployment(SCOPE, token.withVersion("v1"), "reviewed-do")) {
                assert draft.requestId().equals("reviewed-do") && draft.run().isEmpty();
            }
            assert requests.equals(baseline) : requests;
        }
    }

    private static RestResponse response(int status, String body) {
        return RestResponse.of(status, Map.of(), body.getBytes(StandardCharsets.UTF_8));
    }

    private static void invalid(Runnable request) {
        try {
            request.run();
            throw new AssertionError("invalid input was accepted");
        } catch (InvalidException expected) {
            assert !expected.getMessage().contains("malformed-fixture-value") : expected;
        }
    }
}
