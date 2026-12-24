// SPDX-License-Identifier: MIT

#pragma once

// Opens a driver for the device in the environment.

#include "cpp/bigip.hpp"

#include <arpa/inet.h>

#include <cstdlib>
#include <iostream>

inline std::string setting(const char *name, const char *fallback = nullptr) {
    const auto *value = std::getenv(name);
    if (value && *value) return value;
    if (!fallback) throw std::invalid_argument(std::string("Set ") + name);
    return fallback;
}

// The authority of BIGIP_HOST: a port follows the host, and an IPv6 address has brackets.
inline std::string authority(const std::string &port) {
    const auto host = setting("BIGIP_HOST");
    const bool bare = host.front() != '[' && host.find(':') != std::string::npos;
    return (bare ? "[" + host + "]" : host) + ":" + port;
}

inline bigip::transport::Connection open_https() {
    const bool fixture = setting("BIGIP_HOST") == "127.0.0.1" && setting("BIGIP_REST_TEST_INSECURE", "0") == "1";
    const auto host = authority(setting("BIGIP_REST_PORT", "443"));
    // The certificate authority of your company or lab, if it is not a public one.
    if (const auto *ca = std::getenv("BIGIP_CA_FILE")) {
        return bigip::transport::Connection::https(host, setting("BIGIP_USERNAME"),
                                                   bigip::transport::CaCertificates::file(ca));
    }
    return bigip::transport::Connection::https(host, setting("BIGIP_USERNAME"), !fixture);
}

inline bigip::Driver open_rest() { return bigip::Driver::rest(open_https()); }

// tmsh over "ssh", or over "rest": the shell of iControl REST.
inline bigip::Driver open_tmsh(const std::string &transport) {
    using bigip::transport::Connection;
    if (transport == "ssh") {
        return bigip::Driver::tmsh(Connection::ssh(authority(setting("BIGIP_SSH_PORT", "22")), setting("BIGIP_USERNAME"),
                                                   setting("BIGIP_KNOWN_HOSTS")));
    }
    if (transport == "rest") return bigip::Driver::tmsh(Connection::shell_over_rest(open_https()));
    throw std::invalid_argument("BIGIP_TMSH_TRANSPORT must be ssh or rest");
}

// The library asks for the password at each login.
inline bigip::Providers open_providers() {
    auto providers = bigip::Providers::in_memory();
    providers.credentials([](std::string_view, std::string_view) { return bigip::SecretValue(setting("BIGIP_PASSWORD")); });
    return providers;
}

// The device of one driver. It keeps what it needs of the adaptor.
inline bigip::Device open_device(const bigip::Driver &driver) {
    bigip::Drivers drivers;
    drivers.add("site", driver);
    return bigip::Adaptor::open(drivers, open_providers()).device("site");
}

inline std::string address_text(const bigip::Endpoint &endpoint) {
    if (const auto *name = std::get_if<std::string>(&endpoint.address)) return *name;
    char text[INET6_ADDRSTRLEN];
    const auto *ipv4 = std::get_if<bigip::IPv4Address>(&endpoint.address);
    const auto *bytes = ipv4 ? ipv4->data() : std::get<bigip::IPv6Address>(endpoint.address).data();
    if (!inet_ntop(ipv4 ? AF_INET : AF_INET6, bytes, text, sizeof text)) throw std::runtime_error("Cannot format an address");
    return text;
}

inline const char *mode_text(bigip::MonitorMode mode) {
    switch (mode) {
    case bigip::MonitorMode::inherit: return "inherit";
    case bigip::MonitorMode::disabled: return "disabled";
    case bigip::MonitorMode::all_of: return "all_of";
    case bigip::MonitorMode::at_least: return "at_least";
    }
    return "";
}

template <typename Main>
int run_example(Main main) {
    try {
        main();
        return EXIT_SUCCESS;
    } catch (const bigip::error &error) {
        std::cerr << error.code_text() << ": " << error.message() << '\n';
    } catch (const std::exception &error) {
        std::cerr << error.what() << '\n';
    }
    return EXIT_FAILURE;
}
