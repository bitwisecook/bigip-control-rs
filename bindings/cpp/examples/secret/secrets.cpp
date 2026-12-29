// SPDX-License-Identifier: MIT

// Make sure that an agent can supply the secrets of a plan.
//
// The program shows the size of each secret, and never its value. It does not connect to a device.
//
//   ./secrets agent.toml manifest.json

#include "cpp/bigip.hpp"

#include <filesystem>
#include <fstream>
#include <iostream>
#include <iterator>

// Reads a file. An error of the file stops the program.
static std::string contents(const std::string &path) {
    std::ifstream file;
    file.exceptions(std::ifstream::failbit | std::ifstream::badbit);
    file.open(path, std::ios::binary);
    return {std::istreambuf_iterator<char>(file), {}};
}

// Reads a secret that another program, for example Vault Agent, writes to a file.
// An empty result tells the agent that this source does not have the secret.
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
        // Make an agent from the map of names. The map tells which source has each secret.
        const bigip::SecretAgent agent(bigip::SecretMap(contents(argv[1])), {{"file", mounted_file}});

        // Get the secrets that the plan needs, for each device.
        const auto secrets = bigip::estate_secrets(contents(argv[2]));
        for (const auto &[authority, tokens] : secrets.authorities) {
            for (const auto &token : tokens) {
                std::cout << authority << ' ' << token.text() << ' ';
                // Ask the agent for the value. A refusal has a reason, for example "denied".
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
