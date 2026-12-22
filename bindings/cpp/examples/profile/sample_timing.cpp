// SPDX-License-Identifier: MIT

#include "../connect.hpp"

static std::string display(std::optional<std::uint64_t> counter) {
    return counter ? std::to_string(*counter) : "-";
}

int main(int argc, char **argv) {
    return run_example([&] {
        if (argc != 2) throw std::invalid_argument("usage: sample-timing RULE");
        const auto providers = open_providers();
        const auto sample = open_rest().sample_rule_timing(argv[1], {&providers});
        std::cout << sample.device.member << ' ' << sample.device.version << ' ' << sample.device.build << '\n';
        std::cout << sample.timing.warning.value_or("-") << '\n';
        for (const auto& row : sample.timing.events) {
            std::cout << row.event << ' ' << display(row.executions) << ' '
                      << display(row.min_cycles) << ' ' << display(row.aborts) << '\n';
        }
    });
}
