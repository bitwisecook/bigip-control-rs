// SPDX-License-Identifier: MIT

#include "cpp/bigip/application.hpp"

#include <fstream>
#include <iostream>
#include <iterator>

int main(int argc, char **argv) {
    try {
        if (argc != 2) throw std::invalid_argument("usage: cpp_rollout RELEASE.json");
        std::ifstream source(argv[1], std::ios::binary);
        if (!source) throw std::runtime_error("cannot open release document");
        const std::string document{std::istreambuf_iterator<char>(source), {}};
        const auto plan = bigip::plan_release(document);
        std::cout << "application " << plan.application << " from " << plan.blue_revision
                  << " to " << plan.green_revision << '\n';
        for (const auto &stage : plan.stages) {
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
