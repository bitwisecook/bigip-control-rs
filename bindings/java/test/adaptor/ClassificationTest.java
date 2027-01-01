// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import java.nio.charset.StandardCharsets;
import java.util.List;
import java.util.Map;
import java.util.Optional;
import java.util.OptionalLong;
import java.util.concurrent.atomic.AtomicInteger;
import io.github.bitwisecook.bigip.adaptor.Adaptor;
import io.github.bitwisecook.bigip.driver.InventoryRequest;
import io.github.bitwisecook.bigip.adaptor.InventoryScan;
import io.github.bitwisecook.bigip.adaptor.LoadOptions;
import io.github.bitwisecook.bigip.adaptor.ObjectClassification;
import io.github.bitwisecook.bigip.driver.RestDriver;
import io.github.bitwisecook.bigip.transport.Connection;
import io.github.bitwisecook.bigip.transport.RestResponse;

public class ClassificationTest {
    private static final String KIND = "security/log/profile";

    public static void main(String[] args) throws Exception {
        var calls = new AtomicInteger();
        var driver = new RestDriver(Connection.exchange(request -> {
            assert request.method().equals("GET") && request.body().length == 0;
            calls.incrementAndGet();
            var body = switch (request.target().split("\\?", 2)[0]) {
                case "/mgmt/tm/sys/version" -> """
                    {"entries":{"version":{"nestedStats":{"entries":{
                      "Version":{"description":"21.1.0.1"},"Build":{"description":"0.0.26"}}}}}}
                    """;
                case "/mgmt/tm/cm/device" -> """
                    {"items":[{"selfDevice":true,"machineId":"lab"}]}
                    """;
                case "/mgmt/tm/security/log/profile" -> """
                    {"kind":"tm:security:log:profile:profilecollectionstate","totalItems":3,"items":[
                        {"name":"system","partition":"Common","fullPath":"/Common/system","generation":18446744073709551615,"builtIn":"enabled"},
                        {"name":"user","partition":"Common","fullPath":"/Common/user","builtIn":"disabled"},
                        {"name":"unknown","partition":"Common","fullPath":"/Common/unknown"}
                    ]}
                    """;
                default -> throw new AssertionError(request.target());
            };
            return RestResponse.of(200, Map.of(), body.getBytes(StandardCharsets.UTF_8));
        }));
        var adaptor = Adaptor.open(Map.of("site", List.of(driver)));
        var full = adaptor.device("site").load(LoadOptions.kinds(KIND).whole(true)).observations();
        adaptor.close();
        var request = new InventoryRequest("site", KIND, "Common", List.of("built-in"), 4, 4);
        InventoryScan scan;
        try (var snapshot = driver.inventorySnapshot(List.of(request)).join()) {
            scan = snapshot.scan(new InventoryScan.Query(KIND, Optional.of("Common"), Optional.of(List.of()))).join();
        }
        var before = calls.get();
        var expected = Map.of(
            "/Common/system", new ObjectClassification.Known(ObjectClassification.Kind.SYSTEM, "built-in", "rest",
                OptionalLong.of(Long.parseUnsignedLong("18446744073709551615"))),
            "/Common/user", new ObjectClassification.Known(ObjectClassification.Kind.USER, "built-in", "rest",
                OptionalLong.empty()),
            "/Common/unknown", ObjectClassification.Unknown.INSTANCE
        );
        try (scan; var page = scan.page(4).join()) {
            assert page.rows().size() == expected.size();
            for (var row : page.rows()) {
                assert row.fields().isEmpty();
                assert row.classification().equals(expected.get(row.key().name()));
                assert row.classification().equals(full.get(row.key()).classification());
            }
        }
        assert before > 0 && calls.get() == before;
        System.out.println("Java object classification: ok");
    }
}
