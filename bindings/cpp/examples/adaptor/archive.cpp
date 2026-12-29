// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Show a virtual server with its iRules, its pool and its monitors, and some BIG-IP DNS objects.
//
// The program reads an SCF, a UCS or a QKView file. It does not connect to a device.
//
//   ./archive ucs backup.ucs /Tenant/App

#include "../connect.hpp"
#include "cpp/bigip/model/gtm.hpp"
#include "cpp/bigip/model/ltm.hpp"

namespace {
namespace ltm = bigip::model::ltm;
namespace gtm = bigip::model::gtm;

// Shows the interval and the timeout of a monitor of a type. False if the monitor has another type.
template <typename Monitor>
bool print_monitor(const bigip::model::Object &object, const char *type) {
    const auto monitor = object.as<Monitor>();
    if (!monitor) return false;
    std::cout << type << ' ' << monitor->interval().value() << ' ' << monitor->timeout().value() << '\n';
    return true;
}

void print(const bigip::Device &archive_device, const std::string &folder) {
    // Load all the virtual servers, and follow the links to their pools, monitors and iRules.
    // The listener lookups use this view.
    // [cpp-archive-load]
    const auto view = archive_device.load<ltm::Virtual>({"default-pool.monitor", "rules"});
    const auto server = view.at<ltm::Virtual>(folder + "/checkout");
    // [cpp-archive-load]

    // Follow the link to the default pool. The library parses the destination.
    const auto pool = *server.default_pool();
    std::cout << to_string(server.destination().value()) << '\n' << pool.name() << '\n';

    // Show each iRule with its code. The order is the order in which the device runs them.
    for (const auto &rule : server.rules().objects()) {
        std::cout << rule.name() << '\n' << rule.definition().value() << '\n';
    }

    // Show each member of the pool with its node.
    for (const auto &member : pool.members()) std::cout << member.name() << ' ' << member.node().name() << '\n';

    // Show the rule for the monitors, and follow the link to each monitor.
    // A monitor has a class for its type, for example MonitorHttp.
    const auto rule = pool.monitor().value();
    std::cout << mode_text(bigip::parse_monitor_policy(rule.text()).mode) << '\n';
    for (const auto &monitor : rule.monitors()->objects()) {
        print_monitor<ltm::MonitorHttp>(monitor, "http") || print_monitor<ltm::MonitorTcp>(monitor, "tcp");
    }

    // Show a wide IP and each DNS pool, with the load balancing mode and the names of the entries.
    const std::string name = folder + "/checkout.example.test";
    const auto wide_ip = archive_device.load(gtm::WideipA::named(name)).at<gtm::WideipA>(name);
    std::cout << gtm::WideipA::kind << ' ' << wide_ip.pool_lb_mode().value().text();
    for (const auto &entry : wide_ip.pools()) std::cout << ' ' << entry.name();
    std::cout << '\n';
    for (const auto &dns : archive_device.load<gtm::PoolA>().all<gtm::PoolA>()) {
        std::cout << gtm::PoolA::kind << ' ' << dns.load_balancing_mode().value().text();
        for (const auto &member : dns.members()) std::cout << ' ' << member.name();
        std::cout << '\n';
    }

    // A QKView can leave data out. The field is then unread, and rules() gives an error.
    // An empty list of iRules is different: it shows that the virtual server has none.
    const auto omitted = view.at<ltm::Virtual>(folder + "/without-rules");
    const bool unset = omitted.field_state("rules") == bigip::FieldState::unset;
    std::cout << (unset ? "no rules\n" : "rules are unread\n");
}
}

int main(int argc, char **argv) {
    return run_example([&] {
        if (argc != 3 && argc != 4) throw std::invalid_argument("usage: archive scf|ucs|qkview PATH [FOLDER]");

        // Open the file as a device. The first load reads it.
        bigip::ArchiveOptions options;
        options.format = argv[1];
        print(open_device(bigip::Driver::archive(bigip::transport::Connection::file(argv[2]), options)),
              argc == 4 ? argv[3] : "/Tenant/App");
    });
}
