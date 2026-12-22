// SPDX-License-Identifier: MIT

import java.nio.file.Files;
import java.nio.file.Path;
import java.util.List;
import java.util.Locale;
import io.github.bitwisecook.bigip.adaptor.FieldState;
import io.github.bitwisecook.bigip.adaptor.View;
import io.github.bitwisecook.bigip.driver.ArchiveDriver;
import io.github.bitwisecook.bigip.driver.ArchiveFormat;
import io.github.bitwisecook.bigip.errors.BigipException;
import io.github.bitwisecook.bigip.errors.NotLoadedException;
import io.github.bitwisecook.bigip.model.ltm.Virtual;
import io.github.bitwisecook.bigip.transport.Connection;

public class ArchiveTest {
    public static void main(String[] args) throws Exception {
        var format = ArchiveFormat.valueOf(args[0].toUpperCase(Locale.ROOT));
        var copy = Files.createTempFile("bigip-control-java-", ".é");
        copy.toFile().deleteOnExit();
        Files.copy(Path.of(args[1]), copy, java.nio.file.StandardCopyOption.REPLACE_EXISTING);

        View view;
        try (var adaptor = BigipConnect.open(new ArchiveDriver(Connection.file(copy)).withFormat(format))) {
            var device = adaptor.device("site");
            view = device.load(device.key(Virtual.KIND, "/Tenant/App/checkout"),
                device.key(Virtual.KIND, "/Tenant/App/without-rules"));
        } finally {
            Files.delete(copy);
        }
        // The view does not need the adaptor or the file.
        var virtuals = Virtual.allIn(view);
        assert virtuals.get("/Tenant/App/checkout").rules().orElseThrow().size() == 1;
        var omitted = virtuals.get("/Tenant/App/without-rules");
        try {
            assert omitted.rules().isEmpty() && format != ArchiveFormat.QKVIEW;
            assert omitted.fieldState("rules") == FieldState.UNSET;
        } catch (NotLoadedException unread) {
            assert format == ArchiveFormat.QKVIEW : "an " + format + " gives each field";
        }
        try {
            view.keys().clear();
            throw new AssertionError("the keys of a view were mutable");
        } catch (UnsupportedOperationException expected) {
            assert List.of(1, 2).contains(view.size());
        }

        var other = format == ArchiveFormat.SCF ? ArchiveFormat.UCS : ArchiveFormat.SCF;
        try (var adaptor = BigipConnect.open(new ArchiveDriver(Connection.file(Path.of(args[1]))).withFormat(other))) {
            adaptor.device("site").load(adaptor.device("site").key(Virtual.KIND, "/Tenant/App/checkout"));
            throw new AssertionError("another format was accepted");
        } catch (BigipException expected) {
            assert !expected.code().isEmpty();
        }
        BigipArchive.main(args);
    }
}
