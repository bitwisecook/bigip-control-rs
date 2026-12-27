// SPDX-License-Identifier: MIT

import io.github.bitwisecook.bigip.adaptor.Adaptor;
import io.github.bitwisecook.bigip.driver.RestDriver;
import io.github.bitwisecook.bigip.transport.Connection;
import io.github.bitwisecook.bigip.transport.FixtureDevice;
import java.util.List;
import java.util.Map;

/** Checks, commits and restores a single pool-member edit in a fixture. */
public final class BigipCheckedChange {
    private static final String POOL = "/P/checkout";
    private static final String FIRST = "/P/web1:8443";
    private static final String SECOND = "/P/web2:8443";

    private static void require(boolean condition, String reason) {
        if (!condition) throw new IllegalStateException(reason);
    }

    public static void main(String[] args) {
        try (var fixture = FixtureDevice.pool(POOL, Map.of(FIRST, 2L, SECOND, 1L));
             var adaptor = Adaptor.open(Map.of("east", new RestDriver(Connection.fixture(fixture))))) {
            var device = adaptor.device("east");
            try (var tx = device.transaction("checkout-member-ratio")) {
                tx.set(device.key("ltm/pool", POOL), List.of("members", FIRST, "ratio"), 5L);
                tx.load();
                var proposal = tx.preview();
                require(proposal.ready() && proposal.changes().size() == 1, "Expected one ready change");
                require(tx.run().isEmpty() && fixture.ratio(POOL, FIRST).orElseThrow() == 2,
                    "Preview changed the fixture or admitted a run");
                System.out.println("preview: ratio 2 -> 5");

                var outcome = tx.commit();
                var runId = tx.run().orElseThrow().id();
                var status = adaptor.run(runId).status();
                require(outcome.committed() && status.state().equals("committed")
                    && status.id().equals(runId) && fixture.ratio(POOL, FIRST).orElseThrow() == 5,
                    "Expected the original run to commit ratio 5");
                System.out.println("commit: ratio 5, run committed");

                var inverse = outcome.revert();
                require(inverse.committed() && fixture.ratio(POOL, FIRST).orElseThrow() == 2
                    && fixture.ratio(POOL, SECOND).orElseThrow() == 1,
                    "Expected the inverse to restore ratio 2 and preserve the neighbour");
                System.out.println("revert: ratio 2, neighbour ratio 1");
            }
        }
    }
}
