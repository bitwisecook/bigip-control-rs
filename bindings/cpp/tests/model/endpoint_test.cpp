// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#include "../../bigip.hpp"

#include <cassert>

int main() {
    const auto ipv6 = bigip::parse_endpoint("/Common/apps/[2001:db8::1%0]:any");
    const auto bytes = std::get<bigip::IPv6Address>(ipv6.address);
    assert(bytes[0] == 0x20 && bytes[15] == 1);
    assert(ipv6.folder == "/Common/apps" && ipv6.route_domain == 0);
    assert(ipv6.port->number == 0 && ipv6.port->spelling == "any");

    const auto ipv4 = bigip::parse_endpoint("192.0.2.3%7:443");
    const bigip::IPv4Address expected{192, 0, 2, 3};
    assert(std::get<bigip::IPv4Address>(ipv4.address) == expected);
    assert(!ipv4.folder && ipv4.route_domain == 7 && ipv4.port->number == 443);

    const auto dns = bigip::parse_endpoint("origin.example.test");
    assert(std::get<std::string>(dns.address) == "origin.example.test");
    assert(!dns.folder && !dns.route_domain && !dns.port);

    for (const auto invalid : {std::string_view("[invalid]:443"), std::string_view("::1\0foo", 7)}) {
        try {
            (void)bigip::parse_endpoint(invalid);
            assert(false);
        } catch (const std::invalid_argument&) {
        }
    }

    const auto policy = bigip::parse_monitor_policy("min 1 of { /Common/tcp /P/http }");
    assert(policy.mode == bigip::MonitorMode::at_least && policy.minimum == 1U);
    assert((policy.monitors == std::vector<std::string>{"/Common/tcp", "/P/http"}));
    const auto inherited = bigip::parse_monitor_policy("default");
    assert(inherited.mode == bigip::MonitorMode::inherit && !inherited.minimum && inherited.monitors.empty());
    try {
        static_cast<void>(bigip::parse_monitor_policy(""));
        assert(false);
    } catch (const std::invalid_argument &) {
    }
    assert(bigip::pool_member_endpoint("/Common/192.0.2.10%7:443")->route_domain == 7);
    assert(!bigip::pool_member_endpoint("/Common/pending:443"));
}
