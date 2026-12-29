// SPDX-License-Identifier: MIT

// Compare two declarations of an application, and make sure that the device can take the change.
//
// The Declarative API of BIG-IP 21.1 holds all the objects of an application in one declaration. The
// program reads the device, and changes nothing. Set BIGIP_HOST, BIGIP_USERNAME and BIGIP_PASSWORD.
//
//   ./declared /Common/shop

#include "../connect.hpp"

// A declaration with one pool. The properties of an object are JSON text.
static bigip::Declaration shop(const std::string &application, const std::string &description) {
    return {application, {{"tm:ltm:pool",
        R"({"name": "web", "description": ")" + description + R"(", "members": [{"name": "192.0.2.10:80"}]})"}}};
}

int main(int argc, char **argv) {
    return run_example([&] {
        if (argc != 2) throw std::invalid_argument("usage: declared APPLICATION");
        const std::string application(argv[1]);
        // Compare the two declarations. This step does not connect to the device.
        const bigip::DeclaredPlan plan(shop(application, "before"), shop(application, "after"));

        // Open the driver. The library asks the providers for the password at each login.
        const auto driver = open_rest();
        const auto providers = open_providers();
        const bigip::RequestOptions options{&providers};

        // Read the applications of the device, and show its identity.
        const auto list = driver.declared_applications(options);
        std::cout << list.device.member << ' ' << list.device.version << ' ' << list.device.build << '\n';
        for (const auto &path : list.applications) std::cout << path << '\n';

        // Read the objects of the application. It has none if the device does not have the application.
        if (const auto read = driver.declared_application(application, options); read.application) {
            for (const auto &resource : read.application->resources) {
                std::cout << resource.kind << ' ' << resource.path << '\n';
            }
        }

        // Show each object that the plan changes, with the names of its properties.
        for (const auto &change : plan.changes()) {
            std::cout << change.resource.kind << ' ' << change.resource.name;
            for (const auto &property : change.properties) std::cout << ' ' << property;
            std::cout << '\n';
        }

        // Compare the plan with the device. A blocker is a reason why the device cannot take the plan.
        const auto check = driver.check_declared(plan, options);
        std::cout << "ready " << std::boolalpha << check.ready() << '\n';
        for (const auto &blocker : check.blockers) std::cout << blocker.message << '\n';

        // Show the properties that the device did not confirm, for example because it does not give them.
        if (check.comparison) {
            for (const auto &row : check.comparison->unconfirmed) {
                std::cout << row.resource.kind << ' ' << row.resource.name << ' ' << row.property << '\n';
            }
        }
    });
}
