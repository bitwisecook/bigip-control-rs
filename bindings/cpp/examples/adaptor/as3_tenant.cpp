// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Show what AS3 changes for one tenant, and deploy the tenant.
//
// The program needs a BIG-IP with AS3, and the account of an administrator. Without --apply, it changes
// no object of the tenant. With --apply, it changes the device. Set BIGIP_HOST, BIGIP_USERNAME and
// BIGIP_PASSWORD.
//
//   ./as3_tenant declaration.json Shop [--apply]

#include "../connect.hpp"

#include <fstream>
#include <iterator>

int main(int argc, char **argv) {
    return run_example([&] {
        if (argc != 3 && argc != 4) throw std::invalid_argument("usage: as3_tenant DECLARATION TENANT [--apply]");
        const bool apply = argc == 4 && std::string_view(argv[3]) == "--apply";

        // Read the declaration from the file. A secret must be a token, for example
        // {"secret": "probe", "version": "1"}.
        std::ifstream file(argv[1], std::ios::binary);
        if (!file) throw std::invalid_argument("the program cannot read the declaration");
        const std::string declaration{std::istreambuf_iterator<char>(file), {}};

        // Make a transaction for one tenant. AS3 owns the full partition of the tenant.
        // The owner is the name of your application. No other owner can change the partition after this.
        const auto device = open_device(open_rest());
        auto change = device.as3_workload(declaration, argv[2], "example-shop");

        // Compare the declaration with the device. AS3 changes no object of the tenant.
        // AS3 keeps a record of the comparison, so the account must have permission to change the device.
        change.compare();

        // Show each object that AS3 makes, changes or deletes.
        // AS3 deletes an object that is in the partition and not in the declaration.
        // AS3 encrypts each secret again, so no
        // comparison shows if a secret is another one.
        for (const auto &review : change.tenant_reviews()) {
            std::cout << "AS3 " << review.version << '\n';
            for (const auto &item : review.changes) {
                const std::string effect = item.only_secrets ? "can't compare the secret of" : item.effect.text();
                std::cout << effect << ' ' << item.kind << ' ' << item.path << '\n';
            }
        }

        // Show the reasons that stop the change, and the steps without an undo.
        // A device that the laboratory did not test gives the code bigip.qualify.capability.
        const auto preview = change.preview();
        for (const auto &problem : preview.blockers()) {
            std::cout << "stopped: " << problem.code_text() << ": " << problem.message() << '\n';
        }
        for (const auto &problem : preview.irreversible()) std::cout << "no undo: " << problem.message() << '\n';

        // Deploy the tenant. The library compares the stored declaration again before the request.
        // A change of a different program after the preview gives an error, and the device stays the same.
        if (apply) std::cout << "committed: " << (change.commit().committed() ? "yes" : "no") << '\n';
    });
}
