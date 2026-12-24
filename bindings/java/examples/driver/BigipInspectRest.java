// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import java.util.ArrayList;
import java.util.LinkedHashMap;
import io.github.bitwisecook.bigip.driver.RestMethod;

/**
 * Sends one GET, HEAD or OPTIONS request to a route of iControl REST, and shows the reply. The program
 * does not change the device. The template of the route has a name in braces for each key.
 */
public class BigipInspectRest {
    public static void main(String[] args) {
        BigipConnect.run(() -> {
            if (args.length < 2) {
                throw new IllegalArgumentException(
                    "usage: BigipInspectRest GET|HEAD|OPTIONS TEMPLATE [KEY ...] [-- NAME=VALUE ...]");
            }
            // Read the method. The library has no other methods here, thus the request cannot change the device.
            var method = RestMethod.valueOf(args[0]);
            var keys = new ArrayList<String>();
            var query = new LinkedHashMap<String, String>();
            // The arguments before "--" are the keys of the route. The arguments after it are the query.
            // Give the keys and the query without URL encoding, because the library does the encoding.
            int index = 2;
            for (; index < args.length && !args[index].equals("--"); ++index) keys.add(args[index]);
            for (++index; index < args.length; ++index) {
                var pair = args[index];
                int equals = pair.indexOf('=');
                if (equals < 1 || query.putIfAbsent(pair.substring(0, equals), pair.substring(equals + 1)) != null) {
                    throw new IllegalArgumentException("Supply each query argument once as NAME=VALUE");
                }
            }

            // Send the request. A reply with an HTTP error, for example 404, is also a reply and no exception.
            var reply = BigipConnect.rest().inspect(method, args[1], keys, query, BigipConnect.providers());
            System.out.printf("HTTP %d%n", reply.status());
            // Show the headers and the body as the device sent them. A header can have bytes that are not text.
            for (var header : reply.headers()) {
                System.out.print(header.name() + ": ");
                System.out.write(header.value());
                System.out.println();
            }
            System.out.println();
            System.out.write(reply.body());
        });
    }
}
