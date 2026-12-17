// SPDX-License-Identifier: MIT

import java.io.IOException;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import io.github.bitwisecook.bigip.adaptor.ReadSession;
import io.github.bitwisecook.bigip.adaptor.ReadSession.RestMethod;

public class BigipInspectRest {
    private static String required(String key) {
        var value = System.getenv(key);
        if (value == null || value.isEmpty()) throw new IllegalArgumentException("Set " + key);
        return value;
    }

    public static void main(String[] args) throws IOException {
        if (args.length < 2) {
            throw new IllegalArgumentException("usage: BigipInspectRest GET|HEAD|OPTIONS TEMPLATE [KEY ...] [-- NAME=VALUE ...]");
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

        var host = required("BIGIP_HOST");
        int port = Integer.parseInt(System.getenv().getOrDefault("BIGIP_REST_PORT", "443"));
        boolean verify = !(host.equals("127.0.0.1") && "1".equals(System.getenv("BIGIP_REST_TEST_INSECURE")));
        try (var session = ReadSession.openRest(host, required("BIGIP_USERNAME"), required("BIGIP_PASSWORD"), port, verify)) {
            var reply = session.inspect(method, args[1], keys, query);
            System.out.printf("HTTP %d%n", reply.status());
            for (var header : reply.headers()) {
                System.out.print(header.name() + ": ");
                System.out.write(header.value());
                System.out.println();
            }
            System.out.println();
            System.out.write(reply.body());
        }
    }
}
