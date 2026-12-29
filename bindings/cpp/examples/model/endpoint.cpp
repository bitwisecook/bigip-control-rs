// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Show the parts of a BIG-IP address: the IP address, the route domain, the port and the folder.
//
// The program does not use DNS, and does not connect to a device.
//
//   ./endpoint /Common/apps/192.0.2.10%5:443

#include "cpp/bigip.hpp"

#include <iostream>

int main(int argc, char **argv) {
    try {
        // Parse the text. A text that is not an address gives an error.
        const auto endpoint = bigip::parse_endpoint(
            argc > 1 ? argv[1] : "/Common/apps/[2001:db8::1%0]:any");

        // The address is an IPv6 address, an IPv4 address or a DNS name.
        if (const auto *ip = std::get_if<bigip::IPv6Address>(&endpoint.address)) {
            std::cout << "IPv6, " << ip->size() << " bytes";
        } else if (const auto *ipv4 = std::get_if<bigip::IPv4Address>(&endpoint.address)) {
            std::cout << "IPv4, " << ipv4->size() << " bytes";
        } else {
            std::cout << std::get<std::string>(endpoint.address);
        }

        // Show only the parts that the text has. The word "any" is port 0.
        if (endpoint.route_domain) std::cout << " domain=" << *endpoint.route_domain;
        if (endpoint.port) std::cout << " port=" << endpoint.port->number;
        if (endpoint.folder) std::cout << " folder=" << *endpoint.folder;
        std::cout << '\n';
    } catch (const std::invalid_argument& error) {
        std::cerr << error.what() << '\n';
        return 1;
    }
}
