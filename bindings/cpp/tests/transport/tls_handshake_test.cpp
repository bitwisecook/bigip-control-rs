// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#include "cpp/bigip.hpp"

#undef NDEBUG

#include <cassert>
#include <iostream>

using namespace std::chrono_literals;

int main(int argc, char **argv) {
    assert(argc == 4);
    using bigip::tls::Sni;
    using bigip::tls::probe_handshake;
    const auto named = probe_handshake(argv[1], "localhost", Sni::send, argv[2], 3s);
    const auto fallback = probe_handshake(argv[1], "localhost", Sni::omit, argv[2], 3s);
    assert(named.sni == Sni::send && fallback.sni == Sni::omit);
    assert(named.endpoint == argv[1] && named.verified_name == "localhost");
    assert(named.started_at.seconds > 0 && named.started_at.nanoseconds < 1000000000);
    assert(named.trust_roots_sha256 == fallback.trust_roots_sha256);
    assert(!named.leaf_der.empty() && named.leaf_der == fallback.leaf_der);
    std::cout.write(reinterpret_cast<const char *>(named.trust_roots_sha256.data()),
        static_cast<std::streamsize>(named.trust_roots_sha256.size()));
    std::cout.write(reinterpret_cast<const char *>(named.leaf_der.data()),
        static_cast<std::streamsize>(named.leaf_der.size()));

    const auto reject = [](const std::string &endpoint, const std::string &name,
                           const std::string &ca, std::chrono::milliseconds timeout,
                           const char *code, const char *classification) {
        try {
            (void)probe_handshake(endpoint, name, Sni::omit, ca, timeout);
        } catch (const bigip::error &error) {
            assert(error.class_name() == classification && error.code_text() == code);
            return;
        }
        assert(false && "expected a typed TLS probe error");
    };
    reject(argv[1], "wrong.example", argv[2], 3s, "bigip.transport.certificate", "integrity");
    reject(argv[1], "localhost", argv[3], 3s, "bigip.transport.certificate", "integrity");
    reject("localhost:443", "localhost", argv[2], 3s, "bigip.c.argument", "invalid");
    reject(argv[1], "localhost", argv[2], -1ms, "bigip.tls.probe-input", "invalid");
    reject(argv[1], "localhost", "", 3s, "bigip.connection.ca", "invalid");
}
