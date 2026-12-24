// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import io.github.bitwisecook.bigip.driver.RestMethod;
import io.github.bitwisecook.bigip.transport.RestResponse;

/**
 * Sends GET, HEAD and OPTIONS to the virtual servers of a device, and shows the replies. The program
 * does not change the device. Set BIGIP_HOST, BIGIP_USERNAME and BIGIP_PASSWORD.
 */
public class BigipRest {
    /** A method and its reply. */
    record Exchange(RestMethod method, RestResponse response) {}

    static List<Exchange> read(String key) {
        // These are the routes of the full list, and of one virtual server. The library puts the key into
        // the braces with the encoding of iControl REST.
        var list = "/mgmt/tm/ltm/virtual";
        var item = list + "/{resource-id}";
        // Read only some fields of the first ten virtual servers. A device can have thousands.
        var select = Map.of("$select", "name,partition,destination,pool", "$top", "10");
        var driver = BigipConnect.rest();
        var providers = BigipConnect.providers();
        var replies = new ArrayList<Exchange>();
        for (var method : RestMethod.values()) {
            // Only GET uses the query. HEAD gives only the headers, and OPTIONS gives the permitted methods.
            var query = method == RestMethod.GET ? select : Map.<String, String>of();
            replies.add(new Exchange(method, driver.inspect(method, list, List.of(), query, providers)));
            replies.add(new Exchange(method, driver.inspect(method, item, List.of(key), Map.of(), providers)));
        }
        return replies;
    }

    static void print(List<Exchange> exchanges) {
        for (var exchange : exchanges) {
            // Show the method, the HTTP status and the number of bytes, and then the full reply.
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
