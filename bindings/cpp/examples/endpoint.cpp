// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#include "cpp/bigip.hpp"

#include <iostream>

int main(int argc, char **argv) {
    try {
        const auto endpoint = bigip::parse_endpoint(
            argc > 1 ? argv[1] : "/Common/apps/[2001:db8::1%0]:any");
        if (const auto *ip = std::get_if<bigip::IPv6Address>(&endpoint.address)) {
            std::cout << "IPv6, " << ip->size() << " bytes";
        } else if (const auto *ipv4 = std::get_if<bigip::IPv4Address>(&endpoint.address)) {
            std::cout << "IPv4, " << ipv4->size() << " bytes";
        } else {
            std::cout << std::get<std::string>(endpoint.address);
        }
        if (endpoint.route_domain) std::cout << " domain=" << *endpoint.route_domain;
        if (endpoint.port) std::cout << " port=" << endpoint.port->number;
        if (endpoint.folder) std::cout << " folder=" << *endpoint.folder;
        std::cout << '\n';
    } catch (const std::invalid_argument& error) {
        std::cerr << error.what() << '\n';
        return 1;
    }
}
