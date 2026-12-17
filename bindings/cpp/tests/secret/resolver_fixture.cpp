// SPDX-License-Identifier: MIT

// Asks one built-in resolver for one secret. bindings/c/tests/secret/test_resolvers.py compares the answers.

#include "cpp/bigip.hpp"

#include <iostream>

static std::unique_ptr<bigip::SecretResolver> resolver(int argc, char **argv) {
    const std::string_view kind = argv[1];
    // The location takes the place of the name of the program.
    if (kind == "arguments") return std::make_unique<bigip::ArgumentSecretResolver>(argc - 2, argv + 2);
    const std::string_view first = argc > 3 ? argv[3] : "", second = argc > 4 ? argv[4] : "";
    if (kind == "env") return std::make_unique<bigip::EnvSecretResolver>(first);
    if (kind == "dotenv") return std::make_unique<bigip::DotEnvSecretResolver>(first, second);
    if (kind == "key_value") return std::make_unique<bigip::KeyValueSecretResolver>(first);
    throw std::invalid_argument("unknown resolver");
}

int main(int argc, char **argv) {
    if (argc < 3) {
        std::cerr << "usage: resolver_fixture KIND LOCATION [ARGUMENT]...\n";
        return 1;
    }
    try {
        const auto value = resolver(argc, argv)->resolve(bigip::SecretLookup{argv[2]});
        if (value) {
            std::cout << '=' << value->reveal();
        } else {
            std::cout << "not_found";
        }
    } catch (const std::exception &error) {
        std::cerr << error.what() << '\n';
        return 1;
    }
}
