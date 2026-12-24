// SPDX-License-Identifier: MIT

// Show the connections to a listener port, with the counters of the client side and the server side.
//
// The program reads a device with iControl REST. It changes nothing. Set BIGIP_HOST, BIGIP_USERNAME
// and BIGIP_PASSWORD.
//
//   ./sample_connections 443

#include "../connect.hpp"

#include <charconv>

// The device can leave a value out. The program then shows "-".
template<class T>
static std::string display(std::optional<T> counter) {
    return counter ? std::to_string(*counter) : "-";
}

static std::string ip_text(const bigip::ConnectionEndpoint &endpoint) {
    return std::visit([](const auto &ip) { return bigip::to_string(ip); }, endpoint.ip);
}

int main(int argc, char **argv) {
    return run_example([&] {
        if (argc != 2) throw std::invalid_argument("usage: sample-connections LISTENER_PORT");

        // Get the port from the command line.
        const std::string_view listener(argv[1]);
        std::uint16_t listener_port;
        const auto end = listener.data() + listener.size();
        const auto parsed = std::from_chars(listener.data(), end, listener_port);
        if (parsed.ec != std::errc{} || parsed.ptr != end) throw std::invalid_argument("Invalid listener port");

        // Read the connections. The sample also has the identity of the device.
        const auto providers = open_providers();
        const auto sample = open_rest().sample_connections(listener_port, {&providers});
        std::cout << sample.device.member << ' ' << sample.device.version << ' ' << sample.device.build << '\n';
        // The sample can have a warning about the table.
        if (sample.table.warning) std::cout << *sample.table.warning << '\n';

        // Show each connection: the client, the listener, the server and the counters.
        for (const auto& row : sample.table.connections) {
            std::cout << ip_text(row.client) << ' ' << display(row.client.route_domain) << ' '
                      << ip_text(row.listener) << ' ' << sample.table.listener_port << '\n';
            // A connection without a server, for example one that an iRule answers, has no origin.
            if (row.origin) {
                std::cout << ip_text(*row.origin) << ' ' << std::boolalpha << row.origin->port.has_value() << '\n';
            }
            std::cout << display(row.client_leg.bytes_received) << ' ' << display(row.origin_leg.bytes_sent)
                      << ' ' << display(row.origin_leg.packets_received) << '\n';
        }
    });
}
