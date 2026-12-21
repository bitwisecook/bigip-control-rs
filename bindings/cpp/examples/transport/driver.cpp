// SPDX-License-Identifier: MIT

// Reads a pool and writes a secret through a driver that uses libcurl.

#include "checked_exchange.hpp"

int main(int argc, char **argv) {
    if (argc != 4) {
        std::cerr << "usage: driver POOL HTTP_MONITOR SECRET\n";
        return 1;
    }
    const std::string pool = argv[1], monitor = argv[2];
    try {
        if (curl_global_init(CURL_GLOBAL_DEFAULT) != CURLE_OK) throw std::runtime_error("Cannot initialise libcurl");
        const auto driver = verified_driver();

#if defined(__GNUC__) || defined(__clang__)
#pragma GCC diagnostic push
#pragma GCC diagnostic ignored "-Wdeprecated-declarations"
#endif
        const auto members = bigip::ReadSession(driver).pool_members(pool);
#if defined(__GNUC__) || defined(__clang__)
#pragma GCC diagnostic pop
#endif
        if (members.state != bigip::ReadState::present) throw std::runtime_error("Cannot read the pool");
        std::cout << pool << " has " << members.entries.size() << " members\n";

        // The secret checkout-probe is in SHOP_CHECKOUT_PROBE.
        checked_secret(driver, bigip::EnvSecretResolver("SHOP_"), "ltm monitor http", monitor, "password", {argv[3]});
    } catch (const bigip::error &error) {
        std::cerr << error.code_text() << ": " << error.message() << '\n';
        return 1;
    } catch (const std::exception &error) {
        std::cerr << error.what() << '\n';
        return 1;
    }
}
