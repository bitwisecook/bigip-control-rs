// SPDX-License-Identifier: MIT

#include "../connect.hpp"
#include "cpp/bigip/model/ltm.hpp"

int main(int argc, char **argv) {
    return run_example([&] {
        using bigip::model::ltm::Pool;
        const bool with_monitor = argc == 3 && std::string_view(argv[2]) == "--with-monitor";
        if (argc != 2 && !with_monitor) throw std::invalid_argument("usage: pool_members QUALIFIED_POOL [--with-monitor]");
        const auto device = open_device(open_rest());

        // One load reads the pool with its members.
        const auto key = device.key(Pool::kind, argv[1]);
        const auto view = device.load(key);
        const auto observed = view.at(key);
        if (observed.presence() != bigip::Presence::present || observed.at("members").state != bigip::FieldState::known) {
            throw std::runtime_error("The member list of the pool is not known");
        }
        const Pool pool(observed);
        for (const auto &[name, member] : pool.members()) {
            // Without an address, the name of the member has it.
            const auto address = member.address();
            const auto endpoint = address ? bigip::pool_member_endpoint(name, address->text)
                                          : bigip::pool_member_endpoint(name);
            if (!endpoint) {
                std::cout << name << " -\n";
                continue;
            }
            std::cout << name << ' ' << address_text(*endpoint) << ' '
                      << (endpoint->route_domain ? std::to_string(*endpoint->route_domain) : "-") << ' '
                      << (endpoint->port ? std::to_string(endpoint->port->number) : "-") << '\n';
        }
        if (!with_monitor) return;
        const auto policy = bigip::parse_monitor_policy(pool.monitor().value_or("default"));
        std::cout << "policy " << mode_text(policy.mode);
        if (policy.minimum) std::cout << ':' << *policy.minimum;
        std::cout << "\nrevision " << observed.revision().value() << '\n';
        for (const auto &monitor : policy.monitors) std::cout << "monitor " << monitor << '\n';
    });
}
