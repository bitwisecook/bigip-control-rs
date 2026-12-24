// SPDX-License-Identifier: MIT

// Compare the plan of an application with the configuration of a device, and show the steps.
//
// The program reads an SCF file in place of the device. It does not connect to a device.
//
//   ./estate_readers manifest.json snapshot.scf east

#include "cpp/bigip/estate.hpp"

#include <fstream>
#include <iostream>
#include <iterator>

int main(int argc, char **argv) {
    if (argc != 3 && argc != 4) {
        std::cerr << "usage: estate-readers MANIFEST.json SNAPSHOT.scf [AUTHORITY]\n";
        return 2;
    }
    try {
        // Read the manifest. It has the objects that the application needs on each device.
        std::ifstream input(argv[1], std::ios::binary);
        if (!input) throw std::runtime_error("cannot open manifest");
        const std::string manifest{std::istreambuf_iterator<char>(input), {}};

        // Open the file as the device with the name from the manifest.
        bigip::ArchiveOptions options;
        options.format = "scf";
        bigip::Drivers drivers;
        drivers.add(argc == 4 ? argv[3] : "east",
                    bigip::Driver::archive(bigip::transport::Connection::file(argv[2]), options));

        // Read the objects of the plan, and compare them with the manifest.
        const auto preview = drivers.preview(manifest);
        const char *actions[] = {"invalid", "create", "update", "already_satisfied", "blocked"};

        // Show what each object needs: a new object, a change, or nothing.
        for (const auto &step : preview.steps) {
            std::cout << "preview " << actions[static_cast<std::size_t>(step.action)] << ' '
                      << step.object.authority << ' ' << step.object.name << '\n';
        }

        // A diagnostic tells why the library cannot plan an object.
        for (const auto &diagnostic : preview.diagnostics) {
            std::cout << "diagnostic " << diagnostic.object.authority << ' ' << diagnostic.object.name
                      << ": " << diagnostic.message << '\n';
        }
    } catch (const std::exception &error) {
        std::cerr << error.what() << '\n';
        return 1;
    }
}
