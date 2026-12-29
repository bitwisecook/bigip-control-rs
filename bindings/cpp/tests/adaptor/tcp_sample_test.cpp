// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#include "cpp/bigip.hpp"

#undef NDEBUG
#include <cassert>
#include <chrono>
#include <iostream>
#include <string_view>
#include <variant>

using namespace bigip;
using namespace bigip::stats;

static TcpSample exercise(const char *authority, const char *certificate) {
    const auto https = transport::Connection::https(authority, "reader", transport::CaCertificates::file(certificate));
    const TcpSampler sampler(transport::Connection::shell_over_rest(https),
                             {"baseMac:02:00:00:00:00:01", "21.1.0.4", "0.0.3"});
    auto providers = Providers::in_memory();
    providers.credentials([](std::string_view, std::string_view account) {
        assert(account == "reader");
        return SecretValue("fixture");
    });
    const TcpTuple query{{"192.0.2.1", 51000, 0}, {"192.0.2.2", 443, 0}};
    const TcpOwnerScope owner{"/Common/floating", "/Common/local", {"/Common/local", "/Common/peer"}};
    const TcpListenerScope local{"/Common/listener", "/Common/192.0.2.2", std::nullopt};
    const TcpListenerScope floating{"/Common/listener", "/Common/192.0.2.2", owner};

    const RequestOptions options{&providers};
    assert(std::holds_alternative<TcpAbsent>(sampler.exact(query, options).result));
    assert(std::get<TcpAmbiguous>(sampler.owned(query, owner, options).result).count == 2);
    auto sample = sampler.listener(query, local, options);
    const auto floating_sample = sampler.listener(query, floating, options);
    const auto &translated = std::get<TcpConnection>(floating_sample.result);
    assert(translated.translated_source && translated.translated_source->port == 62000);
    try {
        static_cast<void>(sampler.listener(query, local, options));
        assert(false && "a changed listener produced a sample");
    } catch (const bigip::error &fault) {
        assert(fault.code_text() == "bigip.preview.incomplete-baseline");
    }
    auto duplicate = owner;
    duplicate.members.push_back(owner.local);
    try {
        static_cast<void>(sampler.owned(query, duplicate, options));
        assert(false && "duplicate members were accepted");
    } catch (const bigip::error &fault) {
        assert(fault.code_text() == "bigip.c.argument");
    }
    Call cancelled(std::chrono::seconds(5));
    cancelled.cancel();
    try {
        static_cast<void>(sampler.exact(query, {&providers, &cancelled}));
        assert(false && "a cancelled call produced a sample");
    } catch (const bigip::error &fault) {
        assert(fault.code_text() == "bigip.wait.cancelled");
    }
    return sample;
}

int main(int argc, char **argv) {
    assert(argc == 3);
    const auto sample = exercise(argv[1], argv[2]);
    bigip_logout_all();
    assert(sample.device.member == "baseMac:02:00:00:00:00:01");
    assert(sample.query.client.route_domain == 0 && sample.query.listener.port == 443);
    assert(sample.observed_at.seconds > 0 && sample.observed_at.nanoseconds < 1000000000U);
    const auto &row = std::get<TcpConnection>(sample.result);
    assert(row.client_side.client.address == "192.0.2.1");
    assert(!row.translated_source);
    assert(row.origin && row.origin->address == "198.51.100.20" && row.origin->port == 8443);
    assert(!row.origin->route_domain);
    std::cout << "TCP evidence verified\n";
}
