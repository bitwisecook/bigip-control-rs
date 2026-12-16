// SPDX-License-Identifier: MIT

// Checks that an agent can supply the secrets of a plan.

#include "cpp/bigip.hpp"

#include <filesystem>
#include <fstream>
#include <iostream>
#include <iterator>

static std::string contents(const std::string &path) {
    std::ifstream file;
    file.exceptions(std::ifstream::failbit | std::ifstream::badbit);
    file.open(path, std::ios::binary);
    return {std::istreambuf_iterator<char>(file), {}};
}

// Reads a secret that another program, such as Vault Agent, writes to a file.
static std::optional<bigip::SecretValue> mounted_file(const bigip::SecretLookup &lookup) {
    const auto path = lookup.settings.at("directory") + "/" + lookup.location;
    if (!std::filesystem::exists(path)) return std::nullopt;
    auto secret = contents(path);
    if (!secret.empty() && secret.back() == '\n') secret.pop_back();
    return bigip::SecretValue(std::move(secret));
}

int main(int argc, char **argv) {
    if (argc != 3) {
        std::cerr << "usage: secrets agent.toml manifest.json\n";
        return 1;
    }
    try {
        const bigip::SecretAgent agent(bigip::SecretMap(contents(argv[1])), {{"file", mounted_file}});
        const auto secrets = bigip::estate_secrets(contents(argv[2]));
        for (const auto &[authority, tokens] : secrets.authorities) {
            for (const auto &token : tokens) {
                std::cout << authority << ' ' << token.text() << ' ';
                try {
                    const auto value = agent.get(secrets.application, token);
                    std::cout << value.reveal().size() << " bytes\n";
                } catch (const bigip::SecretError &error) {
                    std::cout << bigip::reason_name(error.reason()) << '\n';
                }
            }
        }
    } catch (const std::exception &error) {
        std::cerr << error.what() << '\n';
        return 1;
    }
}
