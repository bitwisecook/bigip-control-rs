// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import java.nio.charset.StandardCharsets;
import java.util.List;
import java.util.Map;
import java.util.concurrent.atomic.AtomicInteger;
import io.github.bitwisecook.bigip.adaptor.Adaptor;
import io.github.bitwisecook.bigip.adaptor.AsyncAdaptor;
import io.github.bitwisecook.bigip.adaptor.CertificateExpiryInventory;
import io.github.bitwisecook.bigip.adaptor.LoadOptions;
import io.github.bitwisecook.bigip.adaptor.View;
import io.github.bitwisecook.bigip.driver.ArchiveDriver;
import io.github.bitwisecook.bigip.driver.RestDriver;
import io.github.bitwisecook.bigip.transport.Connection;
import io.github.bitwisecook.bigip.transport.RestResponse;

public class CertificateExpiryTest {
    private static final String KIND = "sys/file/ssl-cert";

    private static RestDriver driver(AtomicInteger calls, int status, String body) {
        return new RestDriver(Connection.exchange(request -> {
            assert request.method().equals("GET") && request.body().length == 0;
            assert request.target().split("\\?", 2)[0].equals("/mgmt/tm/sys/file/ssl-cert");
            calls.incrementAndGet();
            return RestResponse.of(status, Map.of(), body.getBytes(StandardCharsets.UTF_8));
        }));
    }

    private static CertificateExpiryInventory inspect(int status, String body, boolean async) throws Exception {
        var calls = new AtomicInteger();
        var drivers = Map.of("east", List.of(driver(calls, status, body)));
        var options = LoadOptions.kinds(KIND).whole(true).partial(true);
        View view;
        if (async) {
            try (var adaptor = AsyncAdaptor.open(drivers)) {
                view = adaptor.device("east").load(options).get();
            }
        } else {
            try (var adaptor = Adaptor.open(drivers)) {
                view = adaptor.device("east").load(options);
            }
        }
        var before = calls.get();
        var report = view.certificateExpiryInventory();
        assert before > 0 && calls.get() == before;
        return report;
    }

    public static void main(String[] args) throws Exception {
        var inventory = inspect(200, """
            {"items":[
                {"name":"a.crt","partition":"Common","fullPath":"/Common/a.crt","expirationDate":-1},
                {"name":"b.crt","partition":"Common","fullPath":"/Common/b.crt","expirationDate":2147483648},
                {"name":"c.crt","partition":"Common","fullPath":"/Common/c.crt","expirationDate":"soon"},
                {"name":"d.crt","partition":"Common","fullPath":"/Common/d.crt"}
            ]}
            """, false);
        assert inventory.authority().equals("east") && inventory.complete();
        assert inventory.readAt().orElseThrow().seconds() > 0;
        assert inventory.refusal().isEmpty() && inventory.files().size() == 4;
        assert inventory.files().get(0).key().name().equals("/Common/a.crt");
        assert inventory.files().get(0).expiry().equals(
            new CertificateExpiryInventory.Expires(new CertificateExpiryInventory.Timestamp(-1, 0)));
        assert inventory.files().get(1).expiry().equals(
            new CertificateExpiryInventory.Expires(new CertificateExpiryInventory.Timestamp(2147483648L, 0)));
        assert ((CertificateExpiryInventory.Unavailable) inventory.files().get(2).expiry()).state()
            == CertificateExpiryInventory.State.INVALID;
        assert ((CertificateExpiryInventory.Unavailable) inventory.files().get(3).expiry()).state()
            == CertificateExpiryInventory.State.MISSING;
        try {
            inventory.files().clear();
            throw new AssertionError("certificate inventory file list was mutable");
        } catch (UnsupportedOperationException expected) { }

        var empty = inspect(200, "{\"items\":[]}", true);
        assert empty.complete() && empty.files().isEmpty() && empty.refusal().isEmpty();
        var refused = inspect(403, "{\"code\":403,\"message\":\"Certificate list refused\"}", true);
        assert !refused.complete() && refused.files().isEmpty();
        assert refused.refusal().orElseThrow().errorClass().equals("denied");

        var scf = "sys file ssl-cert /Common/saved.crt {\n    revision 1\n}\n";
        var archive = new ArchiveDriver(Connection.bytes("saved.scf", scf.getBytes(StandardCharsets.UTF_8)));
        try (var adaptor = Adaptor.open(Map.of("saved", List.of(archive)))) {
            var report = adaptor.device("saved").load(LoadOptions.kinds(KIND)).certificateExpiryInventory();
            var row = report.files().getFirst();
            assert row.key().name().equals("/Common/saved.crt");
            var unavailable = (CertificateExpiryInventory.Unavailable) row.expiry();
            assert unavailable.state() == CertificateExpiryInventory.State.UNREAD;
            assert unavailable.unreadReason().isPresent();
        }
        System.out.println("Java certificate expiry: ok");
    }
}
