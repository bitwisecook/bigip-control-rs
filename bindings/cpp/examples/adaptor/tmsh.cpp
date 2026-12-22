// SPDX-License-Identifier: MIT

// Reads a virtual server and each object that it uses with tmsh, over SSH or the REST utility.

#include "../connect.hpp"
#include "cpp/bigip/model/ltm.hpp"

namespace {
void print_pool(const bigip::Device &device, const std::string &name) {
    using bigip::model::ltm::MonitorTcp, bigip::model::ltm::Pool;
    const auto key = device.key(Pool::kind, name);
    const auto view = device.load(key);
    const Pool pool(view.at(key));
    std::cout << "pool " << name << '\n';
    for (const auto &[member_name, member] : pool.members()) {
        std::cout << "member " << member_name << '\n';
        const auto address = member.address();
        const auto endpoint = address ? bigip::pool_member_endpoint(member_name, address->text)
                                      : bigip::pool_member_endpoint(member_name);
        if (endpoint) {
            std::cout << "member address " << address_text(*endpoint) << '\n';
        }
    }
    const auto policy = bigip::parse_monitor_policy(pool.monitor().value_or("default"));
    std::cout << "monitor policy " << mode_text(policy.mode) << '\n';
    for (const auto &path : policy.monitors) {
        // This program knows that its monitors are TCP monitors. A monitor name does not tell its kind.
        const auto monitor_key = device.key(MonitorTcp::kind, path);
        const auto monitors = device.load(monitor_key);
        const MonitorTcp monitor(monitors.at(monitor_key));
        std::cout << "monitor " << path << " tcp interval " << monitor.interval().value() << " timeout "
                  << monitor.timeout().value() << '\n';
    }
}
}

int main(int argc, char **argv) {
    return run_example([&] {
        using bigip::model::ltm::Rule, bigip::model::ltm::Virtual;
        const auto device = open_device(open_tmsh(setting("BIGIP_TMSH_TRANSPORT", "ssh")));
        const auto key = device.key(Virtual::kind, argc > 1 ? argv[1] : "/Common/checkout");
        const auto view = device.load(key);
        const Virtual server(view.at(key));
        const auto endpoint = bigip::parse_endpoint(server.destination().value().text);
        const auto family = std::holds_alternative<bigip::IPv6Address>(endpoint.address) ? 6 :
            std::holds_alternative<bigip::IPv4Address>(endpoint.address) ? 4 : 0;
        std::cout << "address " << address_text(endpoint) << "\nfamily " << family << '\n';
        if (endpoint.route_domain) std::cout << "route domain " << *endpoint.route_domain << '\n';
        if (endpoint.port) std::cout << "port " << endpoint.port->number << '\n';
        const auto names = server.rules();
        if (names) for (const auto &name : *names) {
            const auto rule_key = device.key(Rule::kind, name);
            const auto rules = device.load(rule_key);
            const auto code = rules.at(rule_key).at("code");
            std::cout << "rule " << name << '\n' << *code.value.get_if<std::string>() << '\n';
        }
        if (const auto pool = server.default_pool()) print_pool(device, *pool);
    });
}
