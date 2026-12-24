// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Show a virtual server with its iRules, its pool and the monitors of the pool. The driver is tmsh.
//
// The program changes nothing. Set BIGIP_HOST, BIGIP_USERNAME, BIGIP_PASSWORD and BIGIP_KNOWN_HOSTS.
// To use iControl REST in place of SSH, set BIGIP_TMSH_TRANSPORT=rest.
//
//   ./tmsh /Common/checkout

#include "../connect.hpp"
#include "cpp/bigip/model/ltm.hpp"

namespace {
void print_pool(const bigip::Device &device, std::string_view name) {
    using bigip::model::ltm::MonitorTcp, bigip::model::ltm::Pool;

    // Load the pool with its members, and show each member with its address.
    const auto pool = device.load(Pool::named(name)).at<Pool>(name);
    std::cout << "pool " << name << '\n';
    for (const auto &member : pool.members()) {
        std::cout << "member " << member.name() << '\n';
        if (const auto endpoint = member.endpoint()) std::cout << "member address " << address_text(*endpoint) << '\n';
    }

    // Show how the pool uses its monitors.
    const auto rule = pool.monitor();
    const auto policy = bigip::parse_monitor_policy(rule ? rule->text() : "default");
    std::cout << "monitor policy " << mode_text(policy.mode) << '\n';
    for (const auto &path : policy.monitors) {
        // The name of a monitor does not tell its kind. This program knows that its monitors are TCP monitors.
        const auto monitor = device.load(MonitorTcp::named(path)).at<MonitorTcp>(path);
        std::cout << "monitor " << path << " tcp interval " << monitor.interval().value() << " timeout "
                  << monitor.timeout().value() << '\n';
    }
}
}

int main(int argc, char **argv) {
    return run_example([&] {
        using bigip::model::ltm::Rule, bigip::model::ltm::Virtual;
        const auto device = open_device(open_tmsh(setting("BIGIP_TMSH_TRANSPORT", "ssh")));

        // Load the virtual server by its name. The driver sends one tmsh command.
        const std::string name = argc > 1 ? argv[1] : "/Common/checkout";
        const auto server = device.load(Virtual::named(name)).at<Virtual>(name);

        // Show the destination. The library parses the text of the device.
        const auto endpoint = server.destination().value();
        const auto family = std::holds_alternative<bigip::IPv6Address>(endpoint.address) ? 6 :
            std::holds_alternative<bigip::IPv4Address>(endpoint.address) ? 4 : 0;
        std::cout << "address " << address_text(endpoint) << "\nfamily " << family << '\n';
        if (endpoint.route_domain) std::cout << "route domain " << *endpoint.route_domain << '\n';
        if (endpoint.port) std::cout << "port " << endpoint.port->number << '\n';

        // Load each iRule of the virtual server, and show its code.
        for (const auto &link : server.rules()) {
            const auto rule = device.load(Rule::named(link.name())).at<Rule>(link.name());
            std::cout << "rule " << rule.name() << '\n' << rule.definition().value() << '\n';
        }

        // A virtual server can be without a default pool. The link is then false.
        if (const auto pool = server.default_pool()) print_pool(device, pool.name());
    });
}
