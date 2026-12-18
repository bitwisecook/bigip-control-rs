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
    if (const auto *name = std::get_if<std::string>(&endpoint.address)) return *name;
    char text[INET6_ADDRSTRLEN];
    const auto *ipv4 = std::get_if<bigip::IPv4Address>(&endpoint.address);
    const auto *bytes = ipv4 ? ipv4->data() : std::get<bigip::IPv6Address>(endpoint.address).data();
    if (!inet_ntop(ipv4 ? AF_INET : AF_INET6, bytes, text, sizeof text)) {
        throw std::runtime_error("Cannot format the listener address");
    }
    return text;
}

int main(int argc, char **argv) try {
    const bool tmsh = argc == 3 && std::string_view(argv[2]) == "--tmsh";
    if (argc != 2 && !tmsh) {
        throw std::invalid_argument("usage: cpp_virtual_configuration QUALIFIED_VIRTUAL [--tmsh]");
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
    const auto session = tmsh ? bigip::ReadSession::tmsh_over_rest(settings) : bigip::ReadSession(settings);
    const auto observation = session.virtual_configuration(argv[1]);
    if (observation.state != bigip::ReadState::present || !observation.configuration || !observation.revision) {
        throw std::runtime_error("Cannot establish virtual configuration");
    }
    const auto &configuration = *observation.configuration;
    const auto &destination = configuration.destination;
    std::cout << address_text(destination) << ' '
              << (destination.route_domain ? std::to_string(*destination.route_domain) : "-") << ' '
              << (destination.port ? std::to_string(destination.port->number) : "-") << ' '
              << *observation.revision << "\npool " << configuration.pool.value_or("-") << '\n';
    for (const auto &rule : configuration.rules) std::cout << "rule " << rule << '\n';
} catch (const std::exception &error) {
    std::cerr << error.what() << '\n';
    return EXIT_FAILURE;
}
