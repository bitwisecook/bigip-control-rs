// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Fields that hold nested blocks. Give it fixtures/blocks.scf.

#include "cpp/bigip.hpp"
#include "cpp/bigip/model/apm.hpp"
#include "cpp/bigip/model/ltm.hpp"
#include "cpp/bigip/model/net.hpp"

#undef NDEBUG
#include <cassert>
#include <iostream>
#include <string>
#include <vector>

namespace apm = bigip::model::apm;
namespace ltm = bigip::model::ltm;
namespace net = bigip::model::net;

static bigip::View load(const char *path) {
    bigip::ArchiveOptions options;
    options.format = "scf";
    bigip::Drivers drivers;
    drivers.add("backup", bigip::Driver::archive(bigip::transport::Connection::file(path), options));
    const auto device = bigip::Adaptor::open(drivers).device("backup");
    return device.load<ltm::ProfileHttp, net::DnsResolver, net::TunnelsTunnel, apm::PolicyPolicyItem>();
}

int main(int, char **argv) {
    using Names = std::vector<std::string>;
    // The blocks keep the view, so a temporary view is enough.
    const auto proxy = load(argv[1]).at<ltm::ProfileHttp>("/Common/proxy").explicit_proxy();
    assert(proxy && proxy->enabled() == true);
    assert(proxy->host_names() == Names({"proxy.example.com", "proxy.example.net"}));
    const auto users = proxy->tunnel_name()->used_by();
    assert(users.size() == 1 && users[0].field == "explicit-proxy.tunnel-name");
    assert(users[0].owner().is<ltm::ProfileHttp>());

    const auto view = load(argv[1]);
    // The file leaves out the block, so each of its fields is unknown.
    try {
        (void) view.at<ltm::ProfileHttp>("/Common/plain").explicit_proxy()->enabled();
        assert(false);
    } catch (const bigip::error &error) {
        assert(error.code_text() == "bigip.view.not-provided");
    }

    Names zones, servers;
    for (const auto &zone : proxy->dns_resolver()->forward_zones()) {
        zones.emplace_back(zone.name());
        for (const auto &server : zone.nameservers()) servers.emplace_back(server.name());
    }
    assert(zones == Names({"example.com", "example.net"}));
    assert(servers == Names({"192.0.2.53:53", "192.0.2.54:53", "198.51.100.53:53"}));

    const auto rules = view.at<apm::PolicyPolicyItem>("/Common/start").rules();
    Names next;
    for (const auto &rule : rules) next.emplace_back(rule.next_item()->name());
    assert(rules.size() == 2 && rules[0].caption() == "Successful");
    assert(next == Names({"/Common/allow", "/Common/deny"}));
    std::cout << "blocks: ok\n";
}
