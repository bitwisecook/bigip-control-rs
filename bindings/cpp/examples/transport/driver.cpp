// SPDX-License-Identifier: MIT

// Reads a pool and writes a secret through a driver that uses libcurl.

#include "../connect.hpp"
#include "checked_exchange.hpp"
#include "cpp/bigip/model/ltm.hpp"

int main(int argc, char **argv) {
    if (argc != 4) {
        std::cerr << "usage: driver POOL HTTP_MONITOR SECRET\n";
        return 1;
    }
    const std::string pool = argv[1], monitor = argv[2];
    try {
        if (curl_global_init(CURL_GLOBAL_DEFAULT) != CURLE_OK) throw std::runtime_error("Cannot initialise libcurl");
        const auto driver = verified_driver();

        // The connection asks for no password: the driver adds it.
        const auto device = open_device(bigip::Driver::rest(
            bigip::transport::Connection::exchange(driver).with_account(required_env("BIGIP_USERNAME"))));
        const auto key = device.key(bigip::model::ltm::Pool::kind, pool);
        const auto view = device.load(key);
        std::cout << pool << " has " << bigip::model::ltm::Pool(view.at(key)).members().size() << " members\n";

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
