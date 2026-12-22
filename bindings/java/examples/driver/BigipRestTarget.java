// SPDX-License-Identifier: MIT

import java.util.List;
import java.util.Map;
import io.github.bitwisecook.bigip.driver.RestDriver;

public class BigipRestTarget {
    public static void main(String[] args) {
        var pool = args.length > 0 ? args[0] : "/Common/app/pool";
        var target = RestDriver.requestTarget(
            "/mgmt/tm/ltm/pool/{resource-id}/members/{member-id}",
            List.of(pool, "/Common/2001:db8::1%7.443"),
            Map.of("name", "a & b", "$select", "fullPath,generation"));
        System.out.println(target);
    }
}
