// SPDX-License-Identifier: MIT

// Plan the move of the traffic of an application from one version to a new one, in stages.
//
// The program makes only the plan. It does not connect to a device.
//
//   ./rollout release.json

#include "cpp/bigip/application.hpp"

#include <fstream>
#include <iostream>
#include <iterator>

int main(int argc, char **argv) {
    try {
        if (argc != 2) throw std::invalid_argument("usage: cpp_rollout RELEASE.json");

        // Read the description of the release.
        std::ifstream source(argv[1], std::ios::binary);
        if (!source) throw std::runtime_error("cannot open release document");
        const std::string document{std::istreambuf_iterator<char>(source), {}};

        // Make the plan. The blue version is the old one, and the green version is the new one.
        const auto plan = bigip::plan_release(document);
        std::cout << "application " << plan.application << " from " << plan.blue_revision
                  << " to " << plan.green_revision << '\n';
        for (const auto &stage : plan.stages) {
            // Show how much traffic each version gets, before and after the stage. 10000 is all the traffic.
            for (const auto &allocation : stage.allocations) {
                std::cout << "stage " << stage.number << (stage.promotion ? " promotion " : " canary ")
                          << allocation.site << ' ' << allocation.ingress.name << " before";
                for (const auto &target : allocation.before) {
                    std::cout << ' ' << target.object.name << ':' << target.basis_points;
                }
                std::cout << " after";
                for (const auto &target : allocation.after) {
                    std::cout << ' ' << target.object.name << ':' << target.basis_points;
                }
                std::cout << '\n';
            }
            // Show the changes of the stage, in the order that the links between the objects need.
            for (const auto &step : stage.steps) {
                std::cout << "step " << stage.number << (step.activation ? " activate " : " prepare ")
                          << step.object.authority << ' ' << step.object.name;
                for (const auto &dependency : step.prerequisites) {
                    std::cout << " requires " << dependency.authority << ' ' << dependency.name;
                }
                std::cout << '\n';
            }
        }
        return 0;
    } catch (const std::exception &error) {
        std::cerr << error.what() << '\n';
        return 1;
    }
}
