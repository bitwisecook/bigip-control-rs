// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Run by bindings/tests/test_refused_registration.py, with the library of refusing_library.py.

#include "cpp/bigip.hpp"

#undef NDEBUG
#include <cassert>
#include <iostream>

namespace {
struct Silent : bigip::Exchange {
    bigip::RestAnswer send(const bigip::RestMessage &) override { return {500}; }
};
} // namespace

int main() {
    auto exchange = std::make_shared<Silent>();
    auto resolver = std::make_shared<int>(0), credentials = std::make_shared<int>(0);
    bool refused = false;
    try {
        bigip::Drivers drivers;
        drivers.add("east-a", bigip::Driver::rest(bigip::transport::Connection::exchange(exchange)));
        auto providers = bigip::Providers::in_memory();
        providers.secrets(bigip::SecretSource(
            [resolver](const bigip::SecretLookup &) -> std::optional<bigip::SecretValue> { return std::nullopt; }));
        providers.credentials([credentials](std::string_view, std::string_view) -> std::optional<bigip::SecretValue> {
            return std::nullopt;
        });
        const auto adaptor = bigip::Adaptor::open(drivers, providers);
    } catch (const std::exception &) {
        refused = true;
    }
    assert(refused);
    assert(exchange.use_count() == 1 && resolver.use_count() == 1 && credentials.use_count() == 1);
    std::cout << "released\n";
}
