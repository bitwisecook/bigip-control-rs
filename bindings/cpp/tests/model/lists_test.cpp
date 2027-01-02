// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Fields that hold a list, and words that the catalogue does not have. Give it fixtures/lists.scf.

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

int main(int, char **argv) {
    using Modes = ltm::ProfileHttp2ActivationModes;
    using Mode = bigip::model::Word<Modes>;
    using Session = ltm::MessageRoutingDiameterProfileSession;
    bigip::ArchiveOptions options;
    options.format = "scf";
    bigip::Drivers drivers;
    drivers.add("backup", bigip::Driver::archive(bigip::transport::Connection::file(argv[1]), options));
    const auto device = bigip::Adaptor::open(drivers).device("backup");
    const auto view = device.load<ltm::ProfileHttp, ltm::ProfileHttp2, Session, sys::Sshd,
                                  ltm::MonitorTcp, ltm::MonitorIcmp, ltm::MonitorHttps>();

    using Words = std::vector<std::string>;
    for (const auto &[name, words] : {std::pair<const char *, Words>{"/Common/two-words", {"session", "basket"}},
                                     {"/Common/one-word", {"session"}}, {"/Common/no-word", {}}}) {
        const auto cookies = view.at<ltm::ProfileHttp>(name).encrypt_cookies();
        assert(cookies && *cookies == words);
    }
    const auto modes = view.at<ltm::ProfileHttp2>("/Common/modes").activation_modes().value();
    assert(modes.size() == 2 && modes[0] == Modes::alpn && !modes[1].known() && modes[1].text() == "h3");
    const auto applications = view.at<Session>("/Common/peer").array_acct_application_id().value();
    assert(applications.size() == 2 && std::get<std::int64_t>(applications[1]) == 4);
    const auto allow = view.all<sys::Sshd>().at(0).allow().value();
    assert(allow.size() == 3 && std::get<bigip::Network>(allow[1]).prefix == 32);
    assert(to_string(std::get<bigip::Network>(allow[1])) == "192.0.2.5");
    for (const char *text : {"10.0.0.1", "10.0.0.1/32", "10.1.2.3%5/8", "::1%2", "any", "any6%2", "::/0"}) {
        assert(to_string(bigip::parse_network(text)) == text);
    }
    assert(bigip::parse_network("10.0.0.1") != bigip::parse_network("10.0.0.1/32"));
    assert(std::get<std::string>(allow[2]) == "ALL");

    const auto own = view.at<ltm::MonitorTcp>("/Common/own-port").destination().value();
    assert((own == bigip::ProbeTarget{std::nullopt, std::uint16_t{8080}}));
    const auto six = view.at<ltm::MonitorHttps>("/Common/six").destination().value();
    assert(six.port == 443 && to_string(six.address.value()) == "2001:db8::5");
    const auto one = view.at<ltm::MonitorIcmp>("/Common/one-host").destination().value();
    assert(one.bare && !one.port && to_string(one) == "192.0.2.5");
    for (const char *text : {"*:*", "*:80", "*", "192.0.2.5%2:*", "2001:db8::5.*", "2001:db8::5"}) {
        assert(to_string(bigip::parse_probe_target(text)) == text);
    }
    for (const char *text : {"", "web", "*:http", "192.0.2.5:70000"}) {
        try {
            bigip::parse_probe_target(text);
            assert(false);
        } catch (const std::invalid_argument &) {
        }
    }

    auto tx = device.transaction("lists-1");
    tx.edit<ltm::ProfileHttp2>("/Common/modes").activation_modes({Modes::npn, Mode("h3")});
    try {
        tx.edit<ltm::Pool>("/Common/web").service_down_action(bigip::model::Word<ltm::PoolServiceDownAction>("explode"));
        assert(false);
    } catch (const bigip::invalid_error &error) {
        assert(error.message().find("explode") != std::string::npos);
    }
    std::cout << "lists: ok\n";
}
