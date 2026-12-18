// SPDX-License-Identifier: MIT

#include "cpp/bigip.hpp"

#include <charconv>
#include <cstdlib>
#include <iostream>

// This program uses older calls. They go in the next minor version: use Device::load.
#if defined(__GNUC__) || defined(__clang__)
#pragma GCC diagnostic ignored "-Wdeprecated-declarations"
#endif

static std::string_view required(const char *variable) {
    if (const auto value = std::getenv(variable)) return value;
    throw std::invalid_argument(std::string("set ") + variable);
}

int main(int argc, char **argv) try {
    if (argc != 2) throw std::invalid_argument("usage: cpp_monitor_timing QUALIFIED_TCP_MONITOR");
    const auto host = required("BIGIP_HOST");
    std::uint16_t port = 443;
    if (const char *setting = std::getenv("BIGIP_REST_PORT")) {
        const std::string_view value(setting);
        const auto result = std::from_chars(value.data(), value.data() + value.size(), port);
        if (result.ec != std::errc{} || result.ptr != value.data() + value.size() || port == 0) {
            throw std::invalid_argument("invalid BIGIP_REST_PORT");
        }
    }
    const auto *insecure = std::getenv("BIGIP_REST_TEST_INSECURE");
    const bigip::RestOptions settings{host, required("BIGIP_USERNAME"), required("BIGIP_PASSWORD"), port,
        host == "127.0.0.1" && insecure && std::string_view(insecure) == "1"};
    const auto observation = bigip::ReadSession(settings).monitor_timing(argv[1]);
    if (observation.state != bigip::ReadState::present || !observation.timing || !observation.revision) {
        throw std::runtime_error("Cannot establish monitor timing");
    }
    std::cout << observation.timing->interval << ' ' << observation.timing->timeout
              << ' ' << *observation.revision << '\n';
} catch (const std::exception &error) {
    std::cerr << error.what() << '\n';
    return EXIT_FAILURE;
}
