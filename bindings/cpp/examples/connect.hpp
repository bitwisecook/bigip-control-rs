// SPDX-License-Identifier: MIT

#pragma once

// Opens a driver for the device in the environment. The other examples use these functions.
// Set BIGIP_HOST, BIGIP_USERNAME and BIGIP_PASSWORD.

#include "cpp/bigip.hpp"

#include <cstdlib>
#include <iostream>

// A value of the environment. Without a fallback, a missing value stops the program.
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

// An HTTPS connection. It verifies the certificate of the device. Only the test device on this computer
// can be without a certificate that the program can verify.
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

// A driver for iControl REST.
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

// The IP address or the DNS name of an endpoint, without its port.
inline std::string address_text(const bigip::Endpoint &endpoint) {
    if (const auto *name = std::get_if<std::string>(&endpoint.address)) return *name;
    if (const auto *ipv4 = std::get_if<bigip::IPv4Address>(&endpoint.address)) return bigip::to_string(*ipv4);
    return bigip::to_string(std::get<bigip::IPv6Address>(endpoint.address));
}

// The name of the way in which a pool uses its monitors.
inline const char *mode_text(bigip::MonitorMode mode) {
    switch (mode) {
    case bigip::MonitorMode::inherit: return "inherit";
    case bigip::MonitorMode::disabled: return "disabled";
    case bigip::MonitorMode::all_of: return "all_of";
    case bigip::MonitorMode::at_least: return "at_least";
    }
    return "";
}

// Runs an example. An error of the library has a code, for example "bigip.view.not-found".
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
