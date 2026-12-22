// SPDX-License-Identifier: MIT

import java.io.BufferedReader;
import java.io.IOException;
import java.io.InputStreamReader;
import java.nio.charset.StandardCharsets;
import java.util.Arrays;
import java.util.List;
import java.util.Map;
import java.util.Optional;
import io.github.bitwisecook.bigip.adaptor.Providers;
import io.github.bitwisecook.bigip.driver.RestDriver;
import io.github.bitwisecook.bigip.driver.RestMethod;
import io.github.bitwisecook.bigip.secret.SecretValue;
import io.github.bitwisecook.bigip.transport.Connection;
import io.github.bitwisecook.bigip.transport.RestResponse;

public class RestCatalogueHttps {
    public static void main(String[] args) throws IOException {
        var authority = "127.0.0.1:" + System.getenv("BIGIP_REST_FIXTURE_PORT");
        var driver = new RestDriver(Connection.https(authority, "reader", false));
        var providers = Providers.inMemory().credentials((device, account) -> Optional.of(SecretValue.of("fixture")));
        var input = new BufferedReader(new InputStreamReader(System.in, StandardCharsets.UTF_8));
        for (String line; (line = input.readLine()) != null;) {
            var fields = Arrays.asList(line.split("\t", -1));
            var probe = fields.get(0);
            var method = RestMethod.valueOf(fields.get(1));
            var route = fields.get(2);
            var response = driver.inspect(method, route, fields.subList(3, fields.size()),
                Map.of("$select", "fullPath,generation", "name", "a & b", "probe", probe), providers);
            var headers = response.headers().stream()
                .filter(header -> header.name().equals("x-fixture")).map(RestResponse.Header::text).toList();
            var head = method == RestMethod.HEAD;
            byte[] body = head ? new byte[0] : new byte[]{' ', 0, (byte)255, '\n'};
            if (response.status() != (head ? 403 : 200) || !Arrays.equals(response.body(), body) ||
                !headers.equals(List.of("first", "second"))) {
                throw new IllegalStateException(method + " " + route + ": unexpected response");
            }
            System.out.println(probe);
        }
    }
}
