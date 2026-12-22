// SPDX-License-Identifier: MIT

#include "../connect.hpp"
#include "cpp/bigip/model/ltm.hpp"

int main(int argc, char **argv) {
    return run_example([&] {
        using bigip::model::ltm::Virtual;
        const bool tmsh = argc == 3 && std::string_view(argv[2]) == "--tmsh";
        if (argc != 2 && !tmsh) throw std::invalid_argument("usage: virtual_configuration QUALIFIED_VIRTUAL [--tmsh]");
        const auto device = open_device(tmsh ? open_tmsh("rest") : open_rest());
        const auto key = device.key(Virtual::kind, argv[1]);
        const auto view = device.load(key);
        const auto observed = view.at(key);
        const Virtual server(observed);
        const auto rules = server.rules(); // throws if the device gave a rule without its folder
        const auto destination = bigip::parse_endpoint(server.destination().value().text);
        const auto revision = observed.revision();
        std::cout << address_text(destination) << ' '
                  << (destination.route_domain ? std::to_string(*destination.route_domain) : "-") << ' '
                  << (destination.port ? std::to_string(destination.port->number) : "-") << ' '
                  << (revision ? std::to_string(*revision) : "-") << "\npool "
                  << server.default_pool().value_or("-") << '\n';
        if (rules) for (const auto &rule : *rules) std::cout << "rule " << rule << '\n';
    });
}
