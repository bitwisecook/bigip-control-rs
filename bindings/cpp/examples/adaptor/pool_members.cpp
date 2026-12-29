// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Show the members of a pool: the name, the address, the route domain and the port of each.
//
// The program reads a device with iControl REST. It changes nothing. Set BIGIP_HOST, BIGIP_USERNAME
// and BIGIP_PASSWORD. With --with-monitor, it also shows the monitor rule and the revision.
//
//   ./pool_members /Common/checkout --with-monitor

#include "../connect.hpp"
#include "cpp/bigip/model/ltm.hpp"

int main(int argc, char **argv) {
    return run_example([&] {
        using bigip::model::ltm::Pool;
        const bool with_monitor = argc == 3 && std::string_view(argv[2]) == "--with-monitor";
        if (argc != 2 && !with_monitor) throw std::invalid_argument("usage: pool_members QUALIFIED_POOL [--with-monitor]");
        const auto device = open_device(open_rest());

        // Load the pool. This one load reads the pool with its members.
        const auto pool = device.load(Pool::named(argv[1])).at<Pool>(argv[1]);

        // Go through the members in the order of the device.
        // The library gets the endpoint from the address of the member, or from its name.
        for (const auto &member : pool.members()) {
            const auto endpoint = member.endpoint();
            if (!endpoint) {
                // The device gives no address that the program can use, for example for a DNS name.
                std::cout << member.name() << " -\n";
                continue;
            }
            // A route domain or a port that the device does not give shows as "-".
            std::cout << member.name() << ' ' << address_text(*endpoint) << ' '
                      << (endpoint->route_domain ? std::to_string(*endpoint->route_domain) : "-") << ' '
                      << (endpoint->port ? std::to_string(endpoint->port->number) : "-") << '\n';
        }
        if (!with_monitor) return;

        // Show how the pool uses its monitors. A pool without a monitor uses the default.
        const auto rule = pool.monitor();
        const auto policy = bigip::parse_monitor_policy(rule ? rule->text() : "default");
        std::cout << "policy " << mode_text(policy.mode);
        if (policy.minimum) std::cout << ':' << *policy.minimum;

        // The revision is a number that the device increases with each change of the pool.
        std::cout << "\nrevision " << pool.observation().revision().value() << '\n';
        for (const auto &monitor : policy.monitors) std::cout << "monitor " << monitor << '\n';
    });
}
