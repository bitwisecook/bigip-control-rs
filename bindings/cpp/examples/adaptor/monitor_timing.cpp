// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Show the interval and the timeout of a TCP monitor, in seconds, and its revision.
//
// The program reads a device with iControl REST. It changes nothing. Set BIGIP_HOST, BIGIP_USERNAME
// and BIGIP_PASSWORD.
//
//   ./monitor_timing /Common/tcp-check

#include "../connect.hpp"
#include "cpp/bigip/model/ltm.hpp"

int main(int argc, char **argv) {
    return run_example([&] {
        using bigip::model::ltm::MonitorTcp;
        if (argc != 2) throw std::invalid_argument("usage: monitor_timing QUALIFIED_TCP_MONITOR");

        // Load the monitor. One load gives the three values, so they are from the same revision.
        const auto monitor = open_device(open_rest()).load(MonitorTcp::named(argv[1])).at<MonitorTcp>(argv[1]);

        // value() stops the program if the device does not give one of the values.
        const auto interval = monitor.interval().value(), timeout = monitor.timeout().value();
        const auto revision = monitor.observation().revision().value();

        // Show the three values. The two times are in seconds.
        std::cout << interval << ' ' << timeout << ' ' << revision << '\n';
    });
}
