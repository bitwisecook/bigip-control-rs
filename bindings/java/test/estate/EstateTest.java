// SPDX-License-Identifier: MIT

import java.nio.charset.StandardCharsets;
import java.nio.file.Path;
import java.util.Map;
import io.github.bitwisecook.bigip.adaptor.Estate;
import io.github.bitwisecook.bigip.adaptor.Providers;
import io.github.bitwisecook.bigip.driver.ArchiveDriver;
import io.github.bitwisecook.bigip.errors.InvalidException;
import io.github.bitwisecook.bigip.transport.Connection;

public class EstateTest {
    public static void main(String[] args) throws Exception {
        var path = Path.of(args[0]);
        assert Estate.preflight(path).ready();
        var result = Estate.rehearse(path);
        assert result.mode() == Estate.Mode.COMPLETE;
        assert result.failure().isEmpty();
        assert result.pending().isEmpty();
        var writes = result.writes();
        var publication = writes.get(writes.size() - 1).object();
        assert publication.kind().equals("gtm/wideip/a");
        assert publication.path().orElseThrow().name().equals("checkout.example.net");
        assert result.observations().stream().allMatch(item -> item.revision().isPresent() &&
            item.owner().orElseThrow().equals("checkout") && item.restorable());
        try {
            result.writes().clear();
            throw new AssertionError("write receipts were mutable");
        } catch (UnsupportedOperationException expected) {
            assert result.writes().size() == 6;
        }
        var east = new ArchiveDriver(Connection.file(path.resolveSibling("checkout.scf")));
        try {
            Estate.preview(new byte[0], Map.of("east", east), Providers.inMemory());
            throw new AssertionError("invalid manifest was accepted");
        } catch (InvalidException expected) {
            assert !expected.getMessage().isEmpty();
        }
        for (byte[] invalid : new byte[][] {new byte[0], "{}".getBytes(StandardCharsets.UTF_8)}) {
            try {
                Estate.rehearse(invalid);
                throw new AssertionError("invalid fixture was accepted");
            } catch (IllegalArgumentException expected) {
                assert !expected.getMessage().isEmpty();
            }
        }
    }
}
