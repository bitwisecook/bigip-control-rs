// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import java.util.List;
import java.util.Map;
import io.github.bitwisecook.bigip.driver.RestDriver;

/**
 * Shows the encoded target of a request for a pool member. The program does not connect to a device.
 * Use it to see how iControl REST writes a full path and an IPv6 address in a URL.
 */
public class BigipRestTarget {
    public static void main(String[] args) {
        var pool = args.length > 0 ? args[0] : "/Common/app/pool";
        // Give the route, a value for each name in braces, and the query. None of them has URL encoding.
        // The route domain has a percent sign, which the library encodes too.
        var target = RestDriver.requestTarget(
            "/mgmt/tm/ltm/pool/{resource-id}/members/{member-id}",
            List.of(pool, "/Common/2001:db8::1%7.443"),
            Map.of("name", "a & b", "$select", "fullPath,generation"));
        // The result has the path and the query. A program can send it with its own HTTP client.
        System.out.println(target);
    }
}
