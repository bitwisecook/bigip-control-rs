// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Show the certificate and the key of each client SSL profile of a virtual server.
//
// The program reads a UCS archive. It does not connect to a device, and it changes nothing.
//
//   ./certificate_path backup.ucs /Shop/checkout

#include "../connect.hpp"
#include "cpp/bigip/model/ltm.hpp"
#include "cpp/bigip/model/sys.hpp"

int main(int argc, char **argv) {
    return run_example([&] {
        namespace ltm = bigip::model::ltm;
        if (argc != 3) throw std::invalid_argument("usage: certificate_path ARCHIVE VIRTUAL_SERVER");

        // Open the archive as a device. A live device uses the same steps after this one.
        bigip::ArchiveOptions options;
        options.format = "ucs";
        bigip::Drivers drivers;
        drivers.add("backup", bigip::Driver::archive(bigip::transport::Connection::file(argv[1]), options));
        const auto device = bigip::Adaptor::open(drivers).device("backup");

        // Load the virtual servers and all the objects on the two paths.
        // This is the only step that reads. The steps after it use the view.
        const auto view =
            device.load<ltm::Virtual>({"profiles.cert-key-chain.cert", "profiles.cert-key-chain.key"});

        // A name that the archive does not have gives an error, and the program stops.
        const auto server = view.at<ltm::Virtual>(argv[2]);

        // A virtual server can have many profiles, for example TCP and HTTP.
        // Use only the client SSL profiles, because they hold the certificates for clients.
        for (const auto &profile : server.profiles().objects<ltm::ProfileClientSsl>()) {
            // A profile can have more than one pair, for example one for RSA and one for ECDSA.
            for (const auto &entry : profile.cert_key_chain()) {
                // Follow the links to the certificate and to the key.
                const auto certificate = entry.cert();
                const auto key = entry.key();
                if (!certificate || !key) continue;

                // Show the serial number. The library reads it from the certificate file.
                std::cout << "certificate " << certificate->name() << ' '
                          << certificate->serial_number().value_or("-") << '\n';

                // Compare the public key of the certificate with the public key of the key.
                // A key with a passphrase gives an error, because the archive does not show its public key.
                try {
                    std::cout << (certificate->matches(*key) ? "the pair matches\n" : "the pair does not match\n");
                } catch (const bigip::error &error) {
                    std::cout << "no answer: " << error.code_text() << '\n';
                }
            }
        }
    });
}
