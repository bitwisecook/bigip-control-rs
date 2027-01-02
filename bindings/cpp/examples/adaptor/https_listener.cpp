// SPDX-License-Identifier: MIT

// Create an HTTPS virtual server, change it and remove it.
//
// The program uses a simulated device, so it needs no address and no password. It changes only the
// objects that it creates.

#include "cpp/bigip.hpp"
#include "cpp/bigip/model/ltm.hpp"

#include <iostream>
#include <stdexcept>
#include <string>

namespace ltm = bigip::model::ltm;

static const std::string pool_name = "/Common/shop";
static const std::string web_server = "/Common/192.0.2.21:8080";
static const std::string tls_name = "/Common/shop-tls";
static const std::string listener_name = "/Common/shop-https";

static void check(bool accepted, const char *label) {
    if (!accepted) throw std::runtime_error(label);
}

static void create(const bigip::Device &device) {
    // Put all the objects in one transaction. The device creates all of them, or none.
    auto tx = device.transaction("shop-create");

    // The pool sends the traffic to one web server.
    auto pool = tx.add<ltm::Pool>(pool_name);
    pool.load_balancing_mode(ltm::PoolLoadBalancingMode::round_robin);
    tx.add(device.key("ltm/pool", pool_name).part("ltm/pool/members", web_server),
           {{"address", bigip::Value("192.0.2.21")}, {"ratio", bigip::Value(1)}});

    // The client SSL profile has the site name that a browser asks for.
    // It uses the certificate and key of its parent profile, which each device has.
    tx.add<ltm::ProfileClientSsl>(tls_name).server_name("shop.example.test");

    // The virtual server receives the HTTPS traffic and sends it to the pool.
    tx.add<ltm::Virtual>(listener_name)
        .destination(bigip::parse_endpoint("/Common/192.0.2.10:443"))
        .ip_protocol(ltm::VirtualIpProtocol::tcp)
        .default_pool(ltm::Pool::named(pool_name));
    // The profile is for the connections from the clients.
    tx.add(device.key("ltm/virtual", listener_name).part("ltm/virtual/profiles", tls_name),
           {{"context", bigip::Value("clientside")}});

    // Read the device, then make sure that nothing blocks the change. The preview writes nothing.
    tx.load();
    const auto preview = tx.preview();
    for (const auto &blocker : preview.blockers()) std::cerr << blocker.code_text() << ": " << blocker.message() << '\n';
    check(preview.ready(), "the change is not ready");
    // Write the change.
    check(tx.commit().committed(), "the device did not create the objects");
}

static void show(const bigip::Device &device) {
    // Read the virtual servers again, and follow their links to the pools.
    const auto view = device.load<ltm::Virtual>({"default-pool"});
    const auto listener = view.at<ltm::Virtual>(listener_name);
    // Read the client SSL profile.
    const auto profiles = device.load(ltm::ProfileClientSsl::named(tls_name));
    const auto tls = profiles.at<ltm::ProfileClientSsl>(tls_name);
    // Each line has the address, the site name, and the web server with its ratio.
    for (const auto &member : listener.default_pool()->members()) {
        std::cout << bigip::to_string(*listener.destination()) << ' ' << *tls.server_name() << " -> "
                  << member.name() << " ratio " << *member.ratio() << '\n';
    }
}

static void change(const bigip::Device &device) {
    // Change the site name of the profile and the ratio of the member, in one transaction.
    auto tx = device.transaction("shop-change");
    tx.edit<ltm::ProfileClientSsl>(tls_name).server_name("store.example.test");
    tx.edit<ltm::Pool>(pool_name).members()[web_server].ratio(3);
    check(tx.commit().committed(), "the device did not change the objects");
}

static void remove_all(const bigip::Device &device) {
    // Delete the virtual server first, because it uses the profile and the pool.
    auto tx = device.transaction("shop-remove");
    tx.remove(device.key("ltm/virtual", listener_name));
    tx.remove(device.key("ltm/profile/client-ssl", tls_name));
    tx.remove(device.key("ltm/pool", pool_name));
    check(tx.commit().committed(), "the device did not remove the objects");
}

int main() {
    try {
        // The simulated device has one pool, which belongs to another application.
        const auto simulator = bigip::FixtureDevice::pool("/Common/other", {{"/Common/web9:80", 1}});
        bigip::Drivers drivers;
        drivers.add("edge", bigip::Driver::rest(bigip::transport::Connection::fixture(simulator)));
        const auto adaptor = bigip::Adaptor::open(drivers);
        const auto device = adaptor.device("edge");
        create(device);
        show(device);
        change(device);
        show(device);
        remove_all(device);
        // Read the names again. Only the pool of the other application stays.
        std::cout << "After the removal:";
        for (const auto &name : device.names<ltm::Virtual>()) std::cout << ' ' << name.name();
        for (const auto &name : device.names<ltm::Pool>()) std::cout << ' ' << name.name();
        std::cout << '\n';
    } catch (const bigip::error &problem) {
        std::cerr << problem.code_text() << ": " << problem.message() << '\n';
        return 1;
    } catch (const std::runtime_error &problem) {
        std::cerr << problem.what() << '\n';
        return 1;
    }
}
