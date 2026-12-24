// SPDX-License-Identifier: MIT

// Write a secret to one field of an object, and make sure that the device encrypted it.
//
// The program changes the device. Set BIGIP_HOST, BIGIP_USERNAME, BIGIP_PASSWORD, BIGIP_JOURNAL and
// SECRETS_DIRECTORY.
//
//   ./write_secret "ltm monitor http" /Common/probe password checkout-probe

#include "../transport/checked_exchange.hpp"

#include <cstdlib>
#include <filesystem>
#include <fstream>
#include <iostream>
#include <iterator>

// Finds secrets that another program, for example Vault Agent, writes to files.
class DirectorySecretResolver : public bigip::SecretResolver {
public:
    explicit DirectorySecretResolver(std::filesystem::path directory) : directory_(std::move(directory)) {}

    std::optional<bigip::SecretValue> resolve(const bigip::SecretLookup &lookup) override {
        // Accept only a file name, so a location cannot leave the directory.
        const auto name = std::filesystem::path(lookup.location);
        if (name.empty() || name.has_parent_path() || name == "." || name == "..") return std::nullopt;
        const auto path = directory_ / name;
        if (!std::filesystem::exists(path)) return std::nullopt;
        std::ifstream file;
        file.exceptions(std::ifstream::failbit | std::ifstream::badbit);
        file.open(path, std::ios::binary);
        // Read the secret, without the line end that many tools add.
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
        // Open a driver that uses libcurl. It verifies the certificate of the device.
        if (curl_global_init(CURL_GLOBAL_DEFAULT) != CURLE_OK) throw std::runtime_error("Cannot initialise libcurl");
        const auto driver = verified_driver();

        // Look in the environment first, and then in the directory.
        // The secret checkout-probe is in SHOP_CHECKOUT_PROBE, or in a file with that name.
        const bigip::ChainSecretResolver secrets{
            bigip::EnvSecretResolver("SHOP_"), DirectorySecretResolver(required_env("SECRETS_DIRECTORY"))
        };

        // Change the field in a transaction, and read it again.
        // The device must give an encrypted value. If it does not, the program shows an error.
        checked_secret(driver, secrets, component, object, field, {argv[4]});
    } catch (const bigip::error &error) {
        std::cerr << error.code_text() << ": " << error.message() << '\n';
        return 1;
    } catch (const std::exception &error) {
        std::cerr << error.what() << '\n';
        return 1;
    }
}
