// SPDX-License-Identifier: MIT

#include "cpp/bigip.hpp"

#include <fstream>
#include <iostream>
#include <iterator>

static std::string display(std::optional<std::uint64_t> counter) {
    return counter ? std::to_string(*counter) : "-";
}

int main(int argc, char **argv) {
    if (argc != 3) {
        std::cerr << "usage: rule-timing RULE STATS.json\n";
        return 1;
    }
    try {
        std::ifstream file(argv[2], std::ios::binary);
        if (!file) throw std::runtime_error("Cannot open rule stats file");
        const std::string document{std::istreambuf_iterator<char>(file), {}};
        const auto timing = bigip::parse_rule_timing(argv[1], document);
        for (const auto& row : timing.events) {
            std::cout << row.event << ' ' << display(row.executions) << ' '
                      << display(row.min_cycles) << ' ' << display(row.aborts) << '\n';
        }
    } catch (const std::exception& error) {
        std::cerr << error.what() << '\n';
        return 1;
    }
}
