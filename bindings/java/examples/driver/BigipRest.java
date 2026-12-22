// SPDX-License-Identifier: MIT

import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import io.github.bitwisecook.bigip.driver.RestMethod;
import io.github.bitwisecook.bigip.transport.RestResponse;

public class BigipRest {
    record Exchange(RestMethod method, RestResponse response) {}

    static List<Exchange> read(String key) {
        var list = "/mgmt/tm/ltm/virtual";
        var item = list + "/{resource-id}";
        var select = Map.of("$select", "name,partition,destination,pool", "$top", "10");
        var driver = BigipConnect.rest();
        var providers = BigipConnect.providers();
        var replies = new ArrayList<Exchange>();
        for (var method : RestMethod.values()) {
            var query = method == RestMethod.GET ? select : Map.<String, String>of();
            replies.add(new Exchange(method, driver.inspect(method, list, List.of(), query, providers)));
            replies.add(new Exchange(method, driver.inspect(method, item, List.of(key), Map.of(), providers)));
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

    public static void main(String[] args) {
        BigipConnect.run(() -> print(read(args.length > 0 ? args[0] : "/Common/checkout")));
    }
}
