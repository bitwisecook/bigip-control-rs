// SPDX-License-Identifier: MIT

import io.github.bitwisecook.bigip.adaptor.Adaptor;
import io.github.bitwisecook.bigip.adaptor.Value;
import io.github.bitwisecook.bigip.driver.RestDriver;
import io.github.bitwisecook.bigip.errors.InDoubtException;
import io.github.bitwisecook.bigip.transport.Connection;
import io.github.bitwisecook.bigip.transport.Exchange;
import io.github.bitwisecook.bigip.transport.FixtureDevice;
import java.io.IOException;
import java.util.List;
import java.util.Map;
import java.util.concurrent.atomic.AtomicInteger;

/** Recover an admitted run after a simulated lost reply. */
public final class BigipRecoverReply {
    private static final String POOL = "/P/checkout";
    private static final String MEMBER = "/P/web1:8443";

    public static void main(String[] args) {
        try (var fixture = FixtureDevice.pool(POOL, Map.of(MEMBER, 2L))) {
            var sends = new AtomicInteger();
            Exchange exchange = request -> {
                var response = fixture.answer(request);
                if (request.method().equals("PATCH") && request.target().contains("/mgmt/tm/transaction/")) {
                    sends.incrementAndGet();
                    throw new IOException("The fixture dropped the commit reply");
                }
                return response;
            };

            try (var adaptor = Adaptor.open(Map.of("east", new RestDriver(Connection.exchange(exchange))))) {
                var device = adaptor.device("east");
                var transaction = device.transaction();
                transaction.set(device.key("ltm/pool", POOL), List.of("members", MEMBER, "ratio"), Value.of(5));
                transaction.load();

                String runId;
                try {
                    transaction.commit();
                    throw new IllegalStateException("Expected an uncertain result");
                } catch (InDoubtException error) {
                    runId = error.run().orElseThrow();
                    System.out.println("Commit reply: " + error.delivery());
                }

                adaptor.recover();
                var run = adaptor.run(runId);
                if (!run.outcome().committed() || sends.get() != 1) {
                    throw new IllegalStateException("Expected a recovered commit and one native commit request");
                }
                System.out.println("Recovered: " + run.status().state());
                System.out.println("Commit requests: " + sends.get());
            }
        }
    }
}
