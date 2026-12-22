// SPDX-License-Identifier: MIT

#include "../connect.hpp"

#include <charconv>

template<class T>
static std::string display(std::optional<T> counter) {
    return counter ? std::to_string(*counter) : "-";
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
    return run_example([&] {
        if (argc != 2) throw std::invalid_argument("usage: sample-connections LISTENER_PORT");
        const std::string_view listener(argv[1]);
        std::uint16_t listener_port;
        const auto end = listener.data() + listener.size();
        const auto parsed = std::from_chars(listener.data(), end, listener_port);
        if (parsed.ec != std::errc{} || parsed.ptr != end) throw std::invalid_argument("Invalid listener port");
        const auto providers = open_providers();
        const auto sample = open_rest().sample_connections(listener_port, {&providers});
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
    });
}
