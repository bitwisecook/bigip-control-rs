// SPDX-License-Identifier: MIT

#include "cpp/bigip.hpp"

#include <charconv>
#include <cstdlib>
#include <iostream>

static std::string required(const char *variable) {
    if (const auto value = std::getenv(variable)) return value;
    throw std::invalid_argument(std::string("set ") + variable);
}

static std::string_view code(bigip_read_status status) {
    switch (status) {
    case BIGIP_READ_DENIED: return "denied";
    case BIGIP_READ_UNAUTHENTICATED: return "unauthenticated";
    case BIGIP_READ_WRONG_DEVICE: return "wrong_device";
    case BIGIP_READ_BLOCKED: return "deployment_blocked";
    default: return "driver_error";
    }
}

static bigip::Declaration shop(const std::string &application, const std::string &description) {
    return {application, {{"tm:ltm:pool",
        R"({"name": "web", "description": ")" + description + R"(", "members": [{"name": "192.0.2.10:80"}]})"}}};
}

int main(int argc, char **argv) {
    try {
        if (argc < 2) throw std::invalid_argument("usage: declared APPLICATION [--apply]");
        const std::string application(argv[1]);
        const auto host = required("BIGIP_HOST");
        const auto username = required("BIGIP_USERNAME");
        const auto password = required("BIGIP_PASSWORD");
        std::uint16_t port = 443;
        if (const auto setting = std::getenv("BIGIP_REST_PORT")) {
            const std::string_view text(setting);
            if (std::from_chars(text.data(), text.data() + text.size(), port).ec != std::errc{}) {
                throw std::invalid_argument("invalid BIGIP_REST_PORT");
            }
        }
        const auto insecure = std::getenv("BIGIP_REST_TEST_INSECURE");
        const bigip::RestOptions options{host, username, password, port,
            host == "127.0.0.1" && insecure && std::string_view(insecure) == "1"};
        const bigip::DeclaredPlan plan(shop(application, "before"), shop(application, "after"));
        if (argc > 2 && std::string_view(argv[2]) == "--apply") {
            const auto applied = bigip::apply_declared(options, plan, true);
            std::cout << applied.application << ' ' << static_cast<std::uint32_t>(applied.action) << '\n';
            return 0;
        }

        const bigip::ReadSession session(options);
        const auto list = session.declared_applications();
        std::cout << list.device.member << ' ' << list.device.version << ' ' << list.device.build << '\n';
        for (const auto &path : list.applications) std::cout << path << '\n';
        if (const auto read = session.declared_application(application); read.application) {
            for (const auto &resource : read.application->resources) {
                std::cout << resource.kind << ' ' << resource.path << '\n';
            }
        }
        for (const auto &change : plan.changes()) {
            std::cout << change.resource.kind << ' ' << change.resource.name;
            for (const auto &property : change.properties) std::cout << ' ' << property;
            std::cout << '\n';
        }
        const auto check = session.check_declared(plan);
        std::cout << "ready " << std::boolalpha << check.ready() << '\n';
        for (const auto &blocker : check.blockers) std::cout << blocker.message << '\n';
        if (check.comparison) {
            for (const auto &row : check.comparison->unconfirmed) {
                std::cout << row.resource.kind << ' ' << row.resource.name << ' ' << row.property << '\n';
            }
        }
    } catch (const bigip::DeclaredError &error) {
        std::cerr << code(error.code()) << ": " << error.what() << '\n';
        return 1;
    } catch (const std::exception &error) {
        std::cerr << error.what() << '\n';
        return 1;
    }
}
