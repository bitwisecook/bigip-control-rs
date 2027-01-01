// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

#include "cpp/bigip.hpp"

#undef NDEBUG
#include <cassert>
#include <iostream>

using namespace bigip::tls::rollout;

static Verification replay(bool matching_leaf) {
    const auto now = UINT64_C(9007199254740993);
    const std::string scope(64, '1'), selector(64, '2'), trust(64, '3');
    const LeafIdentity replacement{"abc", std::string(64, '4')};
    const LeafIdentity wrong_leaf{"abc", std::string(64, '5')};
    const ServingPath fallback{"east-a", "/Fixture/site", Selector::default_profile, {}, {}};
    const ServingPath reviewed{"west-b", "/Fixture/site", Selector::irule, "/Fixture/select-tls", "site.example"};
    Rollout request{"renewal-8", scope, replacement, now - 10, now + 10, 5,
        {{fallback, selector, "site.example", trust}, {reviewed, selector, "site.example", trust}}};
    const ConfiguredInventory inventory{scope, true,
        {{reviewed, now, selector, replacement}, {fallback, now, selector, replacement}}};
    const std::vector<HandshakeProof> proofs{
        {request.generation, scope, reviewed, "west-b", now, true,
         matching_leaf ? replacement : wrong_leaf, selector, true, trust, "site.example"},
        {request.generation, scope, fallback, "east-a", now, true,
         replacement, selector, true, trust, "site.example"}};

    auto result = verify_rollout(request, inventory, proofs, now);
    request.generation = std::string("invalid\0text", 12);
    try {
        verify_rollout(request, inventory, proofs, now);
        assert(false);
    } catch (const bigip::invalid_error &) {
        // Embedded NUL is rejected before the native call.
    }
    request.generation = "renewal-8";
    request.scope_revision = "invalid digest";
    try {
        verify_rollout(request, inventory, proofs, now);
        assert(false);
    } catch (const bigip::invalid_error &) {
        // Malformed input is a native typed error.
    }
    return result;
}

int main() {
    const auto held = replay(false);
    const auto verified = replay(true);
    assert(!held.complete && verified.complete);
    assert(held.evaluated_at == UINT64_C(9007199254740993));
    assert(verified.generation == "renewal-8");
    assert(held.reviewed_scope_revision == held.observed_scope_revision);
    assert(held.scope_holds.empty());
    assert(held.selections.size() == 2);
    assert(held.selections[0].path.selector == Selector::default_profile);
    assert(!held.selections[0].path.server_name.has_value());
    assert(held.selections[0].status == SelectionStatus::verified);
    assert(held.selections[1].path.member == "west-b");
    assert(held.selections[1].path.selector_object == "/Fixture/select-tls");
    assert(held.selections[1].status == SelectionStatus::wrong_served_leaf);
    assert(verified.selections[1].status == SelectionStatus::verified);
    std::cout << "C++ fleet TLS rollout passed\n";
}
