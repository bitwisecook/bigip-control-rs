// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

import io.github.bitwisecook.bigip.model.Endpoint;

/**
 * Shows the parts of an address in the syntax of BIG-IP. The program does not connect to a device, and
 * it does not use DNS.
 */
public class BigipEndpoint {
    public static void main(String[] args) {
        // The text can have a folder, an IPv4 or IPv6 address or a DNS name, a route domain and a port.
        String input = args.length == 0 ? "/Common/apps/[2001:db8::1%0]:any" : args[0];
        Endpoint endpoint = Endpoint.parse(input);
        // The host is an IP address or a DNS name, thus use a pattern for each.
        if (endpoint.host() instanceof Endpoint.Ip ip) {
            System.out.printf("IP address, %d bytes%n", ip.address().getAddress().length);
        } else if (endpoint.host() instanceof Endpoint.Fqdn dns) {
            System.out.printf("FQDN %s%n", dns.name());
        }
        // A part that the text does not have is empty. No route domain is not the same as route domain 0.
        // The port has its number and its text: "any" is port 0.
        endpoint.routeDomain().ifPresent(domain -> System.out.printf("Route domain %d%n", domain));
        endpoint.port().ifPresent(port -> System.out.printf("Port %d (%s)%n", port.number(), port.spelling()));
        endpoint.folder().ifPresent(folder -> System.out.printf("Folder %s%n", folder));
    }
}
