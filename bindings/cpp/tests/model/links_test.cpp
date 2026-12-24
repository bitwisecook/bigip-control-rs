// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// The links between the objects of a view, over fixtures/tls-path/backup.ucs.

#include "cpp/bigip.hpp"
#include "cpp/bigip/model/ltm.hpp"
#include "cpp/bigip/model/sys.hpp"

#undef NDEBUG
#include <cassert>
#include <iostream>
#include <string>
#include <utility>
#include <vector>

namespace ltm = bigip::model::ltm;
namespace sys = bigip::model::sys;

static bigip::Device backup(const char *path) {
    bigip::ArchiveOptions options;
    options.format = "ucs";
    bigip::Drivers drivers;
    drivers.add("backup", bigip::Driver::archive(bigip::transport::Connection::file(path), options));
    return bigip::Adaptor::open(drivers).device("backup");
}

template <typename Work>
static std::string code(Work work) {
    try {
        work();
    } catch (const bigip::error &error) {
        return error.code_text();
    }
    return {};
}

static std::vector<std::pair<sys::FileSslCert, sys::FileSslKey>> pairs(const ltm::Virtual &server) {
    std::vector<std::pair<sys::FileSslCert, sys::FileSslKey>> pairs;
    for (const auto &profile : server.profiles().objects<ltm::ProfileClientSsl>()) {
        for (const auto &entry : profile.cert_key_chain()) pairs.emplace_back(*entry.cert(), *entry.key());
    }
    return pairs;
}

static void a_virtual_server_leads_to_its_certificate_and_key(const bigip::View &view) {
    struct Case { const char *name, *serial; bool match; };
    for (const auto &[name, serial, match] : {Case{"/Shop/checkout", "4A0FC301", true}, {"/Shop/mismatch", "9B21", false}}) {
        const auto found = pairs(view.at<ltm::Virtual>(name));
        assert(found.size() == 1);
        const auto &[certificate, key] = found.front();
        assert(certificate.serial_number() == serial);
        assert(certificate.matches(key) == match);
        assert(*certificate.not_after() > std::chrono::system_clock::now());
    }
    const auto locked = pairs(view.at<ltm::Virtual>("/Shop/locked"));
    assert(code([&] { (void) locked.at(0).first.matches(locked.at(0).second); }) == "bigip.view.not-readable");
}

static void an_object_knows_its_users_and_its_parent(const bigip::View &view) {
    const auto server = view.at<ltm::Virtual>("/Shop/checkout");
    const auto certificate = pairs(server).at(0).first;
    const auto users = certificate.used_by();
    assert(!users.empty());
    for (const auto &user : users) assert(user.field == "cert" && user.owner().is<ltm::ProfileClientSsl>());
    assert(!server.parent());
    const auto profile = server.profiles().objects<ltm::ProfileClientSsl>().at(0);
    for (const auto &entry : profile.cert_key_chain()) assert(entry.parent()->as<ltm::ProfileClientSsl>() == profile);
    assert(server.profiles_entries().size() == server.profiles().size());
}

static void a_missing_object_differs_from_one_that_was_not_loaded(const bigip::View &view) {
    assert(code([&] { (void) view.at<ltm::Virtual>("/Shop/nothing"); }) == "bigip.view.not-found");
    assert(!view.find<ltm::Virtual>("/Shop/nothing"));
    assert(view.all<ltm::Virtual>().size() == 3 && view.all<ltm::Pool>().empty());
    assert(code([&] { (void) view.all<ltm::PoolMember>(); }) == "bigip.view.part");
}

static void a_field_that_is_not_set_is_empty(const bigip::View &view) {
    const auto server = view.at(ltm::Virtual::named("/Shop/checkout"));
    assert(!server.description() && !server.default_pool() && server.default_pool().name().empty());
    assert(server.destination()->port->number == 443);
    try {
        (void) server.default_pool()->members();
        assert(false);
    } catch (const std::bad_optional_access &) {
    }
}

static void a_link_shows_why_it_leads_nowhere(const bigip::Device &device) {
    const auto profiles = device.load<ltm::Virtual>().at<ltm::Virtual>("/Shop/checkout").profiles();
    const auto link = profiles[0];
    assert(link && !link.loaded() && link.name().front() == '/');
    assert(link.error()->code_text() == "bigip.view.not-loaded");
    assert(code([&] { (void) profiles.objects(); }) == "bigip.view.not-loaded");
}

static void an_archive_has_no_account_and_no_identity(const bigip::Device &device) {
    assert(!device.access());
    assert(!code([&] { (void) device.identity(); }).empty());
}

static void values_have_the_syntax_of_the_device() {
    for (const char *text : {"10.0.0.1:443", "/Common/10.0.0.1%5:443", "2001:db8::1.443", "::.0", "::1", "1::",
                             "2001:db8:0:1::1%2.80", "/Common/web.example.test:443"}) {
        assert(to_string(bigip::parse_endpoint(text)) == text);
    }
    assert(to_string(bigip::parse_endpoint("2001:db8:0:0:0:0:0:1.443")) == "2001:db8::1.443");
    for (const char *text : {"10.0.0.1", "10.0.0.1%5", "2001:db8::1", "::", "::1%7", "1:0:2:3:4:5:6:7", "1:0:0:2::"}) {
        assert(to_string(bigip::parse_address(text)) == text);
    }
    assert(to_string(bigip::parse_address("any%5")) == "0.0.0.0%5" && to_string(bigip::parse_address("any6")) == "::");
    const auto inside = bigip::parse_address("10.200.0.1");
    assert(bigip::parse_network("10.1.2.3%5/8").contains(inside));
    assert(!bigip::parse_network("10.0.0.0/9").contains(inside));
    assert(!bigip::parse_network("::/0").contains(inside));
    assert(bigip::parse_network("any").prefix == 0 && bigip::parse_network("::1").prefix == 128);
    for (const char *text : {"10.0.0.0/33", "10.0.0.0/", "10.0.0.0/x", "10.0.0.1:80", "web"}) {
        try {
            (void) bigip::parse_network(text);
            assert(false);
        } catch (const std::invalid_argument &) {
        }
    }
}

int main(int, char **arguments) {
    const auto device = backup(arguments[1]);
    const auto view = device.load<ltm::Virtual>({"profiles.cert-key-chain.cert", "profiles.cert-key-chain.key"});
    a_virtual_server_leads_to_its_certificate_and_key(view);
    an_object_knows_its_users_and_its_parent(view);
    a_missing_object_differs_from_one_that_was_not_loaded(view);
    a_field_that_is_not_set_is_empty(view);
    a_link_shows_why_it_leads_nowhere(device);
    an_archive_has_no_account_and_no_identity(device);
    values_have_the_syntax_of_the_device();
    std::cout << "c++ model links: ok\n";
}
