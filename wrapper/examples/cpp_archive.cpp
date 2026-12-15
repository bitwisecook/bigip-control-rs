// SPDX-License-Identifier: MIT

#include "cpp/bigip.hpp"

#include <iostream>

int main(int argc, char **argv) {
    try {
        if (argc != 3) throw std::invalid_argument("usage: archive scf|ucs|qkview path");
        const std::string_view input(argv[1]);
        using bigip::ArchiveFormat;
        using bigip::ObjectKind;
        const auto format = input == "scf" ? ArchiveFormat::scf :
            input == "ucs" ? ArchiveFormat::ucs :
            input == "qkview" ? ArchiveFormat::qkview : throw std::invalid_argument("Unknown archive format");
        bigip::Archive archive(argv[2], format);
        const auto virtual_server = archive.read(ObjectKind::virtual_server, "/Tenant/App/checkout",
            {"destination", "pool", "rule_paths"}).value().value();
        if (virtual_server.keys() != std::vector<std::string>{"destination", "pool", "rule_paths"}) {
            throw std::domain_error("Unexpected virtual server fields");
        }
        const auto destination = virtual_server.at("destination").text();
        const auto endpoint = bigip::parse_endpoint(destination);
        if (!std::holds_alternative<bigip::IPv6Address>(endpoint.address) ||
            endpoint.route_domain != 0 || !endpoint.port || endpoint.port->number != 443) {
            throw std::domain_error("Unexpected native destination");
        }
        const auto pool_path = virtual_server.at("pool").text();
        const auto rule_path = virtual_server.at("rule_paths").at(0).text();
        const auto pool = archive.read(ObjectKind::pool, pool_path,
            {"members", "member_endpoints", "monitor_policy"}).value().value();
        const auto rule = archive.read(ObjectKind::rule, rule_path, {"source"}).value().value();
        const auto policy = pool.at("monitor_policy");
        const auto monitor = archive.read(ObjectKind::monitor, policy.at("monitors").at(0).text(),
            {"type", "interval", "timeout"}).value().value();
        const auto wide_ip = archive.read(ObjectKind::wide_ip, "/Tenant/App/checkout.example.test",
            {"pools", "record_type"}).value().value();
        const auto dns_pool_path = wide_ip.at("pools").at(0).text();
        const auto dns_pool = archive.read(ObjectKind::dns_pool, dns_pool_path,
            {"members", "record_type"}).value().value();
        const auto omitted = archive.read(ObjectKind::virtual_server,
            "/Tenant/App/without-rules", {"rule_paths"});
        const auto member = pool.at("member_endpoints").at(0);
        std::cout << destination << '\n' << pool_path << '\n' << rule_path << '\n'
            << rule.at("source").text() << '\n' << pool.at("members").at(0).text() << '\n'
            << member.at("name").text() << '\n' << member.at("endpoint").text() << '\n'
            << policy.at("mode").text() << '\n' << monitor.at("type").text() << '\n'
            << monitor.at("interval").number() << '\n' << monitor.at("timeout").number() << '\n'
            << dns_pool_path << '\n' << wide_ip.at("record_type").text() << '\n'
            << dns_pool.at("record_type").text() << '\n' << dns_pool.at("members").at(0).text() << '\n'
            << (omitted.value() ? "present" : "unknown") << '\n';
    } catch (const std::exception& error) {
        std::cerr << error.what() << '\n';
        return 1;
    }
}
