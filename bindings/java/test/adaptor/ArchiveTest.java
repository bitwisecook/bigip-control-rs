// SPDX-License-Identifier: MIT

import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.Locale;
import io.github.bitwisecook.bigip.adaptor.Archive;

public class ArchiveTest {
    public static void main(String[] args) throws IOException {
        var format = Archive.Format.valueOf(args[0].toUpperCase(Locale.ROOT));
        var scratch = Files.createTempDirectory("bigip-java-archive-");
        var copy = scratch.resolve("snapshot-\uD83C\uDF10");
        try {
            Files.copy(Path.of(args[1]), copy);
            var archive = Archive.open(copy, format);
            Archive.Observation saved;
            try (archive) {
                saved = archive.observe("ltm/virtual", "/Tenant/App/checkout", "destination");
                var absentPool = archive.observe("ltm/virtual", "/Tenant/App/without-rules", "pool");
                // A QKView can leave data out, so a missing pool is not known there.
                if (format == Archive.Format.QKVIEW) assert absentPool.value().isEmpty();
                else assert absentPool.value().orElseThrow().field("pool") == Archive.NullValue.INSTANCE;
                var missing = archive.observe("ltm/virtual", "/Tenant/App/missing", "destination");
                assert missing.value().isEmpty() && missing.revision().isEmpty();
                try {
                    archive.observe("ltm/virtual", "unqualified", "destination");
                    throw new AssertionError("Invalid archive object name accepted");
                } catch (IOException expected) {
                    assert !expected.getMessage().isBlank();
                }
            }
            archive.close();
            assert saved.revision().orElseThrow().startsWith("archive:");
            assert saved.value().orElseThrow().field("destination").text().equals("/Tenant/App/[2001:db8::10%0]:443");
            try {
                archive.observe("ltm/virtual", "/Tenant/App/checkout", "destination");
                throw new AssertionError("Closed archive accepted a read");
            } catch (IllegalStateException expected) {
                assert expected.getMessage().contains("closed");
            }
        } finally {
            Files.deleteIfExists(copy);
            Files.delete(scratch);
        }
        BigipArchive.main(args);
    }
}
