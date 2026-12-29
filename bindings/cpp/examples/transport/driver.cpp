// SPDX-License-Identifier: MIT

// Read a pool and write a secret with your own HTTP client. This example uses libcurl.
//
// The program changes the password of an HTTP monitor. Set BIGIP_HOST, BIGIP_USERNAME, BIGIP_PASSWORD,
// BIGIP_JOURNAL and SHOP_CHECKOUT_PROBE.
//
//   ./driver /Common/backend /Common/probe checkout-probe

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
        // Make the HTTP client. The file checked_exchange.hpp has its code.
        if (curl_global_init(CURL_GLOBAL_DEFAULT) != CURLE_OK) throw std::runtime_error("Cannot initialise libcurl");
        const auto driver = verified_driver();

        // Open the device. The connection asks for no password: the driver adds it.
        const auto device = open_device(bigip::Driver::rest(
            bigip::transport::Connection::exchange(driver).with_account(required_env("BIGIP_USERNAME"))));

        // Load the pool through the client, and show the number of its members.
        using bigip::model::ltm::Pool;
        const auto view = device.load(Pool::named(pool));
        std::cout << pool << " has " << view.at<Pool>(pool).members().size() << " members\n";

        // Write the password in a transaction, and make sure that the device encrypted it.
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
