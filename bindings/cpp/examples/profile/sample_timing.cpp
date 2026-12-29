// SPDX-License-Identifier: MIT

// Show how often each event of an iRule ran, and how many cycles it used, from a connected device.
//
// The program reads a device with iControl REST. It changes nothing. Set BIGIP_HOST, BIGIP_USERNAME
// and BIGIP_PASSWORD.
//
//   ./sample_timing /Common/redirect

#include "../connect.hpp"

// The device can leave a counter out. The program then shows "-".
static std::string display(std::optional<std::uint64_t> counter) {
    return counter ? std::to_string(*counter) : "-";
}

int main(int argc, char **argv) {
    return run_example([&] {
        if (argc != 2) throw std::invalid_argument("usage: sample-timing RULE");

        // Read the counters. The library reads the identity of the device before and after them.
        // If the identity changes, the sample gives an error.
        const auto providers = open_providers();
        const auto sample = open_rest().sample_rule_timing(argv[1], {&providers});
        std::cout << sample.device.member << ' ' << sample.device.version << ' ' << sample.device.build << '\n';

        // The sample can have a warning about its counters.
        std::cout << sample.timing.warning.value_or("-") << '\n';

        // Show one line for each event: the runs, the smallest number of cycles, and the aborts.
        for (const auto& row : sample.timing.events) {
            std::cout << row.event << ' ' << display(row.executions) << ' '
                      << display(row.min_cycles) << ' ' << display(row.aborts) << '\n';
        }
    });
}
