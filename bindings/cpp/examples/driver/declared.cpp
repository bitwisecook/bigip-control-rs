// SPDX-License-Identifier: MIT

#include "../connect.hpp"

static bigip::Declaration shop(const std::string &application, const std::string &description) {
    return {application, {{"tm:ltm:pool",
        R"({"name": "web", "description": ")" + description + R"(", "members": [{"name": "192.0.2.10:80"}]})"}}};
}

int main(int argc, char **argv) {
    return run_example([&] {
        if (argc != 2) throw std::invalid_argument("usage: declared APPLICATION");
        const std::string application(argv[1]);
        const bigip::DeclaredPlan plan(shop(application, "before"), shop(application, "after"));
        const auto driver = open_rest();
        const auto providers = open_providers();
        const bigip::RequestOptions options{&providers};
        const auto list = driver.declared_applications(options);
        std::cout << list.device.member << ' ' << list.device.version << ' ' << list.device.build << '\n';
        for (const auto &path : list.applications) std::cout << path << '\n';
        if (const auto read = driver.declared_application(application, options); read.application) {
            for (const auto &resource : read.application->resources) {
                std::cout << resource.kind << ' ' << resource.path << '\n';
            }
        }
        for (const auto &change : plan.changes()) {
            std::cout << change.resource.kind << ' ' << change.resource.name;
            for (const auto &property : change.properties) std::cout << ' ' << property;
            std::cout << '\n';
        }
        const auto check = driver.check_declared(plan, options);
        std::cout << "ready " << std::boolalpha << check.ready() << '\n';
        for (const auto &blocker : check.blockers) std::cout << blocker.message << '\n';
        if (check.comparison) {
            for (const auto &row : check.comparison->unconfirmed) {
                std::cout << row.resource.kind << ' ' << row.resource.name << ' ' << row.property << '\n';
            }
        }
    });
}
