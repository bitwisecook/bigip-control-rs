// SPDX-License-Identifier: MIT

#include "cpp/bigip/estate.hpp"

#include <fstream>
#include <iostream>
#include <iterator>

static std::ostream &operator<<(std::ostream &stream, const bigip::PlanObject &object) {
    return stream << object.authority << ' ' << object.name;
}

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
        std::ifstream source(argv[argc - 1], std::ios::binary);
        if (!source) throw std::runtime_error("cannot open fixture");
        const std::string document{std::istreambuf_iterator<char>(source), {}};
        if (preview_only) {
            preview(document);
            return 0;
        }
        const auto check = bigip::fixture_preflight(document);
        std::cout << "blockers " << check.blockers.size() << '\n';
        for (const auto &blocker : check.blockers) {
            std::cout << "blocker ";
            if (blocker.object) std::cout << *blocker.object << ' ';
            std::cout << blocker.reason << '\n';
        }
        if (!check.ready()) return 0;

        const auto outcome = bigip::fixture_rehearse(document);
        const char *modes[] = {"invalid", "apply", "rollback", "complete", "rolled_back"};
        std::cout << "mode " << modes[static_cast<std::uint32_t>(outcome.mode)] << '\n';
        if (!outcome.failure.empty()) std::cout << "failure " << outcome.failure << '\n';
        for (const auto &write : outcome.writes) {
            std::cout << (write.restoring ? "restore " : "apply ") << write.object
                      << (write.applied ? " accepted\n" : " rejected\n");
        }
        for (const auto &pending : outcome.pending) std::cout << "pending " << pending << '\n';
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
