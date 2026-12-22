// SPDX-License-Identifier: MIT

#include "../connect.hpp"
#include "cpp/bigip/model/ltm.hpp"

int main(int argc, char **argv) {
    return run_example([&] {
        using bigip::model::ltm::MonitorTcp;
        if (argc != 2) throw std::invalid_argument("usage: monitor_timing QUALIFIED_TCP_MONITOR");
        const auto device = open_device(open_rest());
        const auto key = device.key(MonitorTcp::kind, argv[1]);
        const auto view = device.load(key);
        const auto observed = view.at(key);
        const MonitorTcp monitor(observed);
        const auto interval = monitor.interval().value(), timeout = monitor.timeout().value();
        std::cout << interval << ' ' << timeout << ' ' << observed.revision().value() << '\n';
    });
}
