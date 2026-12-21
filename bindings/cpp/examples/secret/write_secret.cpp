// SPDX-License-Identifier: MIT

// Writes a secret to one field of an object, and makes sure that the device encrypted it.

#include "../transport/checked_exchange.hpp"

#include <cstdlib>
#include <filesystem>
#include <fstream>
#include <iostream>
#include <iterator>

// A resolver for secrets that another program, such as Vault Agent, writes to files.
class DirectorySecretResolver : public bigip::SecretResolver {
public:
    explicit DirectorySecretResolver(std::filesystem::path directory) : directory_(std::move(directory)) {}

    std::optional<bigip::SecretValue> resolve(const bigip::SecretLookup &lookup) override {
        const auto name = std::filesystem::path(lookup.location);
        if (name.empty() || name.has_parent_path() || name == "." || name == "..") return std::nullopt;
        const auto path = directory_ / name;
        if (!std::filesystem::exists(path)) return std::nullopt;
        std::ifstream file;
        file.exceptions(std::ifstream::failbit | std::ifstream::badbit);
        file.open(path, std::ios::binary);
        std::string secret{std::istreambuf_iterator<char>(file), {}};
        if (!secret.empty() && secret.back() == '\n') secret.pop_back();
        return bigip::SecretValue(std::move(secret));
    }

private:
    std::filesystem::path directory_;
};

int main(int argc, char **argv) {
    if (argc != 5) {
        std::cerr << "usage: write_secret COMPONENT OBJECT FIELD SECRET\n";
        return 1;
    }
    const std::string component = argv[1], object = argv[2], field = argv[3];
    try {
        if (curl_global_init(CURL_GLOBAL_DEFAULT) != CURLE_OK) throw std::runtime_error("Cannot initialise libcurl");
        const auto driver = verified_driver();
        // The secret checkout-probe is in SHOP_CHECKOUT_PROBE, or in a file with that name.
        const bigip::ChainSecretResolver secrets{
            bigip::EnvSecretResolver("SHOP_"), DirectorySecretResolver(required_env("SECRETS_DIRECTORY"))
        };
        checked_secret(driver, secrets, component, object, field, {argv[4]});
    } catch (const bigip::error &error) {
        std::cerr << error.code_text() << ": " << error.message() << '\n';
        return 1;
    } catch (const std::exception &error) {
        std::cerr << error.what() << '\n';
        return 1;
    }
}
