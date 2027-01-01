// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#include "cpp/bigip.hpp"

#undef NDEBUG
#include <cassert>
#include <ctime>
#include <iostream>

using namespace bigip::tls;
using namespace bigip::tls::rollout;
using namespace std::chrono_literals;

int main(int argc, char **argv) {
    assert(argc == 4);
    const auto trust = serving_trust_revision(argv[2]);
    const std::string digest(64, '1'), other(64, '2');
    const auto now = static_cast<std::uint64_t>(std::time(nullptr));
    const ServingPath named{"lab2", "/Common/shop", Selector::irule, "/Common/choose", "localhost"};
    const ServingPath fallback{"lab2", "/Common/shop", Selector::default_profile, {}, {}};
    Rollout request{"order-1", digest, {"2", other}, now, now + 60, 60,
                    {{named, digest, "localhost", trust}}};
    std::optional<LiveConnection> retained;
    const auto observe = [&](const ServingPath &path, Sni sni, ServingAttribution attribution) {
        request.required.front().path = path;
        return observe_serving(request, path, argv[1], argv[2], 3s, [&](const LiveConnection &live) {
            assert(live.observation.sni == sni && live.local.port != live.peer.port && live.remaining() > 0ms);
            retained.emplace(live);
            return attribution;
        });
    };
    const auto verify = [&](const HandshakeProof &proof) {
        const ConfiguredInventory inventory{digest, true,
            {{proof.path, proof.observed_at, digest, request.expected_leaf}}};
        return verify_rollout(request, inventory, {proof}, proof.observed_at).selections.at(0).status;
    };
    const auto first = observe(named, Sni::send, {"lab2", digest});
    assert(first.leaf && first.leaf->serial == "2" && first.chain_verified);
    assert(first.verified_name == "localhost" && first.trust_revision == trust);
    assert(verify(first) == SelectionStatus::wrong_served_leaf);
    request.expected_leaf = first.leaf.value();
    assert(verify(first) == SelectionStatus::verified);
    assert(verify(observe(fallback, Sni::omit, {"lab2", digest})) == SelectionStatus::verified);
    assert(verify(observe(named, Sni::send, {})) == SelectionStatus::unverified_member);
    try {
        (void)retained->remaining();
        assert(false);
    } catch (const bigip::error &) {}
    request.required.front().path = fallback;
    struct Refused {};
    const auto unexpected = [](const LiveConnection &) -> ServingAttribution { assert(false); return {}; };
    try {
        (void)observe_serving(request, fallback, argv[1], argv[2], 3s,
                              [](const LiveConnection &) -> ServingAttribution { throw Refused{}; });
        assert(false);
    } catch (const Refused &) {}
    try {
        (void)observe_serving(request, fallback, argv[1], argv[3], 3s, unexpected);
        assert(false);
    } catch (const bigip::error &) {}
    try {
        (void)observe_serving(request, named, argv[1], argv[2], 3s, unexpected);
        assert(false);
    } catch (const bigip::error &) {}
    std::cout << trust << '\n' << first.leaf->sha256 << '\n';
}
