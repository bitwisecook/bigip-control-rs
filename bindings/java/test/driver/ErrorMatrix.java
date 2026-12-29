// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import io.github.bitwisecook.bigip.adaptor.Adaptor;
import io.github.bitwisecook.bigip.adaptor.Outcome;
import io.github.bitwisecook.bigip.adaptor.Value;
import io.github.bitwisecook.bigip.driver.RestDriver;
import io.github.bitwisecook.bigip.errors.BigipException;
import io.github.bitwisecook.bigip.errors.InDoubtException;
import io.github.bitwisecook.bigip.transport.Connection;
import io.github.bitwisecook.bigip.transport.Exchange;
import io.github.bitwisecook.bigip.transport.FixtureDevice;
import io.github.bitwisecook.bigip.transport.RestRequest;
import io.github.bitwisecook.bigip.transport.RestResponse;
import java.io.BufferedReader;
import java.io.IOException;
import java.io.InputStreamReader;
import java.nio.charset.StandardCharsets;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.concurrent.atomic.AtomicInteger;
import java.util.function.Supplier;
import java.util.stream.Collectors;

/** Fails one exchange of the program in each way, for bindings/tests/test_error_matrix.py. */
public final class ErrorMatrix {
    private static final String POOL = "/P/checkout";
    private static final String WEB1 = "/P/web1:8443";

    private ErrorMatrix() {}

    /** The method and a part of the path of the request that fails. */
    private record Fault(String method, String path) {}

    private static final Map<String, Fault> FAULTS = Map.of(
        "rest-transaction", new Fault("PATCH", "/mgmt/tm/transaction/"),
        "rest-read", new Fault("GET", "/mgmt/tm/ltm/pool"));

    private record Faulty(FixtureDevice lab, Fault fault, boolean apply, int status, String body, AtomicInteger sends)
            implements Exchange {
        @Override
        public RestResponse send(RestRequest request) throws IOException {
            if (!request.method().equals(fault.method) || !request.target().contains(fault.path)) return lab.answer(request);
            sends.incrementAndGet();
            if (apply) lab.answer(request);
            if (status == 0) throw new IOException("no reply");
            return RestResponse.of(status, Map.of("Content-Type", List.of("application/json")),
                body.getBytes(StandardCharsets.UTF_8));
        }
    }

    private static String result(Supplier<String> work) {
        try {
            return work.get();
        } catch (BigipException error) {
            return String.join(",", error instanceof InDoubtException ? "in-doubt" : "error", error.errorClass(),
                error.code(), error.delivery(), error.retry(), Boolean.toString(error.retryable()));
        }
    }

    private static String ended(Outcome outcome) {
        return outcome.committed() ? "committed" : "unchanged";
    }

    private static Map<String, Object> write(Adaptor adaptor, FixtureDevice lab) {
        var out = new LinkedHashMap<String, Object>();
        var device = adaptor.device("east-a");
        var tx = device.transaction();
        tx.set(device.key("ltm/pool", POOL), List.of("members", WEB1, "ratio"), Value.of(5));
        tx.load();
        out.put("result", result(() -> ended(tx.commit())));
        out.put("applied", lab.ratio(POOL, WEB1).orElseThrow() == 5);
        var run = tx.run().orElseThrow();
        out.put("state", run.status().state());
        if (out.get("state").equals("in-doubt")) {
            adaptor.recover();
            var later = adaptor.run(run.id());
            out.put("recovered", result(() -> ended(later.outcome())));
            out.put("recovered_state", later.status().state());
        }
        return out;
    }

    private static Map<String, Object> read(Adaptor adaptor) {
        var device = adaptor.device("east-a");
        var pool = device.key("ltm/pool", POOL);
        var out = new LinkedHashMap<String, Object>();
        out.put("result", result(() ->
            device.load(pool).observation(pool).orElseThrow().presence().name().toLowerCase(Locale.ROOT)));
        return out;
    }

    public static void main(String[] args) throws IOException {
        var input = new BufferedReader(new InputStreamReader(System.in, StandardCharsets.UTF_8));
        for (String line; (line = input.readLine()) != null; ) {
            var fields = line.split("\t", -1);
            var route = fields[0].substring(0, fields[0].indexOf('/'));
            try (var lab = FixtureDevice.pool(POOL, Map.of(WEB1, 2L))) {
                var exchange = new Faulty(lab, FAULTS.get(route), fields[1].equals("apply"),
                    Integer.parseInt(fields[2]), fields[3], new AtomicInteger());
                try (var adaptor = Adaptor.open(Map.of("east-a", new RestDriver(Connection.exchange(exchange))))) {
                    var out = route.equals("rest-read") ? read(adaptor) : write(adaptor, lab);
                    out.put("sends", exchange.sends);
                    System.out.println(fields[0] + out.entrySet().stream().map(entry -> "\t" + entry)
                        .collect(Collectors.joining()));
                }
            }
        }
    }
}
