// SPDX-License-Identifier: MIT

// Change an application on more than one device, and show what happens when one device refuses.
//
// The program uses devices in memory, and changes no real device. The file has the application.
// With --preview, the program shows only the steps.
//
//   ./estate --preview fixtures/estate/checkout-rehearsal.json

#include "cpp/bigip/estate.hpp"

#include <fstream>
#include <iostream>
#include <iterator>

static std::ostream &operator<<(std::ostream &stream, const bigip::PlanObject &object) {
    return stream << object.authority << ' ' << object.name;
}

// Shows each step with its device and its object. A preview sends nothing.
static void preview(std::string_view document) {
    const char *actions[] = {"invalid", "create", "update", "already_satisfied", "blocked"};
    for (const auto &step : bigip::fixture_preview(document)) {
        std::cout << "preview " << actions[static_cast<std::uint32_t>(step.action)]
                  << (step.activation ? " activate " : " prepare ") << step.object;
        for (const auto &dependency : step.prerequisites) std::cout << " requires " << dependency;
        if (!step.reason.empty()) std::cout << " reason " << step.reason;
        std::cout << '\n';
    }
}

int main(int argc, char **argv) {
    try {
        const bool preview_only = argc == 3 && std::string_view(argv[1]) == "--preview";
        if (argc != 2 && !preview_only) throw std::invalid_argument("usage: cpp_estate [--preview] CHECKOUT_FIXTURE.json");

        // Read the file of the application.
        std::ifstream source(argv[argc - 1], std::ios::binary);
        if (!source) throw std::runtime_error("cannot open fixture");
        const std::string document{std::istreambuf_iterator<char>(source), {}};
        if (preview_only) {
            preview(document);
            return 0;
        }

        // Examine the full plan before the first change. A blocker is a reason that the plan cannot run.
        const auto check = bigip::fixture_preflight(document);
        std::cout << "blockers " << check.blockers.size() << '\n';
        for (const auto &blocker : check.blockers) {
            std::cout << "blocker ";
            if (blocker.object) std::cout << *blocker.object << ' ';
            std::cout << blocker.reason << '\n';
        }
        if (!check.ready()) return 0;

        // Run the plan. If a device refuses a step, the library puts back the old values on the other devices.
        const auto outcome = bigip::fixture_rehearse(document);
        const char *modes[] = {"invalid", "apply", "rollback", "complete", "rolled_back"};
        std::cout << "mode " << modes[static_cast<std::uint32_t>(outcome.mode)] << '\n';
        if (!outcome.failure.empty()) std::cout << "failure " << outcome.failure << '\n';

        // Show each write, and tell if the device accepted it.
        for (const auto &write : outcome.writes) {
            std::cout << (write.restoring ? "restore " : "apply ") << write.object
                      << (write.applied ? " accepted\n" : " rejected\n");
        }

        // Make sure that no change stays half done. A pending object did not get its old value back.
        for (const auto &pending : outcome.pending) std::cout << "pending " << pending << '\n';

        // Show the state of each object at the end.
        for (const auto &observation : outcome.observations) {
            std::cout << "observed " << static_cast<std::uint32_t>(observation.state) << ' ' << observation.object;
            if (!observation.configuration_json.empty()) std::cout << " configuration " << observation.configuration_json;
            std::cout << '\n';
        }
        return 0;
    } catch (const std::exception &error) {
        std::cerr << error.what() << '\n';
        return 1;
    }
}
