// SPDX-License-Identifier: MIT

#include "cpp/bigip.hpp"

#include <arpa/inet.h>
#include <charconv>
#include <cstdlib>
#include <iostream>

// This program uses older calls. They go in the next minor version: use Device::load.
#if defined(__GNUC__) || defined(__clang__)
#pragma GCC diagnostic ignored "-Wdeprecated-declarations"
#endif

static std::string_view required(const char *variable) {
    if (const auto value = std::getenv(variable)) return value;
    throw std::invalid_argument(std::string("set ") + variable);
}

static std::string address_text(const bigip::Endpoint &endpoint) {
    char text[INET6_ADDRSTRLEN];
    if (const auto *name = std::get_if<std::string>(&endpoint.address)) return *name;
    if (const auto *v4 = std::get_if<bigip::IPv4Address>(&endpoint.address)) {
        if (inet_ntop(AF_INET, v4->data(), text, sizeof(text))) return text;
    } else {
        const auto &v6 = std::get<bigip::IPv6Address>(endpoint.address);
        if (inet_ntop(AF_INET6, v6.data(), text, sizeof(text))) return text;
    }
    throw std::runtime_error("Cannot format the member IP address");
}

int main(int argc, char **argv) try {
    const bool with_monitor = argc == 3 && std::string_view(argv[2]) == "--with-monitor";
    if (argc != 2 && !with_monitor) {
        throw std::invalid_argument("usage: cpp_pool_members QUALIFIED_POOL [--with-monitor]");
    }
    const auto host = required("BIGIP_HOST");
    std::uint16_t port = 443;
    if (const char *setting = std::getenv("BIGIP_REST_PORT")) {
        const std::string_view value(setting);
        const auto result = std::from_chars(value.data(), value.data() + value.size(), port);
        if (result.ec != std::errc{} || result.ptr != value.data() + value.size() || port == 0) {
            throw std::invalid_argument("invalid BIGIP_REST_PORT");
        }
    }
    const auto *insecure = std::getenv("BIGIP_REST_TEST_INSECURE");
    const bigip::RestOptions settings{host, required("BIGIP_USERNAME"), required("BIGIP_PASSWORD"), port,
        host == "127.0.0.1" && insecure && std::string_view(insecure) == "1"};
    const bigip::ReadSession session(settings);
    const auto members = with_monitor ? session.pool_configuration(argv[1]) : session.pool_members(argv[1]);
    if (members.state != bigip::ReadState::present) throw std::runtime_error("Cannot establish pool membership");
    for (const auto &member : members.entries) {
        if (!member.endpoint) {
            std::cout << member.name << " -\n";
            continue;
        }
        const auto &endpoint = *member.endpoint;
        std::cout << member.name << ' ' << address_text(endpoint) << ' '
                  << (endpoint.route_domain ? std::to_string(*endpoint.route_domain) : "-") << ' '
                  << (endpoint.port ? std::to_string(endpoint.port->number) : "-") << '\n';
    }
    if (with_monitor) {
        const auto &policy = members.monitor_policy.value();
        switch (policy.mode) {
        case bigip::MonitorMode::inherit: std::cout << "policy inherit\n"; break;
        case bigip::MonitorMode::disabled: std::cout << "policy disabled\n"; break;
        case bigip::MonitorMode::all_of: std::cout << "policy all_of\n"; break;
        case bigip::MonitorMode::at_least: std::cout << "policy at_least:" << policy.minimum.value() << '\n'; break;
        }
        std::cout << "revision " << members.revision.value() << '\n';
        for (const auto &monitor : policy.monitors) std::cout << "monitor " << monitor << '\n';
    }
} catch (const std::exception &error) {
    std::cerr << error.what() << '\n';
    return EXIT_FAILURE;
}
