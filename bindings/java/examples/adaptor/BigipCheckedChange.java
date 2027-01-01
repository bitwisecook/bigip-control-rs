// SPDX-License-Identifier: MIT

import io.github.bitwisecook.bigip.adaptor.Adaptor;
import io.github.bitwisecook.bigip.driver.RestDriver;
import io.github.bitwisecook.bigip.transport.Connection;
import io.github.bitwisecook.bigip.transport.Exchange;
import io.github.bitwisecook.bigip.transport.FixtureDevice;
import java.util.List;
import java.util.Map;
import java.util.concurrent.atomic.AtomicInteger;

/** Checks, commits and restores a single pool-member edit in a fixture. */
public final class BigipCheckedChange {
    private static final String POOL = "/P/checkout";
    private static final String FIRST = "/P/web1:8443";
    private static final String SECOND = "/P/web2:8443";

    private static void require(boolean condition, String reason) {
        if (!condition) throw new IllegalStateException(reason);
    }

    // Shows what a preview tells before a commit. The exchange refuses each write.
    private static void reviewPreview() {
        try (var fixture = FixtureDevice.pool(POOL, Map.of(FIRST, 2L, SECOND, 1L))) {
            var writes = new AtomicInteger();
            Exchange exchange = request -> {
                if (!request.method().equals("GET") && !request.method().equals("OPTIONS")) {
                    writes.incrementAndGet();
                    throw new IllegalStateException("The read-only review attempted a write");
                }
                return fixture.answer(request);
            };
            try (var adaptor = Adaptor.open(Map.of("east", new RestDriver(Connection.exchange(exchange))))) {
                var device = adaptor.device("east");
                var pool = device.key("ltm/pool", POOL);
                try (var tx = device.transaction("fixture-preview-evidence")) {
                    // Put the new ratio of the first member in the draft.
                    tx.set(pool, List.of("members", FIRST, "ratio"), 5L);
                    // The draft has no state from the device. The preview is not ready, and it
                    // names the object to read.
                    var pending = tx.preview();
                    require(!pending.ready() && pending.blockers().isEmpty()
                        && pending.json().contains("\"requirements\":[\"ltm pool " + POOL + "\"]"),
                        "Expected an unread baseline");
                    System.out.println("Before load: ready " + pending.ready() + ", blockers " + pending.blockers().size());
                    // Read the pool. The preview is now ready, and no run started.
                    tx.load();
                    var ready = tx.preview();
                    require(ready.ready() && ready.changes().size() == 1 && tx.run().isEmpty(),
                        "Expected a ready draft without admission");
                    System.out.println("After load: ready " + ready.ready());
                }
                try (var tx = device.transaction("fixture-preview-policy")) {
                    // Ask for a copy of the pool. A pool has no such choice, so the preview has a
                    // blocker.
                    tx.activation(pool, "copy");
                    tx.load();
                    var blocked = tx.preview();
                    require(!blocked.ready() && blocked.blockerCodes().equals(List.of("bigip.activation.kind"))
                        && tx.run().isEmpty(), "Expected one policy blocker before admission");
                    System.out.println("Blocked preview: " + blocked.blockers().getFirst().code());
                }
            }
            require(writes.get() == 0 && fixture.ratio(POOL, FIRST).orElseThrow() == 2,
                "The review must leave the fixture unchanged");
            System.out.println("Native writes: " + writes.get());
        }
    }

    public static void main(String[] args) {
        if (args.length == 1 && args[0].equals("--preview-decisions")) {
            reviewPreview();
            return;
        }
        // Make a pool with two members. The device is only in memory.
        try (var fixture = FixtureDevice.pool(POOL, Map.of(FIRST, 2L, SECOND, 1L));
             var adaptor = Adaptor.open(Map.of("east", new RestDriver(Connection.fixture(fixture))))) {
            var device = adaptor.device("east");
            try (var tx = device.transaction("checkout-member-ratio")) {
                // Put the new ratio in the draft, and read the present state of the pool.
                tx.set(device.key("ltm/pool", POOL), List.of("members", FIRST, "ratio"), 5L);
                tx.load();
                // The preview shows one change. The device keeps the old ratio.
                var proposal = tx.preview();
                require(proposal.ready() && proposal.changes().size() == 1, "Expected one ready change");
                require(tx.run().isEmpty() && fixture.ratio(POOL, FIRST).orElseThrow() == 2,
                    "Preview changed the fixture or admitted a run");
                System.out.println("preview: ratio 2 -> 5");

                // Commit the change, and read the state of its run from the journal.
                var outcome = tx.commit();
                var runId = tx.run().orElseThrow().id();
                var status = adaptor.run(runId).status();
                require(outcome.committed() && status.state().equals("committed")
                    && status.id().equals(runId) && fixture.ratio(POOL, FIRST).orElseThrow() == 5,
                    "Expected the original run to commit ratio 5");
                System.out.println("commit: ratio 5, run committed");

                // Revert the change. The other member keeps its ratio all the time.
                var inverse = outcome.revert();
                require(inverse.committed() && fixture.ratio(POOL, FIRST).orElseThrow() == 2
                    && fixture.ratio(POOL, SECOND).orElseThrow() == 1,
                    "Expected the inverse to restore ratio 2 and preserve the neighbour");
                System.out.println("revert: ratio 2, neighbour ratio 1");
            }
        }
    }
}
