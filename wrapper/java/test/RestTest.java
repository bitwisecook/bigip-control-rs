// SPDX-License-Identifier: MIT

import java.io.IOException;
import java.util.Arrays;

final class RestTest {
    public static void main(String[] args) throws IOException {
        var replies = BigipRest.read(args[0]);
        var response = replies.get(0).response();
        byte[] body = response.body();
        Arrays.fill(body, (byte) 0);
        if (body.length == 0 || Arrays.equals(body, response.body())) {
            throw new AssertionError("response body did not survive mutation of a copy");
        }
        var cookies = response.headers().stream().filter(entry -> entry.name().equals("set-cookie")).toList();
        if (cookies.size() != 2 || !cookies.get(0).text().equals("a=1") || !cookies.get(1).text().equals("b=2")) {
            throw new AssertionError("expected repeated headers after session close");
        }
        Arrays.fill(cookies.get(0).value(), (byte) 0);
        if (!cookies.get(0).text().equals("a=1")) {
            throw new AssertionError("header value did not survive mutation of a copy");
        }
        BigipRest.print(replies);
    }
}
