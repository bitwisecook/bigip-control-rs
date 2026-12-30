// SPDX-License-Identifier: MIT

#include "cpp/bigip.hpp"

#undef NDEBUG
#include <cassert>
#include <chrono>
#include <cstdio>
#include <iostream>
#include <string_view>

using namespace bigip;
using namespace bigip::stats;

static std::array<std::uint8_t, 32> digest(const char *hex) {
    assert(std::string_view(hex).size() == 64);
    std::array<std::uint8_t, 32> result{};
    for (std::size_t i = 0; i < result.size(); ++i) {
        unsigned value = 0;
        assert(std::sscanf(hex + 2 * i, "%2x", &value) == 1);
        result[i] = static_cast<std::uint8_t>(value);
    }
    return result;
}

static std::array<TlsListenerObservation, 2> exercise(char **argv) {
    const TcpIdentity enrolled{"baseMac:02:00:00:00:00:01", "21.1.0.4", "0.0.3"};
    const auto https = transport::Connection::https(argv[5], "reader", transport::CaCertificates::file(argv[6]));
    const TcpSampler sampler(transport::Connection::shell_over_rest(https), enrolled);
    const auto insecure = transport::Connection::https(argv[5], "reader", false);
    const TcpSampler unprotected(transport::Connection::shell_over_rest(insecure), enrolled);
    auto providers = Providers::in_memory();
    providers.credentials([](std::string_view, std::string_view account) {
        assert(account == "reader");
        return SecretValue("fixture");
    });
    const TcpListenerScope local{"/Common/listener", "/Common/addr", std::nullopt};
    const TcpListenerScope floating{"/Common/listener", "/Common/addr",
        TcpOwnerScope{"/Common/floating", "/Common/local", {"/Common/local", "/Common/peer"}}};
    const std::string_view ca(argv[2]);
    TlsListenerProbe probe{argv[1], "localhost", tls::Sni::send, 7,
        {ca.begin(), ca.end()}, std::chrono::seconds(3), digest(argv[4])};
    const RequestOptions options{&providers};
    auto named = sampler.observe_tls_listener(probe, local, options);
    probe.sni = tls::Sni::omit;
    auto unnamed = sampler.observe_tls_listener(probe, floating, options);
    probe.sni = tls::Sni::send;
    const auto refuses = [&](const TcpSampler &target, const RequestOptions &request, std::string_view code) {
        try {
            static_cast<void>(target.observe_tls_listener(probe, local, request));
            assert(false && "unexpected TLS listener observation");
        } catch (const bigip::error &fault) {
            assert(fault.code_text() == code);
        }
    };
    refuses(sampler, options, "bigip.connection.evidence");
    probe.leaf_sha256.emplace().fill(0);
    refuses(sampler, options, "bigip.tls.probe-evidence");
    refuses(unprotected, options, "bigip.connection.carrier");
    Call cancelled(std::chrono::seconds(3));
    cancelled.cancel();
    refuses(sampler, {&providers, &cancelled}, "bigip.wait.cancelled");
    return {std::move(named), std::move(unnamed)};
}

int main(int argc, char **argv) {
    assert(argc == 7);
    const auto observations = exercise(argv);
    bigip_logout_all();
    assert(observations[0].handshake.sni == tls::Sni::send);
    assert(observations[1].handshake.sni == tls::Sni::omit);
    for (const auto &result : observations) {
        assert(result.handshake.endpoint == argv[1]);
        assert(result.handshake.verified_name == "localhost");
        assert(result.handshake.trust_roots_sha256 == digest(argv[3]));
        assert(!result.handshake.leaf_der.empty());
        assert(result.sample.device.member == "baseMac:02:00:00:00:00:01");
        assert(result.sample.query.client.port == result.local.port && result.sample.query.client.address == result.local.ip);
        assert(result.sample.query.listener.port == result.peer.port && result.sample.query.listener.address == result.peer.ip);
        assert(result.sample.query.client.route_domain == 7 && result.sample.query.listener.route_domain == 7);
        const auto &row = std::get<TcpConnection>(result.sample.result);
        assert(!row.translated_source && row.origin && row.origin->address == "198.51.100.20" && row.origin->port == 8443);
    }
    std::cout << "TLS listener attribution verified\n";
}
