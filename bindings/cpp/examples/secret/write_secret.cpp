// SPDX-License-Identifier: MIT

// Writes a secret to one field of an object, and makes sure that the device encrypted it.

#include "cpp/bigip.hpp"

#include <cstdlib>
#include <filesystem>
#include <fstream>
#include <iostream>
#include <iterator>

// This program uses older calls. They go in the next minor version: use Transaction::secret.
#if defined(__GNUC__) || defined(__clang__)
#pragma GCC diagnostic ignored "-Wdeprecated-declarations"
#endif

// A resolver for secrets that another program, such as Vault Agent, writes to files.
class DirectorySecretResolver : public bigip::SecretResolver {
public:
    explicit DirectorySecretResolver(std::filesystem::path directory) : directory_(std::move(directory)) {}

    std::optional<bigip::SecretValue> resolve(const bigip::SecretLookup &lookup) override {
        const auto path = directory_ / lookup.location;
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

static std::string_view required_env(const char *name) {
    const auto *value = std::getenv(name);
    if (!value || !*value) throw std::invalid_argument(std::string("Set ") + name);
    return value;
}

int main(int argc, char **argv) {
    if (argc != 5) {
        std::cerr << "usage: write_secret COMPONENT OBJECT FIELD SECRET\n";
        return 1;
    }
    const std::string component = argv[1], object = argv[2], field = argv[3];
    try {
        const auto host = required_env("BIGIP_HOST");
        const auto *port = std::getenv("BIGIP_REST_PORT");
        const auto *insecure = std::getenv("BIGIP_REST_TEST_INSECURE");
        const bigip::RestOptions options{
            host, required_env("BIGIP_USERNAME"), required_env("BIGIP_PASSWORD"),
            static_cast<std::uint16_t>(port ? std::stoi(port) : 443),
            host == "127.0.0.1" && insecure && std::string_view(insecure) == "1"
        };
        // The secret checkout-probe is in SHOP_CHECKOUT_PROBE, or in a file with that name.
        const bigip::ChainSecretResolver secrets{
            bigip::EnvSecretResolver("SHOP_"), DirectorySecretResolver(required_env("SECRETS_DIRECTORY"))
        };
        const bigip::Writer device(options, secrets);
        const auto state = device.write_secret(component, object, field, bigip::SecretToken{argv[4]});
        std::cout << field << " of " << component << ' ' << object << ": "
                  << (state == bigip::SecretState::encrypted ? "encrypted" : "not_shown") << '\n';
    } catch (const bigip::SecretError &error) {
        std::cerr << bigip::reason_name(error.reason()) << ": " << error.what() << '\n';
        return 1;
    } catch (const std::exception &error) {
        std::cerr << error.what() << '\n';
        return 1;
    }
}
