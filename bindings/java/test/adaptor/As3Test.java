// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.Optional;
import io.github.bitwisecook.bigip.adaptor.Adaptor;
import io.github.bitwisecook.bigip.adaptor.AsyncAdaptor;
import io.github.bitwisecook.bigip.adaptor.Key;
import io.github.bitwisecook.bigip.adaptor.TemporaryFile;
import io.github.bitwisecook.bigip.adaptor.TenantChange;
import io.github.bitwisecook.bigip.adaptor.Transaction;
import io.github.bitwisecook.bigip.driver.RestDriver;
import io.github.bitwisecook.bigip.errors.BigipException;
import io.github.bitwisecook.bigip.errors.UnsupportedException;
import io.github.bitwisecook.bigip.transport.Connection;
import io.github.bitwisecook.bigip.transport.Exchange;
import io.github.bitwisecook.bigip.transport.RestResponse;

public class As3Test {
    /** Answers from the lines of replies.tsv: the method, the path, the status and the body. */
    private static Exchange replies(Path file) throws Exception {
        var replies = new HashMap<String, RestResponse>();
        for (var line : Files.readAllLines(file)) {
            var part = line.split("\t", 4);
            replies.put(part[0] + ' ' + part[1], RestResponse.of(Integer.parseInt(part[2]),
                Map.of("Content-Type", List.of("application/json")), part[3].getBytes(StandardCharsets.UTF_8)));
        }
        return request -> replies.get(request.method() + ' ' + request.target().split("\\?")[0]);
    }

    private static void showsTheObjects(Transaction change, String operation) {
        try (change) {
            assert change.tenantReviews().isEmpty();
            change.compare();
            var reviews = change.tenantReviews();
            assert reviews.size() == 1 : reviews;
            var review = reviews.get(0);
            assert review.tenant().equals("Shop") && review.version().equals("3.56.0-10") : review;
            assert review.lockKey().isEmpty() && review.drift().isEmpty() : review;
            assert review.changes().equals(List.of(
                new TenantChange("create", new Key("ltm/pool", "/Shop/A1/web"), List.of(), false))) : review;
            assert review.changes().get(0).effect() == TenantChange.Effect.CREATE;
            try {
                change.qualify();
                throw new AssertionError("no refusal");
            } catch (UnsupportedException refused) {
                assert refused.code().equals("bigip.qualify.capability") : refused;
                assert refused.getMessage().contains(operation) : refused;
            }
        }
    }

    private static void refused(String code, Runnable work) {
        try {
            work.run();
        } catch (BigipException refused) {
            assert refused.code().equals(code) : refused;
            assert !refused.getMessage().contains("hidden") : refused;
            return;
        }
        throw new AssertionError("expected " + code);
    }

    public static void main(String[] args) throws Exception {
        var folder = Path.of(args[0]);
        var declaration = Files.readString(folder.resolve("declaration.json"));
        var request = Files.readString(folder.resolve("render.json"));
        var drivers = Map.of("east-a", new RestDriver(Connection.exchange(replies(folder.resolve("replies.tsv")))));
        try (var adaptor = Adaptor.open(drivers)) {
            var device = adaptor.device("east-a");
            showsTheObjects(device.as3Workload(declaration, "Shop", "payments", null), "deploy@3.56.0-10");
            var application = device.fastRender(request);
            assert application.template().equals("own/pool") && application.tenant().equals("Shop") : application;
            assert application.name().equals("A1") && application.declaration().contains("\"web\"") : application;
            showsTheObjects(device.fastWorkload(application, "payments", null), "deploy-application@3.56.0-10");

            refused("bigip.c.argument", () -> device.as3Workload("{\"a\": hidden}", "Shop", "payments", null));
            refused("bigip.preview.path", () -> device.as3Retirement("Common", "payments", null));
            refused("bigip.preview.path", () -> device.fastRetirement("Shop", "a/b", "payments", null));
            refused("bigip.fast.invalid", () -> device.fastRender("{\"name\": \"own\"}"));
            try (var change = device.as3Retirement("Shop", "payments", "retire")) {
                assert change.requestId().equals("retire") : change.requestId();
            }
        }
        try (var adaptor = AsyncAdaptor.open(drivers)) {
            var device = adaptor.device("east-a");
            try (var change = device.fastWorkload(device.fastRender(request).get(), "payments", null)) {
                change.compare().get();
                assert change.tenantReviews().get(0).changes().size() == 1;
            }
        }

        var file = new TemporaryFile("/Common/x", "left", Optional.of("later"));
        assert file.state() == TemporaryFile.State.LEFT;
        assert file.reason().orElseThrow() == TemporaryFile.Reason.UNRECOGNISED;
        System.out.println("as3: ok");
    }
}
