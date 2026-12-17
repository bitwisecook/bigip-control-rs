// SPDX-License-Identifier: MIT

import java.io.IOException;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import io.github.bitwisecook.bigip.adaptor.ReadSession;
import io.github.bitwisecook.bigip.adaptor.ReadSession.RestMethod;
import io.github.bitwisecook.bigip.transport.RestResponse;

public class BigipRest {
    record Exchange(RestMethod method, RestResponse response) {}

    private static String required(String key) {
        var value = System.getenv(key);
        if (value == null || value.isEmpty()) throw new IllegalArgumentException("Set " + key);
        return value;
    }

    static List<Exchange> read(String key) throws IOException {
        var host = required("BIGIP_HOST");
        var port = Integer.parseInt(System.getenv().getOrDefault("BIGIP_REST_PORT", "443"));
        boolean fixture = host.equals("127.0.0.1") && System.getenv("BIGIP_REST_TEST_INSECURE") != null;
        var list = "/mgmt/tm/ltm/virtual";
        var item = list + "/{resource-id}";
        var select = Map.of("$select", "name,partition,destination,pool", "$top", "10");
        var replies = new ArrayList<Exchange>();
        try (var session = ReadSession.openRest(host, required("BIGIP_USERNAME"), required("BIGIP_PASSWORD"),
                port, !fixture)) {
            for (var method : List.of(RestMethod.GET, RestMethod.HEAD, RestMethod.OPTIONS)) {
                replies.add(new Exchange(method,
                    session.inspect(method, list, List.of(), method == RestMethod.GET ? select : Map.of())));
                replies.add(new Exchange(method, session.inspect(method, item, List.of(key), Map.of())));
            }
        }
        return replies;
    }

    static void print(List<Exchange> exchanges) {
        for (var exchange : exchanges) {
            var reply = exchange.response();
            var body = reply.body();
            System.out.printf("%s %d %d%n", exchange.method(), reply.status(), body.length);
            for (var header : reply.headers()) System.out.println(header.name() + ": " + header.text());
            if (body.length > 0) {
                System.out.write(body, 0, body.length);
                System.out.println();
            }
        }
    }

    public static void main(String[] args) throws IOException {
        print(read(args.length > 0 ? args[0] : "/Common/checkout"));
    }
}
