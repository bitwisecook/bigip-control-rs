// SPDX-License-Identifier: MIT

#include "cpp/bigip.hpp"

#include <arpa/inet.h>
#include <charconv>
#include <cstdlib>
#include <iostream>

static std::string_view required(const char *variable) {
    if (const auto value = std::getenv(variable)) return value;
    throw std::invalid_argument(std::string("set ") + variable);
}

template<class T>
static std::string display(std::optional<T> counter) {
    return counter ? std::to_string(*counter) : "-";
}

static std::string_view failure(bigip_read_status status) {
    switch (status) {
    case BIGIP_READ_DENIED: return "denied";
    case BIGIP_READ_UNAUTHENTICATED: return "unauthenticated";
    case BIGIP_READ_WRONG_DEVICE: return "wrong_device";
    default: return "driver_error";
    }
}

static std::string ip_text(const bigip::ConnectionEndpoint &endpoint) {
    return std::visit([](const auto &ip) -> std::string {
        char text[INET6_ADDRSTRLEN];
        if (!inet_ntop(ip.size() == 4 ? AF_INET : AF_INET6, ip.data(), text, sizeof(text))) {
            throw std::runtime_error("Cannot format connection address");
        }
        return text;
    }, endpoint.ip);
}

int main(int argc, char **argv) {
    try {
        if (argc != 2) throw std::invalid_argument("usage: sample-connections LISTENER_PORT");
        const auto host = required("BIGIP_HOST");
        std::uint16_t port = 443;
        if (const auto setting = std::getenv("BIGIP_REST_PORT")) {
            const std::string_view text(setting);
            const auto end = text.data() + text.size();
            const auto parsed = std::from_chars(text.data(), end, port);
            if (parsed.ec != std::errc{} || parsed.ptr != end || port == 0) {
                throw std::invalid_argument("invalid BIGIP_REST_PORT");
            }
        }
        const auto insecure = std::getenv("BIGIP_REST_TEST_INSECURE");
        const bigip::RestOptions options{host, required("BIGIP_USERNAME"), required("BIGIP_PASSWORD"), port,
            host == "127.0.0.1" && insecure && std::string_view(insecure) == "1"};
        const std::string_view listener(argv[1]);
        std::uint16_t listener_port;
        const auto end = listener.data() + listener.size();
        const auto parsed = std::from_chars(listener.data(), end, listener_port);
        if (parsed.ec != std::errc{} || parsed.ptr != end) throw std::invalid_argument("Invalid listener port");
        const auto sample = bigip::ReadSession(options).sample_connections(listener_port);
        std::cout << sample.device.member << ' ' << sample.device.version << ' ' << sample.device.build << '\n';
        if (sample.table.warning) std::cout << *sample.table.warning << '\n';
        for (const auto& row : sample.table.connections) {
            std::cout << ip_text(row.client) << ' ' << display(row.client.route_domain) << ' '
                      << ip_text(row.listener) << ' ' << sample.table.listener_port << '\n';
            if (row.origin) {
                std::cout << ip_text(*row.origin) << ' ' << std::boolalpha << row.origin->port.has_value() << '\n';
            }
            std::cout << display(row.client_leg.bytes_received) << ' ' << display(row.origin_leg.bytes_sent)
                      << ' ' << display(row.origin_leg.packets_received) << '\n';
        }
    } catch (const bigip::ConnectionReadError& error) {
        std::cerr << failure(error.code()) << ": " << error.what() << '\n';
        return 1;
    } catch (const std::exception& error) {
        std::cerr << error.what() << '\n';
        return 1;
    }
}
