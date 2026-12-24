// SPDX-License-Identifier: MIT

// Show how often each event of an iRule ran, and how many cycles it used.
//
// The program reads a saved reply of the statistics of an iRule. It does not connect to a device.
//
//   ./rule_timing /Common/redirect stats.json

#include "cpp/bigip.hpp"

#include <fstream>
#include <iostream>
#include <iterator>

// The device can leave a counter out. The program then shows "-".
static std::string display(std::optional<std::uint64_t> counter) {
    return counter ? std::to_string(*counter) : "-";
}

int main(int argc, char **argv) {
    if (argc != 3) {
        std::cerr << "usage: rule-timing RULE STATS.json\n";
        return 1;
    }
    try {
        // Read the saved reply.
        std::ifstream file(argv[2], std::ios::binary);
        if (!file) throw std::runtime_error("Cannot open rule stats file");
        const std::string document{std::istreambuf_iterator<char>(file), {}};

        // Get the counters of the iRule from the reply.
        const auto timing = bigip::parse_rule_timing(argv[1], document);

        // Show one line for each event: the runs, the smallest number of cycles, and the aborts.
        for (const auto& row : timing.events) {
            std::cout << row.event << ' ' << display(row.executions) << ' '
                      << display(row.min_cycles) << ' ' << display(row.aborts) << '\n';
        }
    } catch (const std::exception& error) {
        std::cerr << error.what() << '\n';
        return 1;
    }
}
