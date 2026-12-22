// SPDX-License-Identifier: MIT

import java.nio.file.Path;
import java.util.Locale;
import java.util.Map;
import io.github.bitwisecook.bigip.adaptor.Estate;
import io.github.bitwisecook.bigip.driver.ArchiveDriver;
import io.github.bitwisecook.bigip.driver.ArchiveFormat;
import io.github.bitwisecook.bigip.transport.Connection;

public class BigipEstateReaders {
    public static void main(String[] args) throws Exception {
        if (args.length != 2 && args.length != 3) {
            throw new IllegalArgumentException("usage: BigipEstateReaders MANIFEST.json SNAPSHOT.scf [AUTHORITY]");
        }
        var authority = args.length == 3 ? args[2] : "east";
        var snapshot = new ArchiveDriver(Connection.file(Path.of(args[1]))).withFormat(ArchiveFormat.SCF);
        var preview = Estate.preview(Path.of(args[0]), Map.of(authority, snapshot));
        for (var step : preview.steps()) {
            var object = step.object();
            System.out.printf("preview %s %s %s%n", step.action().name().toLowerCase(Locale.ROOT),
                object.authority(), object.name());
        }
        for (var diagnostic : preview.diagnostics()) {
            var object = diagnostic.object();
            System.out.printf("diagnostic %s %s: %s%n", object.authority(), object.name(), diagnostic.message());
        }
    }
}
