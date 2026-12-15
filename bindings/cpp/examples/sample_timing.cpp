// SPDX-License-Identifier: MIT

#include "cpp/bigip.hpp"

#include <charconv>
#include <cstdlib>
#include <iostream>

static std::string_view required(const char *variable) {
    if (const auto value = std::getenv(variable)) return value;
    throw std::invalid_argument(std::string("set ") + variable);
}

static std::string display(std::optional<std::uint64_t> counter) {
    return counter ? std::to_string(*counter) : "-";
}

static std::string_view failure(bigip_timing_status status) {
    switch (status) {
    case BIGIP_TIMING_DENIED: return "denied";
    case BIGIP_TIMING_UNAUTHENTICATED: return "unauthenticated";
    case BIGIP_TIMING_WRONG_DEVICE: return "wrong_device";
    default: return "driver_error";
    }
}

int main(int argc, char **argv) {
    try {
        if (argc != 2) throw std::invalid_argument("usage: sample-timing RULE");
        const auto host = required("BIGIP_HOST");
        std::uint16_t port = 443;
        if (const auto setting = std::getenv("BIGIP_REST_PORT")) {
            const std::string_view text(setting);
            const auto end = text.data() + text.size();
            const auto parsed = std::from_chars(text.data(), end, port);
            if (parsed.ec != std::errc{} || parsed.ptr != end || port == 0) {
                throw std::invalid_argument("invalid BIGIP_REST_PORT");
            }
        }
        const auto insecure = std::getenv("BIGIP_REST_TEST_INSECURE");
        const bigip::RestOptions options{host, required("BIGIP_USERNAME"), required("BIGIP_PASSWORD"), port,
            host == "127.0.0.1" && insecure && std::string_view(insecure) == "1"};
        const auto sample = bigip::ReadSession(options).sample_rule_timing(argv[1]);
        std::cout << sample.device.member << ' ' << sample.device.version << ' ' << sample.device.build << '\n';
        std::cout << sample.timing.warning.value_or("-") << '\n';
        for (const auto& row : sample.timing.events) {
            std::cout << row.event << ' ' << display(row.executions) << ' '
                      << display(row.min_cycles) << ' ' << display(row.aborts) << '\n';
        }
    } catch (const bigip::TimingReadError& error) {
        std::cerr << failure(error.code()) << ": " << error.what() << '\n';
        return 1;
    } catch (const std::exception& error) {
        std::cerr << error.what() << '\n';
        return 1;
    }
}
