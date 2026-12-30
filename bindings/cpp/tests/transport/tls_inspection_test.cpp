// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#include "cpp/bigip.hpp"

#undef NDEBUG
#include <array>
#include <cassert>
#include <chrono>
#include <iostream>
#include <optional>
#include <stdexcept>
#include <string>
#include <thread>

using namespace std::chrono_literals;
using namespace bigip;

template<class Try>
static void refused(const char *code, Try &&work) {
    try {
        work();
        assert(false && "unexpected successful TLS operation");
    } catch (const bigip::error &error) {
        assert(error.code_text() == code);
    }
}

struct Rejected : std::runtime_error {
    Rejected() : std::runtime_error("inspection refused by test") {}
};

int main(int argc, char **argv) {
    assert(argc == 6);
    const auto https = transport::Connection::https(argv[4], "reader", transport::CaCertificates::file(argv[5]));
    const stats::TcpSampler sampler(transport::Connection::shell_over_rest(https),
                                   {"baseMac:02:00:00:00:00:01", "21.1.0.4", "0.0.3"});
    auto providers = Providers::in_memory();
    providers.credentials([](std::string_view, std::string_view account) {
        assert(account == "reader");
        return SecretValue("fixture");
    });

    std::optional<tls::LiveConnection> retained;
    const auto [evidence, sample] = tls::with_verified_connection(
        argv[1], "localhost", tls::Sni::send, argv[2], 5s, [&](const tls::LiveConnection &live) {
            assert(live.local.ip == "127.0.0.1" && live.peer.ip == "127.0.0.1");
            assert(live.local.port && live.peer.port && !live.local.scope_id && !live.peer.scope_id);
            assert(!live.observation.leaf_der.empty());
            retained.emplace(live);
            std::thread another([&] { refused("bigip.c.argument", [&] { live.remaining(); }); });
            another.join();

            const auto inner = tls::with_verified_connection(
                argv[1], "localhost", tls::Sni::omit, argv[2], 1s, [&](const tls::LiveConnection &nested) {
                    assert(nested.observation.sni == tls::Sni::omit);
                    refused("bigip.c.argument", [&] { live.remaining(); });
                });
            assert(inner.sni == tls::Sni::omit && inner.leaf_der == live.observation.leaf_der);

            const std::string request = "HEAD /inspect HTTP/1.1\r\nHost: localhost\r\n\r\n";
            for (std::size_t written = 0; written < request.size();) {
                const auto bytes = reinterpret_cast<const std::uint8_t *>(request.data() + written);
                const auto count = live.write(bytes, request.size() - written);
                assert(count > 0);
                written += count;
            }
            live.flush();
            std::string response;
            std::array<std::uint8_t, 256> buffer{};
            while (response.find("\r\n\r\n") == std::string::npos) {
                const auto count = live.read(buffer.data(), buffer.size());
                assert(count > 0 && response.size() + count < 1024);
                response.append(reinterpret_cast<const char *>(buffer.data()), count);
            }
            assert(response.rfind("HTTP/1.1 204 ", 0) == 0);

            const auto remaining = live.remaining();
            assert(remaining.count() > 0 && remaining <= 5s);
            Call call(remaining);
            const stats::TcpTuple query{{live.local.ip, live.local.port, 0}, {live.peer.ip, live.peer.port, 0}};
            return sampler.exact(query, {&providers, &call});
        });
    assert(retained && retained->observation.leaf_der == evidence.leaf_der);
    assert(std::get<stats::TcpConnection>(sample.result).origin->port == 8443);
    refused("bigip.c.argument", [&] { retained->remaining(); });

    auto unexpected = [](const tls::LiveConnection &) { assert(false && "an unverified peer cannot be inspected"); };
    refused("bigip.transport.certificate", [&] {
        tls::with_verified_connection(argv[1], "wrong.example", tls::Sni::send, argv[2], 3s, unexpected);
    });
    refused("bigip.transport.certificate", [&] {
        tls::with_verified_connection(argv[1], "localhost", tls::Sni::omit, argv[3], 3s, unexpected);
    });
    try {
        tls::with_verified_connection(argv[1], "localhost", tls::Sni::omit, argv[2], 3s,
                                      [](const tls::LiveConnection &) { throw Rejected(); });
        assert(false && "the inspector exception must propagate");
    } catch (const Rejected &) {
    }
    refused("bigip.tls.inspection-deadline", [&] {
        tls::with_verified_connection(argv[1], "localhost", tls::Sni::send, argv[2], 500ms,
                                      [](const tls::LiveConnection &) { std::this_thread::sleep_for(650ms); });
    });
    bigip_logout_all();
    std::cout << "TLS inspection verified\n";
}
