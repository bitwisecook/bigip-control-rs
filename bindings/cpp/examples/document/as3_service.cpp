// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Show the pool and the certificates of each HTTPS service in an AS3 declaration.
//
// The program reads a file. It does not connect to a device, and it changes nothing.
//
//   ./as3_service declaration.json

#include "../connect.hpp"
#include "cpp/bigip/document/as3.hpp"

#include <fstream>
#include <sstream>

namespace as3 = bigip::document::as3;

static void print_certificates(const as3::ServiceHttps &service) {
    // A property with values of some types gives a Value. Ask it for the type that you need.
    // The service can also use a client SSL profile that is already on the device.
    const auto value = service.server_tls();
    if (!value) return;
    const auto tls = value->object<as3::TlsServer>();
    if (!tls) return;

    // Follow the link of each entry to its certificate. The private key is in the same block.
    for (const auto &entry : tls->certificates()) {
        if (const auto certificate = entry.certificate().object()) {
            const bool has_key = certificate->private_key().has_value();
            std::cout << "  certificate " << *certificate << (has_key ? ", with its key" : ", without a key") << '\n';
        }
    }
}

int main(int argc, char **argv) {
    return run_example([&] {
        if (argc != 2) throw std::invalid_argument("usage: as3_service DECLARATION");

        // Read the declaration. The library finds each block, each default and each link.
        std::ifstream file(argv[1]);
        if (!file) throw std::invalid_argument("the program cannot read the declaration");
        std::ostringstream json;
        json << file.rdbuf();
        const auto document = as3::parse(json.str());

        // Show what does not follow the types of AS3. The program continues, because a warning
        // can be correct for another version of AS3.
        for (const auto &finding : document.findings()) std::cout << finding.text << '\n';

        // Take each HTTPS service, in each application of each tenant.
        for (const auto &service : document.all<as3::ServiceHttps>()) {
            // The declaration does not have to give the port. Its default is then 443.
            std::cout << service << ", port " << service.virtual_port().text() << '\n';

            // Follow the link to the pool, and show its load balancing mode.
            // The link is false if the service has no pool.
            if (const auto pool = service.pool()) {
                std::cout << "  pool " << *pool << ", " << pool->load_balancing_mode() << '\n';
            }
            print_certificates(service);
        }
    });
}
