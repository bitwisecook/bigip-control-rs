// SPDX-License-Identifier: MIT

#include "cpp/bigip.hpp"

#include <cstdlib>
#include <iostream>

static std::string_view required_env(const char *key) {
    const auto *value = std::getenv(key);
    if (!value || !*value) throw std::invalid_argument(key);
    return value;
}

static std::uint16_t port_option(const char *key, std::uint16_t fallback) {
    const auto *text = std::getenv(key);
    if (!text) return fallback;
    std::size_t end{};
    const auto port = std::stoi(text, &end);
    if (port < 1 || port > 65535 || text[end]) throw std::invalid_argument(key);
    return static_cast<std::uint16_t>(port);
}

static bigip::ReadSession open_session() {
    const auto host = required_env("BIGIP_HOST");
    const auto username = required_env("BIGIP_USERNAME");
    const auto password = required_env("BIGIP_PASSWORD");
    const auto *transport = std::getenv("BIGIP_TMSH_TRANSPORT");
    if (!transport || std::string_view(transport) == "ssh") {
        return bigip::ReadSession(bigip::SshOptions{
            host, username, password, required_env("BIGIP_KNOWN_HOSTS"), port_option("BIGIP_SSH_PORT", 22)
        });
    }
    if (std::string_view(transport) == "rest") {
        const auto *insecure = std::getenv("BIGIP_REST_TEST_INSECURE");
        return bigip::ReadSession::tmsh_over_rest(bigip::RestOptions{
            host, username, password, port_option("BIGIP_REST_PORT", 443),
            host == "127.0.0.1" && insecure && std::string_view(insecure) == "1"
        });
    }
    throw std::invalid_argument("BIGIP_TMSH_TRANSPORT must be ssh or rest");
}

int main(int argc, char **argv) {
    try {
        using bigip::ObjectKind;
        const auto session = open_session();
        const auto virtual_server = session.read(ObjectKind::virtual_server,
            argc > 1 ? argv[1] : "/Common/checkout", {"destination", "pool", "rule_paths"}).value().value();
        const auto destination = virtual_server.at("destination").text();
        const auto endpoint = bigip::parse_endpoint(destination);
        const auto family = std::holds_alternative<bigip::IPv6Address>(endpoint.address) ? 6 :
            std::holds_alternative<bigip::IPv4Address>(endpoint.address) ? 4 : 0;
        std::cout << "destination " << destination << '\n' << "family " << family << '\n';
        if (endpoint.route_domain) std::cout << "route domain " << *endpoint.route_domain << '\n';
        if (endpoint.port) std::cout << "port " << endpoint.port->number << '\n';
        const auto rules = virtual_server.at("rule_paths");
        for (std::size_t i = 0; i < rules.size(); ++i) {
            const auto path = rules.at(i).text();
            const auto rule = session.read(ObjectKind::rule, path, {"source"}).value().value();
            std::cout << "rule " << path << '\n' << rule.at("source").text() << '\n';
        }

        const auto pool_reference = virtual_server.at("pool");
        if (pool_reference.is_null()) return 0;
        const auto pool_path = pool_reference.text();
        const auto pool = session.read(ObjectKind::pool, pool_path,
            {"member_endpoints", "monitor_policy"}).value().value();
        std::cout << "pool " << pool_path << '\n';
        const auto members = pool.at("member_endpoints");
        for (std::size_t i = 0; i < members.size(); ++i) {
            const auto member = members.at(i);
            const auto address = member.at("endpoint");
            std::cout << "member " << member.at("name").text() << '\n';
            if (!address.is_null()) std::cout << "member endpoint " << address.text() << '\n';
        }
        const auto policy = pool.at("monitor_policy");
        const auto mode = policy.at("mode").text();
        std::cout << "monitor policy " << mode << '\n';
        if (mode == "inherit" || mode == "disabled") return 0;
        const auto monitors = policy.at("monitors");
        for (std::size_t i = 0; i < monitors.size(); ++i) {
            const auto path = monitors.at(i).text();
            const auto monitor = session.read(ObjectKind::monitor, path,
                {"type", "interval", "timeout"}).value().value();
            std::cout << "monitor " << path << ' ' << monitor.at("type").text()
                << " interval " << monitor.at("interval").number()
                << " timeout " << monitor.at("timeout").number() << '\n';
        }
    } catch (const std::exception& error) {
        std::cerr << error.what() << '\n';
        return 1;
    }
}
