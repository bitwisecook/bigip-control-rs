// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import io.github.bitwisecook.bigip.model.Endpoint;

public class BigipEndpoint {
    public static void main(String[] args) {
        String input = args.length == 0 ? "/Common/apps/[2001:db8::1%0]:any" : args[0];
        Endpoint endpoint = Endpoint.parse(input);
        if (endpoint.host() instanceof Endpoint.Ip ip) {
            System.out.printf("IP address, %d bytes%n", ip.address().getAddress().length);
        } else if (endpoint.host() instanceof Endpoint.Fqdn dns) {
            System.out.printf("FQDN %s%n", dns.name());
        }
        endpoint.routeDomain().ifPresent(domain -> System.out.printf("Route domain %d%n", domain));
        endpoint.port().ifPresent(port -> System.out.printf("Port %d (%s)%n", port.number(), port.spelling()));
        endpoint.folder().ifPresent(folder -> System.out.printf("Folder %s%n", folder));
    }
}
