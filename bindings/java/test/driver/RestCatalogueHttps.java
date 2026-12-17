// SPDX-License-Identifier: MIT

import java.io.BufferedReader;
import java.io.IOException;
import java.io.InputStreamReader;
import java.nio.charset.StandardCharsets;
import java.util.Arrays;
import java.util.List;
import java.util.Map;
import io.github.bitwisecook.bigip.adaptor.ReadSession;
import io.github.bitwisecook.bigip.transport.RestResponse;

public class RestCatalogueHttps {
    public static void main(String[] args) throws IOException {
        int port = Integer.parseInt(System.getenv("BIGIP_REST_FIXTURE_PORT"));
        try (var session = ReadSession.openRest("127.0.0.1", "reader", "fixture", port, false)) {
            var input = new BufferedReader(new InputStreamReader(System.in, StandardCharsets.UTF_8));
            for (String line; (line = input.readLine()) != null;) {
                var fields = Arrays.asList(line.split("\t", -1));
                var probe = fields.get(0);
                var method = ReadSession.RestMethod.valueOf(fields.get(1));
                var route = fields.get(2);
                var response = session.inspect(method, route, fields.subList(3, fields.size()),
                    Map.of("$select", "fullPath,generation", "name", "a & b", "probe", probe));
                var headers = response.headers().stream()
                    .filter(header -> header.name().equals("x-fixture")).map(RestResponse.Header::text).toList();
                var head = method == ReadSession.RestMethod.HEAD;
                byte[] body = head ? new byte[0] : new byte[]{' ', 0, (byte)255, '\n'};
                if (response.status() != (head ? 403 : 200) || !Arrays.equals(response.body(), body) ||
                    !headers.equals(List.of("first", "second"))) {
                    throw new IllegalStateException(method + " " + route + ": unexpected response");
                }
                System.out.println(probe);
            }
        }
    }
}
