// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Show the destination, the default pool and the iRules of a virtual server.
//
// The program reads a device with iControl REST, or with tmsh through the same HTTPS account. It
// changes nothing. Set BIGIP_HOST, BIGIP_USERNAME and BIGIP_PASSWORD.
//
//   ./virtual_configuration /Common/frontend --tmsh

#include "../connect.hpp"
#include "cpp/bigip/model/ltm.hpp"

int main(int argc, char **argv) {
    return run_example([&] {
        using bigip::model::ltm::Virtual;
        const bool tmsh = argc == 3 && std::string_view(argv[2]) == "--tmsh";
        if (argc != 2 && !tmsh) throw std::invalid_argument("usage: virtual_configuration QUALIFIED_VIRTUAL [--tmsh]");

        // Select the driver. The steps after this one are the same for each driver.
        const auto device = open_device(tmsh ? open_tmsh("rest") : open_rest());

        // Load only the virtual server. The load does not follow the links to the pool and the iRules.
        const auto server = device.load(Virtual::named(argv[1])).at<Virtual>(argv[1]);

        // The library parses the destination into an address, a route domain and a port.
        const auto rules = server.rules();
        const auto destination = server.destination().value();
        const auto revision = server.observation().revision();
        std::cout << address_text(destination) << ' '
                  << (destination.route_domain ? std::to_string(*destination.route_domain) : "-") << ' '
                  << (destination.port ? std::to_string(destination.port->number) : "-") << ' '
                  << (revision ? std::to_string(*revision) : "-") << '\n';

        // A link has the name of its object, also if the view does not have the object.
        const auto pool = server.default_pool();
        std::cout << "pool " << (pool ? pool.name() : "-") << '\n';
        for (const auto &rule : rules) std::cout << "rule " << rule.name() << '\n';
    });
}
