// SPDX-License-Identifier: MIT

import java.util.ArrayList;
import java.util.LinkedHashMap;
import io.github.bitwisecook.bigip.driver.RestMethod;

public class BigipInspectRest {
    public static void main(String[] args) {
        BigipConnect.run(() -> {
            if (args.length < 2) {
                throw new IllegalArgumentException(
                    "usage: BigipInspectRest GET|HEAD|OPTIONS TEMPLATE [KEY ...] [-- NAME=VALUE ...]");
            }
            var method = RestMethod.valueOf(args[0]);
            var keys = new ArrayList<String>();
            var query = new LinkedHashMap<String, String>();
            int index = 2;
            for (; index < args.length && !args[index].equals("--"); ++index) keys.add(args[index]);
            for (++index; index < args.length; ++index) {
                var pair = args[index];
                int equals = pair.indexOf('=');
                if (equals < 1 || query.putIfAbsent(pair.substring(0, equals), pair.substring(equals + 1)) != null) {
                    throw new IllegalArgumentException("Supply each query argument once as NAME=VALUE");
                }
            }

            var reply = BigipConnect.rest().inspect(method, args[1], keys, query, BigipConnect.providers());
            System.out.printf("HTTP %d%n", reply.status());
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
