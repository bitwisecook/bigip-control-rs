// SPDX-License-Identifier: MIT

import java.io.BufferedReader;
import java.io.IOException;
import java.io.InputStreamReader;
import java.nio.charset.StandardCharsets;
import java.util.Arrays;
import java.util.Map;
import io.github.bitwisecook.bigip.adaptor.ReadSession;

public class RestCatalogueFixture {
    public static void main(String[] args) throws IOException {
        var input = new BufferedReader(new InputStreamReader(System.in, StandardCharsets.UTF_8));
        for (String line; (line = input.readLine()) != null;) {
            var fields = Arrays.asList(line.split("\t", -1));
            System.out.println(ReadSession.restRequestTarget(fields.get(0), fields.subList(1, fields.size()), Map.of()));
        }
    }
}
