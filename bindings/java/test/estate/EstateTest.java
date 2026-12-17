// SPDX-License-Identifier: MIT

import java.nio.charset.StandardCharsets;
import java.nio.file.Path;
import java.util.Map;
import io.github.bitwisecook.bigip.adaptor.Archive;
import io.github.bitwisecook.bigip.adaptor.Estate;
import io.github.bitwisecook.bigip.model.ObjectKind;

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
        assert publication.kind() == ObjectKind.WIDE_IP;
        assert publication.path().orElseThrow().name().equals("checkout.example.net");
        assert result.observations().stream().allMatch(item -> item.revision().isPresent() &&
            item.owner().orElseThrow().equals("checkout") && item.restorable());
        try {
            result.writes().clear();
            throw new AssertionError("write receipts were mutable");
        } catch (UnsupportedOperationException expected) {
            assert result.writes().size() == 6;
        }
        var closed = Archive.open(path.resolveSibling("checkout.scf"), Archive.Format.SCF);
        closed.close();
        try {
            Estate.preview(new byte[0], Map.of("east", closed));
            throw new AssertionError("closed estate reader was accepted");
        } catch (IllegalStateException expected) {
            assert expected.getMessage().equals("Estate reader is closed");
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
